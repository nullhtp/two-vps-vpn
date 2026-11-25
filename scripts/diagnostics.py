"""End-to-end connection checks from the computer running VPN Access."""

import configparser
import json
import subprocess
from pathlib import Path
from urllib.parse import urlsplit

from controller import make_private_subdir
from issues import ISSUES, CheckIssue, cause
from profiles import active_amnezia, active_mac, amnezia, mac_uplink, private, xray

ERRORS = (
    OSError,
    ValueError,
    KeyError,
    configparser.Error,
    RuntimeError,
    subprocess.CalledProcessError,
)
PROTOCOLS = (("Xray", "tcp", "A-Xray.txt"), ("AmneziaWG", "udp", "A-AmneziaVPN.conf"))


def owner_folder(root, pair, override=None):
    if override:
        return Path(override).expanduser().resolve()
    locator = root / pair / "owner-location.json"
    if locator.is_file():
        selected = Path(json.loads(locator.read_text(encoding="utf8")))
        if selected.is_dir():
            return selected
    regular = root / pair / "profiles"
    portable = root / "owner-profiles"
    if regular.is_dir() or not portable.is_dir():
        return regular
    return portable


def verify_endpoint(folder, plan, protocol):
    if protocol == "tcp":
        uri = urlsplit((folder / "A-Xray.txt").read_text(encoding="utf8").strip())
        matches = uri.scheme == "vless" and (uri.hostname, uri.port) == (plan["a4"], plan["atcp"])
    else:
        cfg = configparser.ConfigParser(interpolation=None)
        try:
            cfg.read(folder / "A-AmneziaVPN.conf", encoding="utf8")
            matches = cfg["Peer"]["Endpoint"].strip() == f"{plan['a4']}:{plan['audp']}"
        except (configparser.Error, KeyError):
            matches = False
    if not matches:
        raise CheckIssue("profile")


def remember_folder(root, pair, folder, plan):
    found = False
    for _, protocol, filename in PROTOCOLS:
        if (folder / filename).is_file():
            verify_endpoint(folder, plan, protocol)
            found = True
    if not found:
        raise ValueError("No owner profiles were found in that folder.")
    make_private_subdir(root / pair)
    private(root / pair / "owner-location.json", json.dumps(str(folder)))


def explain(seen, success):
    if seen.get("A") is False:
        return "No packet reached A. Check the profile endpoint, your network and A's inbound firewall."
    if seen.get("B") is False:
        return "B saw no forwarded packet. Check the relay on A and the IPv6 firewalls between A and B."
    if not success:
        return (
            "Check the device credentials, DNS and B's exit routing. Try the other tested profile."
        )
    return "The profile authenticated and both HTTPS exit addresses matched."


def diagnose(hosts, p, folder, bins, targets, active=None):
    results = []
    active = active or active_amnezia()
    uplink = mac_uplink()
    for name, protocol, filename in PROTOCOLS:
        seen, success, code = {}, None, None
        file = folder / filename
        if not file.is_file():
            results.append(
                {
                    "name": name,
                    "file": str(file),
                    "ok": False,
                    "seen": seen,
                    "code": "profile",
                    "detail": " · ".join(ISSUES["profile"]),
                }
            )
            continue
        print(f"Testing {name} via A…", flush=True)
        try:
            verify_endpoint(folder, p, protocol)
            with (
                hosts[0].observe_ingress(p, protocol, seen),
                hosts[1].observe_ingress(p, protocol, seen),
            ):
                success = False
                if protocol == "tcp":
                    xray(folder, "A", bins, targets, uplink)
                elif active:
                    active_mac(active, targets)
                else:
                    amnezia(folder, "A", bins, targets, False, uplink)
                success = True
        except ERRORS as exc:
            code = cause(exc, "client")
        ok = bool(success and all(seen.get(k) for k in ("A", "B")))
        if ok:
            code = "pass"
        elif code not in ("certificate", "profile", "exit", "http"):
            if seen.get("A") is False:
                code = "entry"
            elif seen.get("B") is False:
                code = "relay"
            elif set(seen) != {"A", "B"}:
                code = "observer"
        code = code or "unknown"
        reason = " · ".join(ISSUES[code])
        if active and protocol == "udp":
            reason += " Tested through the active AmneziaVPN interface."
        results.append(
            {
                "name": name,
                "file": str(file),
                "ok": ok,
                "https": success,
                "seen": seen,
                "detail": reason,
                "code": code,
                "active": bool(active and protocol == "udp"),
            }
        )
    return results


def report(rows):
    def mark(value):
        return {True: "yes", False: "no", None: "untested"}[value]

    lines = []
    for row in rows:
        seen = row["seen"]
        lines.extend(
            [
                row["name"] + (" · Working" if row["ok"] else " · Needs attention"),
                f"  Traffic at A: {mark(seen.get('A'))}  |  IPv6 at B: {mark(seen.get('B'))}  |  HTTPS and exits: {mark(row.get('https'))}",
                "  " + row["detail"],
            ]
        )
    return "\n".join(lines)
