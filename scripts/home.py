"""Last observed checks on this computer. Opening Home never contacts the servers."""

import hashlib
import json
import platform
import time
from datetime import datetime

from controller import make_private_subdir
from i18n import tr
from profiles import private


def pair_file(root, hosts):
    fields = tuple(hosts.get(k) for k in ("a", "a_port", "b", "b_port", "ssh_config"))
    fingerprint = hashlib.sha256(json.dumps(fields).encode()).hexdigest()[:24]
    return root / "checks" / (fingerprint + ".json")


def read_check(root, hosts):
    if not hosts.get("a") or not hosts.get("b"):
        return {}
    try:
        data = json.loads(pair_file(root, hosts).read_text(encoding="utf-8"))
        if not isinstance(data, dict):
            return {}
        return {
            k: v
            for k, v in data.items()
            if k in ("connection", "servers", "setup")
            and isinstance(v, dict)
            and type(v.get("ok")) is bool
            and type(v.get("time")) is int
            and 0 < v["time"] < 4102444800
        }
    except (ValueError, OSError):
        return {}


def record_check(root, hosts, kind, ok):
    record = read_check(root, hosts)
    record[kind] = {"ok": bool(ok), "time": int(time.time())}
    path = pair_file(root, hosts)
    make_private_subdir(path.parent)
    private(path, json.dumps(record))


def home_view(saved, checks, system=None):
    system = system or platform.system()
    computer = {
        "Darwin": tr("this Mac"),
        "Windows": tr("this Windows PC"),
        "Linux": tr("this Linux computer"),
    }.get(system, tr("this computer"))
    configured = bool(saved.get("a") and saved.get("b"))
    primary = 0 if configured else 4
    if configured and checks.get("setup", {}).get("ok") is False:
        primary = 4
    elif configured and any(
        checks.get(k, {}).get("ok") is False for k in ("servers", "connection")
    ):
        primary = 5
    title = {0: tr("Connect this computer"), 4: tr("Set up my VPN"), 5: tr("Fix connection")}[primary]
    lines = []
    if configured:
        lines.append(
            "A · " + saved["a"].rsplit("@", 1)[-1] + "     B · " + saved["b"].rsplit("@", 1)[-1]
        )
        if saved.get("_direct_active"):
            lines.append(tr("Direct entry · Russian sites leave at A · Other sites leave at B"))
        for kind, label in (("connection", tr("VPN connection")), ("servers", tr("Servers"))):
            if kind in checks:
                check = checks[kind]
                stamp = (
                    datetime.fromtimestamp(check["time"])
                    .astimezone()
                    .strftime(tr("%d %b %Y, %H:%M %Z"))
                )
                status = tr("Passed") if check["ok"] else tr("Needs attention")
                lines.append(tr("{0} · {1} · Checked from {2}, {3}").format(label, status, computer, stamp))
        if not lines[1:]:
            lines.append(tr("No checks recorded on {0} yet.").format(computer))
    else:
        lines.append(tr("Have the IP address and login for each server ready."))
    return primary, title, "\n".join(lines)
