import argparse
from contextlib import nullcontext
import fcntl
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile

from assets import ROOT, ensure
from guests import manage, select_action
from plan import choose, fresh, legacy, pair_id
from profiles import active_amnezia, active_mac, amnezia, export, private, xray, mac_uplink
from transport import Host


def arguments():
    parser = argparse.ArgumentParser(
        prog="./vpn", description="Два VPS: вход A, российские IP через A, остальные через B."
    )
    parser.add_argument(
        "command",
        nargs="?",
        default="install",
        choices=[
            "install",
            "plan",
            "status",
            "check",
            "rollback",
            "access",
            "share",
            "users",
            "revoke",
        ],
    )
    parser.add_argument(
        "device", nargs="?", help="имя устройства для выдачи или отзыва гостевого доступа"
    )
    parser.add_argument("--a", help="SSH-псевдоним A либо user@host")
    parser.add_argument("--b", help="SSH-псевдоним B либо user@host")
    parser.add_argument("--a-port", type=int)
    parser.add_argument("--b-port", type=int)
    parser.add_argument("--ssh-config", type=Path, help="отдельный файл конфигурации OpenSSH")
    for role in ("a", "b"):
        for version in (4, 6):
            parser.add_argument(f"--{role}-v{version}", help="адрес при неоднозначном выборе")
    parser.add_argument("--a-gateway", help="шлюз IPv6 из панели хостера A")
    parser.add_argument("--sni", default="www.wikipedia.org", help="домен TLS 1.3 для REALITY")
    parser.add_argument(
        "--state-dir", type=Path, help="закрытая папка состояния на вашем компьютере"
    )
    parser.add_argument("--profiles-dir", type=Path, help="читать существующие профили для check")
    parser.add_argument("--backup", action="store_true", help="проверить также прямой вход B")
    parser.add_argument(
        "--ipv6", action="store_true", help="проверить дополнительно IPv6 в двухадресном профиле"
    )
    parser.add_argument(
        "--active-interface", help="проверить включённый AmneziaVPN на macOS, например utun4"
    )
    parser.add_argument(
        "--skip-client-check",
        action="store_true",
        help="при установке выполнить только серверную проверку",
    )
    parser.add_argument(
        "--non-interactive", action="store_true", help="сразу вернуть ошибку вместо запроса данных"
    )
    parser.add_argument("--yes", action="store_true", help="подтвердить явно запрошенный rollback")
    return parser.parse_args()


def describe(p):
    print(
        f'Вход A     {p["a4"]}  TCP {p["atcp"]}, UDP {p["audp"]}\n'
        f'Резерв B   {p["b4"]}  TCP {p["btcp"]}, UDP {p["budp"]}\n'
        f'Между VPS  {p["a6"]} → {p["b6"]}\n'
        f'Выход РФ   {p["a4"]}    Другие страны   {p["b4"]}',
        flush=True,
    )
    if p.get("site"):
        print("Межсерверный UDP", p["site"], "(только между IPv6 A и B)", flush=True)


def verify_servers(hosts, p, layout, wait=False):
    for i, h in enumerate(hosts):
        r = h.read("audit.py", "AB"[i], layout, "wait" if wait else "health", json.dumps(p))
        print(
            h.role,
            "SSH и VPN доступны, последнее рукопожатие",
            r["handshake_age"],
            "сек. назад",
            flush=True,
        )


def verify_clients(hosts, p, layout, args, folder, bins, backup=False):
    active = args.active_interface or active_amnezia()
    if active and (args.ipv6 or backup or platform.system() != "Darwin"):
        raise ValueError(
            "Для проверки резерва и IPv6 отключите AmneziaVPN на Mac и запустите check без --active-interface"
        )
    targets = hosts[1].read("audit.py", "B", layout, "dual" if args.ipv6 else "v4", json.dumps(p))
    uplink = mac_uplink()
    if uplink:
        print("Выход из Mac к серверу:", uplink, flush=True)
    failures = []
    for role in (["A", "B"] if backup else ["A"]):
        for name, protocol in (("Xray", "tcp"), ("AmneziaWG", "udp")):
            print("Проверяю", name, "через", role, flush=True)
            try:
                with hosts[1].observe_ingress(p, protocol) if role == "A" else nullcontext():
                    if protocol == "tcp":
                        xray(folder, role, bins, targets, uplink)
                    elif active:
                        active_mac(active, targets)
                    else:
                        amnezia(folder, role, bins, targets, args.ipv6, uplink)
            except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
                failures.append(f"{role} / {name}: {exc}")
    if failures:
        raise RuntimeError("\n".join(failures))


def install(hosts, p, deps, artifacts):
    changed = []
    try:
        identity = {}
        for host in reversed(hosts):
            files = [
                artifacts / "awg",
                artifacts / "amneziawg-go",
                ROOT / "scripts/network.py",
                ROOT / "scripts/country.py",
            ]
            if host.role == "B":
                files.append(artifacts / "xray")
            changed.append(host)
            print("Подготавливаю", host.role, flush=True)
            identity[host.role] = host.rpc("prepare", deps[host.role], files)
        for host in reversed(hosts):
            remote = identity["B" if host.role == "A" else "A"]
            peer = {"site_public": remote["site_public"]}
            if host.role == "A":
                peer.update(site_psk=remote["site_psk"], site_header=remote["site_header"])
            files = [ROOT / "templates" / (host.role + ".nft"), ROOT / "templates/nginx.conf.in"]
            host.rpc("setup", deps[host.role], files, peer)
        for host in reversed(hosts):
            print("Включаю службы", host.role, flush=True)
            host.rpc("start", deps[host.role])
        verify_servers(hosts, p, "new", wait=True)
        for host in hosts:
            host.rpc("commit", deps[host.role])
        return identity["B"]
    except BaseException:
        for host in changed:
            try:
                host.rpc("pause", deps[host.role])
            except Exception as exc:
                print(f"{host.role}: проверьте состояние вручную ({exc})", file=sys.stderr)
        raise


def execute(args, ask, root, last, hosts):
    a, b = hosts
    info_b = b.read("discover.py")
    if args.command in ("users", "revoke"):
        return manage(b, info_b, args, root, last, ask)
    b6 = (info_b["owned"] or {}).get("plan", {}).get("b6") or choose(info_b, 6, args.b_v6, "B")[0]
    info_a = a.read("discover.py", b6, via=b)
    pair = pair_id(info_a, info_b)
    folder = root / pair
    flags = [info_a["owned"], info_b["owned"]]
    previous = legacy(info_a, info_b)
    if previous and any(flags):
        raise RuntimeError("Смешаны две установки, автоматическое изменение остановлено")
    if previous:
        p = previous
        layout = "legacy"
        known = True
    elif any(flags):
        for i, dep in enumerate(flags):
            if dep and (
                dep.get("format") != 1 or dep.get("pair") != pair or dep.get("role") != "AB"[i]
            ):
                raise ValueError("Установки принадлежат разным парам или версиям")
        saved = next(x for x in flags if x)
        p = saved["plan"]
        layout = "new"
        known = True
        if any(
            x and (x["plan"] != p or x["client_public"] != saved["client_public"]) for x in flags
        ):
            raise ValueError("Планы или клиентские ключи на серверах различаются")
    else:
        known = False
        layout = "new"
        if args.command in ("status", "check", "rollback", "share"):
            print("На этой паре установка не найдена.")
            if args.command in ("check", "share"):
                raise RuntimeError("Сначала запустите ./vpn")
            return
        p = fresh(info_a, info_b, args, ask)
    if args.command == "share":
        if layout == "new" and not (info_a["complete"] and info_b["complete"]):
            raise ValueError("Сначала завершите установку основной пары с помощью ./vpn")
        return manage(b, info_b, args, root, last, ask, p)
    describe(p)
    if args.command == "plan":
        print("Найдена существующая установка." if known else "План новой установки готов.")
        return
    if layout == "legacy":
        for h, info, need in (
            (a, info_a, ("personal-vpn-ipv6", "personal-vpn-relay", "personal-vpn-georoute")),
            (
                b,
                info_b,
                (
                    "personal-awg",
                    "personal-xray",
                    "personal-vpn-georoute",
                    "personal-vpn-geo-refresh.timer",
                ),
            ),
        ):
            inactive = [x for x in need if not info["legacy_active"].get(x)]
            if inactive and args.command != "rollback":
                raise RuntimeError(h.role + ": неактивны " + ", ".join(inactive))
    if args.command == "rollback":
        if not args.yes and ask("Для отключения этой пары напишите ОТКАТ") != "ОТКАТ":
            raise ValueError("Откат отменён")
        if layout == "legacy":
            paths = {
                "A": "/opt/personal-vpn-relay/rollback.sh",
                "B": "/opt/personal-vpn/rollback.sh",
            }
            for h in hosts:
                h.execute(
                    "test -x /opt/personal-vpn-georoute/rollback.sh && "
                    + paths[h.role]
                    + " --check",
                    b"",
                )
            for h in reversed(hosts):
                print(
                    h.execute("/opt/personal-vpn-georoute/rollback.sh && " + paths[h.role], b"")
                    .decode()
                    .strip()
                )
        else:
            for h, d in reversed(list(zip(hosts, flags))):
                if d:
                    print(h.role, h.rpc("rollback", d)["archive"])
        return
    if args.command == "status" or layout == "legacy" and args.command == "install":
        if layout == "new":
            for h, info in zip(hosts, (info_a, info_b)):
                wanted = (
                    {"net", "site", "relay"}
                    if h.role == "A"
                    else {"net", "site", "xray", "awg", "country.timer"}
                )
                if not wanted.issubset(info["units"]):
                    raise RuntimeError(
                        h.role + ": неактивны " + ", ".join(wanted - set(info["units"]))
                    )
        verify_servers(hosts, p, layout)
        if layout == "legacy":
            print("Распознана исходная конфигурация. Используйте уже сохранённые клиентские файлы.")
        private(root / "hosts.json", json.dumps(last))
        return
    profiles = (
        args.profiles_dir.expanduser().resolve() if args.profiles_dir else folder / "profiles"
    )
    if args.command == "check":
        if not (profiles / "A-Xray.txt").is_file():
            raise ValueError(
                "Укажите --profiles-dir с существующими файлами A-Xray.txt и A-AmneziaVPN.conf"
            )
        verify_servers(hosts, p, layout)
        verify_clients(hosts, p, layout, args, profiles, ensure(root / "cache"), args.backup)
        return
    if args.profiles_dir:
        raise ValueError(
            "--profiles-dir используется с check; новые ключи сохраняются в --state-dir"
        )
    folder.mkdir(mode=0o700, exist_ok=True)
    keyfile = folder / "device.json"
    if any(flags) and not keyfile.exists():
        raise ValueError(
            f"Ключ устройства хранится на прежнем компьютере. Восстановите {keyfile} из резервной копии."
        )
    bins = ensure(root / "cache")
    if not keyfile.is_file():
        private(keyfile, subprocess.check_output([str(bins / "probe"), "keygen"], text=True))
    client = json.loads(keyfile.read_text())
    if any(d and d["client_public"] != client["public"] for d in flags):
        raise ValueError("Ключ на Mac отличается от зарегистрированного")
    deps = {
        h.role: {
            "format": 1,
            "role": h.role,
            "pair": pair,
            "plan": p,
            "client_public": client["public"],
        }
        for h in hosts
    }
    complete = all(i["complete"] for i in (info_a, info_b))
    server = b.rpc("export", deps["B"]) if complete else install(hosts, p, deps, bins)
    export(profiles, p, client, server)
    private(root / "hosts.json", json.dumps(last))
    print("Папка профилей:", profiles, flush=True)
    if complete:
        verify_servers(hosts, p, layout)
    if not args.skip_client_check:
        verify_clients(hosts, p, layout, args, profiles, bins, args.backup)
    print("Готово. Для AmneziaVPN импортируйте", profiles / "A-AmneziaVPN.conf", flush=True)


def main():
    args = arguments()
    os.umask(0o077)
    default = (
        Path.home() / "Library/Application Support/two-vps-vpn"
        if platform.system() == "Darwin"
        else Path(os.environ.get("XDG_STATE_HOME", str(Path.home() / ".local/state")))
        / "two-vps-vpn"
    )
    root = (args.state_dir or default).expanduser().resolve()
    if root == ROOT or ROOT in root.parents:
        raise ValueError("Выберите папку состояния вне репозитория")
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    if root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077:
        raise ValueError("Папка состояния должна принадлежать вам и иметь права 700: " + str(root))
    last = json.loads((root / "hosts.json").read_text()) if (root / "hosts.json").is_file() else {}
    batch = args.non_interactive or not sys.stdin.isatty()

    def ask(question):
        if batch:
            raise ValueError(
                "Нужны данные: "
                + question
                + ". Задайте параметры команды или запустите из терминала."
            )
        return input(question + " > ").strip()

    select_action(args, ask)
    names = {
        k: getattr(args, k)
        or last.get(k)
        or ask("SSH для " + k.upper() + " (псевдоним или user@host)")
        for k in ("a", "b")
    }
    for k in ("a", "b"):
        value = getattr(args, k + "_port") or (
            last.get(k + "_port") if last.get(k) == names[k] else None
        )
        if value is not None and not 1 <= value <= 65535:
            raise ValueError("Некорректный порт SSH")
        names[k + "_port"] = value
    config = args.ssh_config or (
        last.get("ssh_config") if all(last.get(k) == names[k] for k in ("a", "b")) else None
    )
    names["ssh_config"] = str(Path(config).expanduser().resolve()) if config else None
    with (
        tempfile.TemporaryDirectory(prefix="tvpn-", dir="/tmp") as sockets,
        (root / ".lock").open("a") as lock,
    ):
        fcntl.flock(lock, fcntl.LOCK_EX)
        hosts = [
            Host(k.upper(), names[k], names[k + "_port"], names["ssh_config"], sockets, batch)
            for k in ("a", "b")
        ]
        try:
            execute(args, ask, root, names, hosts)
        finally:
            for h in hosts:
                h.close()


def entry():
    try:
        main()
    except KeyboardInterrupt:
        print("\nПрервано.", file=sys.stderr)
        sys.exit(130)
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        print("Ошибка:", str(exc), file=sys.stderr)
        sys.exit(1)
