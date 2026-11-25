"""Server-side health notifications. Installed on demand by VPN Access."""

import datetime as dt
import fcntl
import hashlib
import json
import os
import re
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path
from urllib.parse import urlsplit

BASE = Path("/var/lib/two-vps-ops/alerts")
SYSTEM = Path("/etc/systemd/system")
UNIT = "two-vps-alerts"
MARKER = "# Managed by VPN Access alerts\n"
SERVICE = (
    MARKER
    + """[Unit]
Description=Check VPN health and deliver incident updates
After=network-online.target
[Service]
Type=oneshot
ExecStart=/usr/bin/python3 /var/lib/two-vps-ops/alerts/alerts_node.py
UMask=0077
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
ReadWritePaths=/var/lib/two-vps-ops/alerts
TimeoutStartSec=55
"""
)
TIMER = (
    MARKER
    + """[Unit]
Description=Check the two-server VPN every minute
[Timer]
OnBootSec=45s
OnUnitActiveSec=1min
AccuracySec=5s
[Install]
WantedBy=timers.target
"""
)


def write(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        tmp = Path(f.name)
        try:
            f.write(data if isinstance(data, bytes) else data.encode())
            f.flush()
            os.fsync(f.fileno())
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)


def load(path, default):
    return json.loads(path.read_text()) if path.exists() else default


def transition(state, healthy, now, subject, threshold=3):
    if not healthy:
        if not state.get("failures"):
            state["since"] = now
        state["failures"] = state.get("failures", 0) + 1
        if state["failures"] >= threshold and not state.get("open"):
            state["open"] = True
            return {"event": "incident", "check": subject, "at": now, "since": state["since"]}
    else:
        was_open, since = state.get("open"), state.get("since", now)
        state.update(failures=0, open=False, since=0)
        if was_open:
            return {
                "event": "recovery",
                "check": subject,
                "at": now,
                "since": since,
                "duration_seconds": now - since,
            }
    return None


def healthy(cfg, now):
    if cfg["role"] == "A":
        try:
            with socket.socket(socket.AF_INET6, socket.SOCK_STREAM) as s:
                s.settimeout(8)
                s.bind((cfg["source"], 0))
                s.connect((cfg["target"], cfg["port"]))
            return True
        except OSError:
            return False
    path = Path(
        "/opt/personal-vpn-georoute/ru.nft" if cfg["legacy"] else "/opt/two-vps-vpn/etc/ru.nft"
    )
    try:
        with path.open() as f:
            month = re.search(r"^# (\d{4}-\d{2})\b", f.readline()).group(1)
        date = dt.date.fromisoformat(month + "-01")
        return 0 <= (dt.datetime.fromtimestamp(now, dt.timezone.utc).date() - date).days <= 45
    except (OSError, ValueError, AttributeError):
        return False


def endpoint(url):
    if url:
        parsed = urlsplit(url)
        if (
            len(url) > 2048
            or parsed.scheme != "https"
            or not parsed.hostname
            or parsed.username
            or parsed.password
            or parsed.fragment
        ):
            raise ValueError(
                "Enter an HTTPS webhook address, or leave it blank for the server log."
            )
    return url


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def send(url, event):
    body = json.dumps(event, sort_keys=True).encode()
    req = urllib.request.Request(
        url,
        body,
        {"Content-Type": "application/json", "Idempotency-Key": hashlib.sha256(body).hexdigest()},
    )
    with urllib.request.build_opener(NoRedirect).open(req, timeout=7) as response:
        if not 200 <= response.status < 300:
            raise OSError("Notification delivery failed.")


def tick(now=None):
    now = int(time.time()) if now is None else now
    cfg = load(BASE / "config.json", {})
    state = load(BASE / "state.json", {})
    label = "A to B over IPv6 (TCP)" if cfg["role"] == "A" else "Country database on B"
    ok = healthy(cfg, now)
    event = transition(state, ok, now, label)
    state.update(checked=now, healthy=ok)
    if event:
        event.update(server=cfg["role"], pair=cfg["pair"])
        state["history"] = (state.get("history", []) + [event])[-50:]
        if cfg["webhook"]:
            state.setdefault("pending", []).append(event)
        print(json.dumps(event), flush=True)
    write(BASE / "state.json", json.dumps(state))
    while state.get("pending") and cfg["webhook"]:
        try:
            send(cfg["webhook"], state["pending"][0])
        except (OSError, ValueError):
            print("Webhook delivery pending; will retry on the next check.", flush=True)
            return
        state["pending"].pop(0)
        write(BASE / "state.json", json.dumps(state))


def enabled():
    return subprocess.run(["systemctl", "is-active", "--quiet", UNIT + ".timer"]).returncode == 0


def manage(action, d, options):
    previous = load(BASE / "config.json", {})
    if previous and previous["pair"] != d["pair"]:
        raise ValueError("Alert configuration belongs to another pair.")
    if action == "status":
        state = load(BASE / "state.json", {})
        return {
            "enabled": enabled(),
            "webhook": bool(previous.get("webhook")),
            "checked": state.get("checked", 0),
            "healthy": state.get("healthy"),
            "pending": len(state.get("pending", [])),
            "history": state.get("history", []),
        }
    units = {SYSTEM / (UNIT + ".service"): SERVICE, SYSTEM / (UNIT + ".timer"): TIMER}
    if any(path.exists() and not path.read_text().startswith(MARKER) for path in units):
        raise ValueError("An unrelated systemd unit uses the alert service name.")
    BASE.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (BASE / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if action == "undo":
            undo = load(BASE / "previous.json", None)
            if not undo or undo["id"] != options["id"]:
                return {}
            previous, on = undo["config"], undo["enabled"]
        else:
            on = action == "enable"
            write(
                BASE / "previous.json",
                json.dumps({"id": options["id"], "config": previous, "enabled": enabled()}),
            )
            if on:
                previous = {
                    "role": d["role"],
                    "pair": d["pair"],
                    "legacy": d["layout"] == "legacy",
                    "source": d["plan"]["a6"],
                    "target": d["plan"]["b6"],
                    "port": d["plan"]["btcp"],
                    "webhook": endpoint(options["webhook"]),
                }
        if previous:
            write(BASE / "config.json", json.dumps(previous))
        else:
            (BASE / "config.json").unlink(missing_ok=True)
        if on:
            write(BASE / "alerts_node.py", Path(__file__).read_bytes())
            for path, contents in units.items():
                write(path, contents)
            subprocess.run(["systemd-analyze", "verify", *(str(p) for p in units)], check=True)
            subprocess.run(["systemctl", "daemon-reload"], check=True)
            subprocess.run(["systemctl", "enable", "--now", UNIT + ".timer"], check=True)
        elif (SYSTEM / (UNIT + ".timer")).exists():
            subprocess.run(["systemctl", "disable", "--now", UNIT + ".timer"], check=True)
    return {}


if __name__ == "__main__":
    os.umask(0o077)
    with (BASE / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        tick()
