"""Owner-facing commands. Private device files stay outside the Git checkout."""

import hashlib
import json
import platform
import subprocess

from configs import kv
from guest_node import label
from profiles import private


def select_action(args, ask):
    args.finder = args.command == "access"
    if args.finder:
        print(
            "\nДоступ к VPN\n\n  1  Выдать или снова открыть файл\n  2  Показать устройства\n  3  Отозвать доступ\n  0  Выход\n"
        )
        choice = ask("Введите номер")
        if choice == "0":
            raise SystemExit(0)
        actions = {"1": "share", "2": "users", "3": "revoke"}
        if choice not in actions:
            raise ValueError("Выберите 1, 2 или 3")
        args.command = actions[choice]
    if args.command == "share" or args.command == "revoke" and not args.finder:
        args.device = label(args.device or ask("Имя устройства, например Анна iPhone"))
    elif args.device:
        raise ValueError("Имя устройства используется только с share и revoke")


def guest_profile(endpoint, private_key, guest):
    iface = {
        "Address": guest["ip"],
        "PrivateKey": private_key,
        "DNS": "1.1.1.1, 9.9.9.9",
        "MTU": 1280,
        **guest["options"],
    }
    peer = {
        "PublicKey": guest["server_public"],
        "PresharedKey": guest["psk"],
        "Endpoint": endpoint,
        "AllowedIPs": "0.0.0.0/0, ::/0",
        "PersistentKeepalive": 25,
    }
    return "[Interface]\n" + kv(iface) + "\n[Peer]\n" + kv(peer)


def manage(host, info, args, root, names, ask, plan=None):
    if info["owned"] and info["owned"]["role"] == "B":
        layout = "new"
    elif info["legacy"] and info["legacy"].get("role") == "B":
        layout = "legacy"
    else:
        raise ValueError("На выбранном B не найдена настроенная установка")

    def request(action, **extra):
        req = {
            "action": action,
            "layout": layout,
            "machine": info["machine"],
            "name": args.device,
            **extra,
        }
        return host.read("guest_node.py", json.dumps(req), retry=action not in ("share", "revoke"))

    if args.finder and args.command == "revoke":
        devices = request("list")["names"]
        if not devices:
            print("Активных гостевых устройств нет.")
            return
        for index, device in enumerate(devices, 1):
            print(f"  {index}  {device}")
        selection = ask("Номер устройства для отзыва (0 — выход)")
        if selection == "0":
            return
        if not selection.isdecimal() or not 1 <= int(selection) <= len(devices):
            raise ValueError("Выберите номер устройства из списка")
        args.device = devices[int(selection) - 1]
        if ask(f"Отозвать доступ для «{args.device}»? [да/нет]").casefold() not in (
            "да",
            "д",
            "yes",
            "y",
        ):
            print("Отзыв отменён.")
            return
    if args.command == "users":
        devices = request("list")["names"]
        if devices:
            print("Гостевые устройства", *devices, sep="\n")
        else:
            print("Активных гостевых устройств нет.")
    else:
        server_id = hashlib.sha256(info["machine"].encode()).hexdigest()[:18]
        store = root / "access" / server_id
        name = args.device
        device_id = hashlib.sha256(name.casefold().encode()).hexdigest()
        keys = store / "keys" / (device_id + ".json")
        local = json.loads(keys.read_text()) if keys.is_file() else None
        active = request("get")["public"]
        if args.command == "revoke":
            result = request("revoke", public=active)
            if local:
                file = store / "profiles" / label(local["name"]) / "VPN.conf"
                file.unlink(missing_ok=True)
                if file.parent.is_dir() and not any(file.parent.iterdir()):
                    file.parent.rmdir()
                keys.unlink()
            print(
                f"Доступ «{name}» отозван."
                if result["revoked"]
                else f"У «{name}» уже нет гостевого доступа."
            )
        else:
            keys.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            if active:
                if not local or active != local["public"]:
                    raise ValueError(
                        "Это имя уже зарегистрировано с другим ключом. Откройте файл на выдавшем его Mac или отзовите доступ перед перевыпуском."
                    )
            else:
                local = {**request("keygen"), "name": name}
                private(keys, json.dumps(local))
            guest = request("share", public=local["public"], exit=plan["b4"], port=plan["budp"])
            folder = store / "profiles" / label(guest["name"])
            folder.mkdir(mode=0o700, parents=True, exist_ok=True)
            file = folder / "VPN.conf"
            endpoint = f'{plan["a4"]}:{plan["audp"]}'
            private(file, guest_profile(endpoint, local["private"], guest))
            print(
                f"Файл для «{guest['name']}»\n{file}\n\nОтправьте этому человеку VPN.conf. В AmneziaVPN выберите + → Импорт из файла."
            )
            if args.finder and platform.system() == "Darwin":
                subprocess.run(["/usr/bin/open", "-R", str(file)], check=False)
    private(root / "hosts.json", json.dumps(names))
