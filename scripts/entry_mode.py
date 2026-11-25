"""Install and operate optional direct Russian egress alongside the original two-server VPN."""

import argparse
import hashlib
import io
import ipaddress
import json
import os
import subprocess
import sys
import tarfile
import tempfile
import time
from contextlib import contextmanager
from datetime import date, timedelta
from pathlib import Path
from urllib.parse import urlencode

from assets import ROOT, ensure, local_binary
from configs import AWG, kv
from controller import local_lock, make_private_subdir, prepare_state, state_directory
from guest_node import label
from home import pair_file
from i18n import tr
from plan import choose, pair_id
from profiles import amnezia, mac_uplink, private, xray
from transport import Host


def rpc(host, pair, action, **values):
    data = json.dumps(dict(pair=pair, action=action, **values)).encode()
    from login_session import LoginSession

    if isinstance(host, LoginSession):
        host.connect(via=host.entry_via)
        return json.loads(host.request("entry", payload=data))
    if not host.entry_ready:
        # Only this read-only connection check can be retried via the other VPS.
        # A lost SSH response must never replay a revocation or reconfiguration.
        host.execute("true", b"", retry_read=True, via=None if host.jump_via else host.entry_via)
        host.entry_ready = True
    return json.loads(host.execute("exec python3 /opt/two-vps-entry/entry_node.py", data))


def pointer(root, saved):
    return root / "direct-entry" / pair_file(root, saved).name


def selected(root, saved):
    path = pointer(root, saved)
    if not path.exists():
        return None
    record = json.loads(path.read_text())
    if not record.get("folder") or not Path(record["folder"]).is_dir():
        record["folder"] = str(root / record["pair"] / "direct-profiles")
    return record


@contextmanager
def hosts_for(saved):
    if not all(saved.get(k) for k in ("a", "b")):
        raise ValueError(tr("Set up or select the original server pair first."))
    with tempfile.TemporaryDirectory(prefix="ve-", dir=None if os.name == "nt" else "/tmp") as temp:
        from login_session import LoginSession

        host_type = LoginSession if saved.get("interactive_login") or os.name == "nt" else Host
        hosts = [
            host_type(
                k.upper(),
                saved[k],
                saved.get(k + "_port"),
                saved.get("ssh_config"),
                temp,
                not sys.stdin.isatty(),
            )
            for k in ("a", "b")
        ]
        for host, other in zip(hosts, reversed(hosts)):
            host.entry_via = other
            host.entry_ready = False
        try:
            yield hosts
        finally:
            for h in hosts:
                h.close()


def inspect(hosts):
    a, b = hosts
    ib = b.read("discover.py", via=a)
    ia = a.read("discover.py", choose(ib, 6, None, "B")[0], via=b)
    base = {"pair": pair_id(ia, ib)}
    for role, info in (("a", ia), ("b", ib)):
        for fam in (4, 6):
            base[role + str(fam)] = choose(info, fam, None, role.upper())[0]
        if info["arch"] != "x86_64" or not info["tun"] or not info["systemd"]:
            raise ValueError(tr("This installation needs Ubuntu x86-64 with systemd and TUN."))
        if not (info.get("legacy") or info.get("owned")):
            raise ValueError(tr("Complete the original installation before adding this entry."))
    probes = [
        h.read("entry_probe.py", h.role, base["b6" if h.role == "A" else "a6"]) for h in hosts
    ]
    existing = next((pr["owned"] for pr in probes if pr["owned"]), {})

    def port(key, candidates, used):
        if key in existing:
            return existing[key]
        return next((n for n in candidates if n not in used), None)

    base.update(
        usertcp=port("usertcp", (9443, 10443, 11443), ia["ports"]["tcp"]),
        userudp=port("userudp", (1235, 1236, 1443), ia["ports"]["udp"]),
        site=port("site", range(51874, 51890), set(ia["ports"]["udp"]) | set(ib["ports"]["udp"])),
        sni=existing.get("sni", "www.microsoft.com"),
    )
    if not all(base.values()):
        raise ValueError(tr("No free entry ports found."))
    plans = []
    for h, pr in zip(hosts, probes):
        owned = pr.pop("owned")
        p = dict(base, role=h.role, **pr)
        if h.role == "A" and not (p["gw4"] and p["gw6"]):
            raise ValueError(tr("Cannot identify the public IPv4/IPv6 gateways on A."))
        if owned and owned != p:
            raise ValueError(tr("Existing entry settings differ on ") + h.role + tr(". Review them first."))
        plans.append(p)
    return base, plans


def country_seed(root, out):
    from country import build

    month = date.today().replace(day=1)
    for when in (month, month - timedelta(days=1)):
        stamp = when.strftime("%Y-%m")
        name = stamp + ".csv.gz"
        file = root / "cache/countries" / name
        if not file.exists():
            file = out / name
            url = "https://download.db-ip.com/free/dbip-country-lite-" + name
            r = subprocess.run(
                [
                    "curl",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "-fsSL",
                    "--retry",
                    "2",
                    "--max-time",
                    "100",
                    "--max-filesize",
                    "35000000",
                    "-o",
                    str(file),
                    url,
                ]
            )
            if r.returncode:
                continue
        build(file, out / "ru.nft", stamp, "inet vpn_entry")
        return
    raise ValueError(tr("Unable to get current Russian IPv4/IPv6 ranges."))


def send_install(host, p, bins, seed):
    scripts = ROOT / "scripts"
    inputs = {
        f: scripts / f
        for f in ("entry_net.py", "entry_node.py", "configs.py", "guest_node.py", "country.py")
    }
    inputs["node.py"] = scripts / "entry_node.py"
    inputs["firewall.in"] = ROOT / "templates" / ("entry-" + host.role + ".nft")
    inputs.update({n: bins / n for n in ("awg", "amneziawg-go")})
    if host.role == "A":
        inputs["xray"] = bins / "xray"
        inputs["ru.nft"] = seed
    with tempfile.TemporaryFile() as buf:
        with tarfile.open(fileobj=buf, mode="w:gz", compresslevel=2) as bundle:
            for name, src in inputs.items():
                bundle.add(src, arcname=name, recursive=False)
            data = json.dumps(p).encode()
            meta = tarfile.TarInfo("request.json")
            meta.mode, meta.size = 0o600, len(data)
            bundle.addfile(meta, io.BytesIO(data))
        buf.seek(0)
        return json.loads(host.deploy_bundle(buf))


def private_folder(path, pair):
    if path.exists() and (not path.is_dir() or any(path.iterdir())):
        marker = path / ".vpn-entry-pair"
        if not marker.is_file() or marker.read_text() != pair:
            raise ValueError(tr("Choose an empty new folder for the direct profiles."))
    prepare_state(path)
    private(path / ".vpn-entry-pair", pair)


def profile_for(host, p, root, bins, folder, name="Owner", expected=None):
    name = label(name)
    folder = Path(folder)
    private_folder(folder, p["pair"])
    keydir = root / "entry-keys" / p["pair"]
    make_private_subdir(keydir)
    keyfile = keydir / (hashlib.sha256(name.casefold().encode()).hexdigest() + ".json")
    if expected is not None and not keyfile.is_file():
        raise ValueError(tr("Open this device on the computer that issued it."))
    if not keyfile.exists():
        record = json.loads(subprocess.check_output([str(local_binary(bins, "probe")), "keygen"]))
        private(keyfile, json.dumps(record))
    local = json.loads(keyfile.read_text())
    if expected is not None and local["public"] != expected:
        raise ValueError(tr("This local key has changed. Refresh Devices."))
    access = rpc(
        host, p["pair"], "peer", name=name, public=local["public"], existing=expected is not None
    )
    owner = name.casefold() == "owner"
    iface = dict(
        PrivateKey=local["private"],
        DNS="77.88.8.8, 77.88.8.1",
        MTU=1280,
        **AWG,
        HeaderProtectionKey=access["header"],
    )
    peer = dict(
        PublicKey=access["public"],
        PresharedKey=access["psk"],
        Endpoint=f"{p['a4']}:{p['userudp']}",
        AllowedIPs="0.0.0.0/0, ::/0",
        PersistentKeepalive=25,
    )

    def save(path, address):
        private(path, "[Interface]\n" + kv({"Address": address, **iface}) + "\n[Peer]\n" + kv(peer))
        return path

    if not owner:
        from guests import ProfileResult

        path = folder / "guests" / keyfile.stem / "VPN.conf"
        make_private_subdir(path.parent)
        save(path, access["address"])
        return ProfileResult(
            access["name"], path, reopened=access.get("reopened", False), public=local["public"]
        )
    save(folder / "A-AmneziaVPN.conf", access["address"].split(",")[0])
    save(folder / "A-AWG31.conf", access["address"])
    q = urlencode(
        dict(
            encryption="none",
            security="reality",
            type="xhttp",
            sni=p["sni"],
            fp="chrome",
            pbk=access["reality_public"],
            sid=access["sid"],
            path=access["path"],
            mode="auto",
        )
    )
    private(
        folder / "A-Xray.txt", f"vless://{access['uuid']}@{p['a4']}:{p['usertcp']}?{q}#A-Direct\n"
    )
    return folder


def verify(hosts, p, folder, bins, offline=False):
    targets = rpc(hosts[0], p["pair"], "targets", offline=offline)
    v4 = [r for r in targets if ipaddress.ip_address(r["IP"]).version == 4]
    # Resolve a hostname inside the IPv4-only client using the same DNS as the app profile.
    dns_target = next(r for r in v4 if r["Expect"] == p["a4"])
    with_dns = [*v4, dict(dns_target, IP=dns_target["Host"])]
    up = mac_uplink()
    for title, run in [
        ("Xray REALITY / XHTTP", lambda: xray(folder, "A", bins, targets, up)),
        (tr("AmneziaVPN IPv4"), lambda: amnezia(folder, "A", bins, with_dns, False, up)),
        (tr("Native AmneziaWG dual stack"), lambda: amnezia(folder, "A", bins, targets, True, up)),
    ]:
        print(title + (tr(" · inter-server path offline") if offline else tr(" · split exits")), flush=True)
        run()
    if not offline:
        for h in hosts:
            s = rpc(h, p["pair"], "status")
            other = p["b6" if h.role == "A" else "a6"]
            if not (
                -5 <= time.time() - s.get("handshake", 0) < 200
                and any(e.startswith("[" + other + "]:") for e in s.get("endpoint", []))
            ):
                raise RuntimeError(
                    tr("No recent, authenticated IPv6 transit handshake on ") + h.role
                )
        print(tr("Both endpoints confirmed the IPv6 AmneziaWG transit."), flush=True)


def install(hosts, root, saved, output):
    p, plans = inspect(hosts)
    old = selected(root, saved)
    folder = (
        Path(output or (old or {}).get("folder") or root / p["pair"] / "direct-profiles")
        .expanduser()
        .resolve()
    )
    private_folder(folder, p["pair"])
    bins = ensure(root / "cache")
    with tempfile.TemporaryDirectory() as temp:
        country_seed(root, Path(temp))
        pubs = []
        for h, plan in zip(hosts, plans):
            print(tr("Preparing independent entry services on ") + h.role, flush=True)
            pubs.append(send_install(h, plan, bins, Path(temp) / "ru.nft"))
    for i, h in enumerate(hosts):
        rpc(
            h,
            p["pair"],
            "configure",
            peer=pubs[1 - i]["public"],
            header=pubs[1]["header"],
            psk=pubs[1]["psk"],
        )
    profile_for(hosts[0], p, root, bins, folder)
    live = rpc(hosts[0], p["pair"], "status")
    if live["link"] != "active":
        rpc(hosts[0], p["pair"], "front")
        print(tr("Testing Russian HTTPS before starting the new A-to-B link."), flush=True)
        verify(hosts, p, folder, bins, True)
    for h in reversed(hosts):
        rpc(h, p["pair"], "up")
    verify(hosts, p, folder, bins)
    path = pointer(root, saved)
    make_private_subdir(path.parent)
    private(path, json.dumps(dict(p, folder=str(folder), checked=int(time.time()))))
    print(tr("Ready ·"), folder, flush=True)


def command(argv=None):
    from cli import saved_hosts

    parser = argparse.ArgumentParser(
        prog="vpn direct",
        description=tr("Use A for Russian IPs and an encrypted IPv6 connection to B for other destinations."),
    )
    parser.add_argument(
        "operation",
        choices=("install", "check", "status", "route", "share", "devices", "revoke", "rollback"),
    )
    parser.add_argument("value", nargs="?")
    parser.add_argument("--state-dir", type=Path, default=state_directory())
    parser.add_argument("--output", type=Path)
    args = parser.parse_args(argv)
    os.umask(0o077)
    root = args.state_dir.expanduser().resolve()
    prepare_state(root)
    saved = saved_hosts(root)
    with hosts_for(saved) as hosts, local_lock(root / ".lock"):
        if args.operation == "install":
            return install(hosts, root, saved, args.output)
        p = selected(root, saved)
        if not p:
            p, _ = inspect(hosts)
        pair = p["pair"]
        folder = Path(p.get("folder") or args.output or root / pair / "direct-profiles")
        if args.operation == "rollback":
            for h in hosts:
                rpc(h, pair, "rollback")
            pointer(root, saved).unlink(missing_ok=True)
            print(tr("Direct profiles disabled. Original profiles are available."))
        elif args.operation == "status":
            for h in hosts:
                print(h.role, json.dumps(rpc(h, pair, "status")))
        elif args.operation == "check":
            verify(hosts, p, folder, ensure(root / "cache"))
        elif args.operation == "route":
            from route_lookup import hostname

            result = rpc(hosts[0], pair, "route", name=hostname(args.value or ""))
            for r in result["addresses"]:
                path = {"A": tr("Device → A → Site"), "B": tr("Device → A → B → Site")}.get(
                    r["exit"], r["exit"]
                )
                print(r["ip"], path)
        elif args.operation == "share":
            if not args.value or args.value.casefold() == "owner":
                raise ValueError(tr("Choose a guest device name."))
            from guests import export_for_sharing

            print(
                export_for_sharing(
                    profile_for(hosts[0], p, root, ensure(root / "cache"), folder, args.value)
                )
            )
        else:
            devices = rpc(hosts[0], pair, "list")["devices"]
            if args.operation == "devices":
                for row in devices:
                    print(row["name"])
            else:
                pick = next(
                    (r for r in devices if r["name"].casefold() == (args.value or "").casefold()),
                    None,
                )
                if not pick or pick["owner"]:
                    raise ValueError(tr("Choose an active guest device."))
                rpc(hosts[0], pair, "revoke", name=pick["name"], public=pick["public"])
                from entry_tui import cleanup_guest

                cleanup_guest(root, dict(p, folder=str(folder)), pick)
                print(tr("Revoked"), pick["name"])
