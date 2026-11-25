"""Guest profiles, shared by the terminal UI and unattended commands."""

import hashlib
import json
import os
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

from configs import kv
from controller import make_private_subdir
from guest_node import label
from i18n import tr
from profiles import private

# The largest guest subnet allocated by guest_node.select_pool is a /25.
MAX_DEVICES = 126


def device_names(lines):
    names = {}
    for index, line in enumerate(lines, 1):
        if index == 1:
            line = line.removeprefix("\ufeff")
        if not line.strip():
            continue
        try:
            name = label(line)
        except ValueError as exc:
            raise ValueError(tr("Line {0}: {1}").format(index, exc)) from exc
        names.setdefault(name.casefold(), name)
        if len(names) > MAX_DEVICES:
            raise ValueError(tr("The largest guest subnet holds {0} devices.").format(MAX_DEVICES))
    if not names:
        raise ValueError(tr("Enter at least one device name."))
    return list(names.values())


def numbered_names(prefix, count, start=1):
    prefix = label(prefix)
    if not 1 <= count <= MAX_DEVICES or start < 1:
        raise ValueError(tr("Choose 1 to {0} devices and a starting number of 1 or higher.").format(MAX_DEVICES))
    return device_names(f"{prefix}-{n:02d}" for n in range(start, start + count))


def names_from_file(path):
    with Path(path).expanduser().open(encoding="utf-8-sig") as source:
        return device_names(source)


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


@dataclass
class ProfileResult:
    name: str
    path: Optional[Path] = None
    reopened: bool = False
    error: str = ""
    public: str = ""


def sharing_path(profile):
    name = label(profile.name)
    if re.fullmatch(r"CON|PRN|AUX|NUL|(?:COM|LPT)[0-9]", name, re.I):
        name = "_" + name
    return profile.path.parent / "sharing" / (name + ".conf")


def export_for_sharing(profile):
    path = sharing_path(profile)
    make_private_subdir(path.parent)
    private(path, profile.path.read_text(encoding="utf8"))
    return path


@dataclass
class BatchResult:
    rows: list
    pending: list

    def summary(self, separator="   "):
        ready = [r for r in self.rows if r.path]
        reopened = sum(r.reopened for r in ready)
        return separator.join(
            (
                tr("Created {0}").format(len(ready) - reopened),
                tr("Reopened {0}").format(reopened),
                tr("Failed {0}").format(len(self.rows) - len(ready)),
                tr("Not attempted {0}").format(len(self.pending)),
            )
        )


class GuestAccess:
    def __init__(self, host, info, root):
        if (info["owned"] or {}).get("role") == "B":
            self.layout = "new"
        elif (info["legacy"] or {}).get("role") == "B":
            self.layout = "legacy"
        else:
            raise ValueError(tr("No managed VPN installation was found on server B."))
        self.host = host
        self.machine = info["machine"]
        self.store = root / "access" / hashlib.sha256(self.machine.encode()).hexdigest()[:18]

    def request(self, action, name=None, **fields):
        req = dict(action=action, layout=self.layout, machine=self.machine, name=name, **fields)
        result = self.host.read(
            "guest_node.py", json.dumps(req), retry=action not in ("share", "revoke")
        )
        if "error" in result:
            raise ValueError(result["error"])
        return result

    def devices(self):
        return self.request("list")["names"]

    def inventory(self):
        rows = self.request("inventory")["devices"]
        for row in rows:
            keys = self.keyfile(row["name"])
            local = json.loads(keys.read_text(encoding="utf-8")) if keys.is_file() else {}
            row["local"] = local.get("public") == row["public"]
            if row["local"]:
                last = max(local.get("last_observed", 0), local.get("first_observed", 0))
                if (row["seen"] or 0) > last:
                    local["last_observed"] = row["seen"]
                    private(keys, json.dumps(local))
                elif last:
                    row["seen"] = last
        return rows

    def keyfile(self, name):
        return (
            self.store / "keys" / (hashlib.sha256(name.casefold().encode()).hexdigest() + ".json")
        )

    def profile(self, name):
        folder = label(name)
        if os.name == "nt" and re.fullmatch(r"CON|PRN|AUX|NUL|(?:COM|LPT)[0-9]", folder, re.I):
            folder = "_" + folder
        return self.store / "profiles" / folder / "VPN.conf"

    def issue(self, name, plan, *, expected=None):
        keys = self.keyfile(name)
        active = self.request("get", name)["public"]
        if expected is not None and active != expected:
            raise ValueError(tr("This profile changed or was revoked. Refresh Devices."))
        if active:
            local = json.loads(keys.read_text(encoding="utf-8")) if keys.is_file() else None
            if not local or local["public"] != active:
                raise ValueError(
                    tr("This device is registered with another key. Reopen it on the issuing computer.")
                )
        else:
            make_private_subdir(keys.parent)
            local = {**self.request("keygen", name), "name": name}
            private(keys, json.dumps(local))
        guest = self.request(
            "share",
            name,
            public=local["public"],
            exit=plan["b4"],
            port=plan["budp"],
            must_exist=expected is not None,
        )
        file = self.profile(guest["name"])
        make_private_subdir(file.parent)
        private(file, guest_profile(f"{plan['a4']}:{plan['audp']}", local["private"], guest))
        return ProfileResult(guest["name"], file, reopened=bool(active), public=local["public"])

    def wait_for_handshake(self, name, timeout=90):
        import time

        path = self.keyfile(name)
        if not path.is_file():
            raise ValueError(tr("Open this profile on the computer that issued it."))
        local = json.loads(path.read_text(encoding="utf-8"))
        deadline = time.monotonic() + timeout
        while True:
            stamp = self.request("handshake", name, public=local["public"])["timestamp"]
            if stamp or local.get("first_observed"):
                if not local.get("first_observed"):
                    local["first_observed"] = stamp
                    private(path, json.dumps(local))
                return local["first_observed"]
            if time.monotonic() >= deadline:
                return 0
            time.sleep(2)

    def revoke(self, name, *, expected=None):
        keys = self.keyfile(name)
        active = self.request("get", name)["public"]
        if expected is not None and active != expected:
            raise ValueError(tr("This profile changed. Refresh Devices before revoking access."))
        result = self.request("revoke", name, public=active)
        if keys.is_file():
            local = json.loads(keys.read_text(encoding="utf-8"))
            file = self.profile(local["name"])
            for item in (file, file.parent / "Scan.html", file.parent / "Access.vpn"):
                item.unlink(missing_ok=True)
            shared = sharing_path(ProfileResult(local["name"], file))
            shared.unlink(missing_ok=True)
            if shared.parent.is_dir() and not any(shared.parent.iterdir()):
                shared.parent.rmdir()
            if file.parent.is_dir() and not any(file.parent.iterdir()):
                file.parent.rmdir()
            keys.unlink()
        return result["revoked"]

    def issue_batch(self, names, plan, progress):
        names = device_names(names)
        rows = []
        for i, name in enumerate(names):
            progress(i + 1, len(names), name)
            try:
                rows.append(self.issue(name, plan))
            except ValueError as exc:
                rows.append(ProfileResult(name, error=tr(str(exc))))
            except (OSError, RuntimeError) as exc:
                rows.append(ProfileResult(name, error=tr(str(exc))))
                return BatchResult(rows, names[i + 1 :])
        return BatchResult(rows, [])


def print_result(command, result, name=None):
    if command == "users":
        print("\n".join(result) if result else tr("No active guest devices."))
    elif command == "revoke":
        print(tr("Access revoked for {0}.").format(name) if result else tr("{0} already has no guest access.").format(name))
    elif command == "share":
        print(
            tr("{0} profile for {1}\n{2}").format(tr('Reopened' if result.reopened else 'Created'), result.name, result.path)
        )
    else:
        for row in result.rows:
            print(f"{row.name}  {row.path or row.error}")
        if result.pending:
            print(tr("Not attempted: ") + ", ".join(result.pending))
        print(result.summary())
