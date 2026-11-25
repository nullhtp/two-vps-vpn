"""Stage, activate and restore only the known VPN executables on one server."""

import fcntl
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BASE = Path("/var/lib/two-vps-ops/upgrades")
SYSTEM = Path("/etc/systemd/system")
HERE = Path(__file__).resolve().parent
GUARD = "two-vps-update-guard"
MARKER = "# Managed by VPN Access upgrades\n"


def components(layout, role):
    new = layout == "new"
    site = "two-vps-site" if new else "personal-vpn-georoute"
    awg = "two-vps-awg" if new else "personal-awg"
    xray = "two-vps-xray" if new else "personal-xray"
    directory = Path("/opt/two-vps-vpn/bin" if new else "/opt/personal-vpn-georoute")
    result = {
        "site-engine": (
            directory / "amneziawg-go",
            [site] + ([awg] if new and role == "B" else []),
        ),
        "site-tool": (directory / "awg", []),
    }
    if role == "B":
        if not new:
            directory = Path("/opt/personal-vpn/bin")
            result.update(
                {
                    "client-engine": (directory / "amneziawg-go", [awg]),
                    "client-tool": (directory / "awg", []),
                }
            )
        result["xray"] = (directory / "xray", [xray])
    return result


def checksum(path):
    with path.open("rb") as f:
        h = hashlib.sha256()
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def version(path, binary):
    if binary == "amneziawg-go":
        match = re.search(
            rb"(?:mod|dep)\tgithub\.com/amnezia-vpn/amneziawg-go/v3\t(v[0-9.]+)\t",
            path.read_bytes(),
        )
        return match[1].decode() if match else "unknown"
    arg = "version" if binary == "xray" else "--version"
    out = subprocess.check_output([str(path), arg], stderr=subprocess.STDOUT, timeout=12).decode(
        errors="replace"
    )
    match = re.search(r"(?:^Xray |amneziawg-tools v)([0-9]+(?:\.[0-9]+)+)", out, re.M | re.I)
    return "v" + match[1] if match else "unknown"


def write(path, value):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        tmp = Path(f.name)
        try:
            f.write(value if isinstance(value, bytes) else json.dumps(value).encode())
            f.flush()
            os.fsync(f.fileno())
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)


def state(path):
    return json.loads(path.read_text()) if path.is_file() else {}


def safeid(value):
    if not isinstance(value, str) or not re.fullmatch("[0-9a-f]{24}", value):
        raise ValueError("Invalid update identifier.")
    return value


def inspect(d):
    files = {}
    for key, (path, units) in components(d["layout"], d["role"]).items():
        if not path.is_file() or path.is_symlink():
            raise ValueError(f"Expected installed executable missing: {path}")
        files[key] = {
            "name": path.name,
            "version": version(path, path.name),
            "hash": checksum(path),
            "services": units,
        }
    return {
        "files": files,
        "last": state(BASE / "last.json").get("id"),
        "pending": state(BASE / "pending.json").get("id"),
    }


def system(*args):
    subprocess.run(["systemctl", *args], check=True, timeout=75, stdout=sys.stderr)


def guard():
    units = {
        "service": "[Unit]\nDescription=Restore unconfirmed VPN upgrade\n[Service]\nType=oneshot\n"
        "ExecStart=/usr/bin/python3 /var/lib/two-vps-ops/upgrades/guard.py guard\n",
        "timer": "[Unit]\nDescription=Check VPN upgrade deadline\n[Timer]\nOnBootSec=45s\nOnUnitActiveSec=30s\n"
        "AccuracySec=5s\n[Install]\nWantedBy=timers.target\n",
    }
    for ext in units:
        path = SYSTEM / (GUARD + "." + ext)
        if path.exists() and not path.read_text().startswith(MARKER):
            raise ValueError("An unrelated systemd unit uses the update guard name.")
    write(BASE / "guard.py", Path(__file__).read_bytes())
    for ext, content in units.items():
        write(SYSTEM / (GUARD + "." + ext), (MARKER + content).encode())
    subprocess.run(
        [
            "systemd-analyze",
            "verify",
            str(SYSTEM / (GUARD + ".service")),
            str(SYSTEM / (GUARD + ".timer")),
        ],
        check=True,
    )
    system("daemon-reload")
    system("enable", "--now", GUARD + ".timer")


def replace(path, src):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        temp = Path(f.name)
        try:
            st = path.stat()
            with src.open("rb") as binary:
                shutil.copyfileobj(binary, f)
            f.flush()
            os.fchown(f.fileno(), st.st_uid, st.st_gid)
            os.fchmod(f.fileno(), st.st_mode & 0o777)
            os.fsync(f.fileno())
            os.replace(temp, path)
        finally:
            temp.unlink(missing_ok=True)


def switch(manifest, side):
    mapping = components(manifest["layout"], manifest["role"])
    folder = BASE / safeid(manifest["id"])
    units = []
    for key, record in manifest["files"].items():
        path, services = mapping[key]
        source = folder / side / key
        if checksum(source) != record[side] or checksum(path) not in (record["old"], record["new"]):
            raise ValueError(f"Software changed outside this update: {path}.")
        for unit in services:
            if unit not in units:
                units.append(unit)
    for key, record in manifest["files"].items():
        path, _ = mapping[key]
        if checksum(path) != record[side]:
            replace(path, folder / side / key)
    for unit in units:
        system("restart", unit)
        system("is-active", "--quiet", unit)


def restore(txid):
    folder = BASE / safeid(txid)
    manifest = state(folder / "manifest.json")
    if not manifest:
        return {}
    pending = state(BASE / "pending.json")
    last = state(BASE / "last.json")
    if pending and pending["id"] != txid:
        raise ValueError("A different software update is pending.")
    if not pending and last.get("id") != txid:
        return {}
    if not pending or pending.get("activated"):
        switch(manifest, "old")
    (BASE / "pending.json").unlink(missing_ok=True)
    if last.get("id") == txid:
        write(BASE / "last.json", manifest.get("previous", {}))
    return {"restored": True}


def stage(d, options):
    txid = safeid(options["id"])
    pending = state(BASE / "pending.json")
    if pending:
        raise ValueError("An earlier update is pending. Restore it from Software updates.")
    folder = BASE / txid
    folder.mkdir(mode=0o700)
    for side in ("old", "new"):
        (folder / side).mkdir(mode=0o700)
    mapping = components(d["layout"], d["role"])
    manifest = {
        "id": txid,
        "role": d["role"],
        "layout": d["layout"],
        "pair": d["pair"],
        "previous": state(BASE / "last.json"),
        "files": {},
    }
    for key, item in options["files"].items():
        dest, units = mapping[key]
        candidate = HERE / dest.name
        if (
            checksum(dest) != item["old"]
            or checksum(candidate) != item["new"]
            or version(candidate, dest.name) != item["version"]
        ):
            raise ValueError("The reviewed versions or checksums changed. Review again.")
        for unit in units:
            system("is-active", "--quiet", unit)
        if dest.name == "xray":
            config = (
                "/opt/two-vps-vpn/xray/config.json"
                if d["layout"] == "new"
                else "/opt/personal-vpn/xray-config/config.json"
            )
            subprocess.run(
                [str(candidate), "run", "-test", "-config", config],
                check=True,
                stdout=sys.stderr,
                timeout=20,
            )
        shutil.copyfile(dest, folder / "old" / key)
        shutil.copyfile(candidate, folder / "new" / key)
        manifest["files"][key] = item
    write(folder / "manifest.json", manifest)
    guard()
    write(
        BASE / "pending.json", {"id": txid, "deadline": int(time.time()) + 720, "activated": False}
    )
    return {}


def manage(action, d, options):
    if action == "inspect":
        return inspect(d)
    BASE.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (BASE / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if action == "stage":
            return stage(d, options)
        txid = safeid(options["id"])
        if action == "restore":
            return restore(txid)
        pending = state(BASE / "pending.json")
        if pending.get("id") != txid:
            raise ValueError("The update is no longer pending. Review the installed versions.")
        manifest = state(BASE / txid / "manifest.json")
        if manifest["pair"] != d["pair"] or pending["deadline"] <= time.time():
            raise ValueError("The update cannot be confirmed. Restore the previous version.")
        if action == "activate":
            pending["activated"] = True
            write(BASE / "pending.json", pending)
            switch(manifest, "new")
        elif action == "commit" and pending.get("activated"):
            write(BASE / "last.json", {"id": txid})
            (BASE / "pending.json").unlink()
        else:
            raise ValueError("Unknown update operation.")
    return {}


if __name__ == "__main__":
    with (BASE / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        pending = state(BASE / "pending.json")
        if pending and pending["deadline"] <= time.time():
            restore(pending["id"])
