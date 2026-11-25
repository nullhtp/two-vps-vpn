"""Read-only end of deployment checks, also usable on the original installation."""

import json
from pathlib import Path
import socket
import subprocess
import sys
import time

role, layout, arg, raw = sys.argv[1:]
p = json.loads(raw)
legacy = layout == "legacy"
base = Path("/opt/personal-vpn-georoute" if legacy else "/opt/two-vps-vpn")
binary = base / ("awg" if legacy else "bin/awg")
iface = "pvru0" if legacy else "tvsite0"
table = "personal_vpn_geo" if legacy else "two_vps_vpn"


def member(ip, fam):
    return (
        subprocess.run(
            ["nft", "get", "element", "inet", table, "ru" + str(fam), "{", ip, "}"],
            capture_output=True,
        ).returncode
        == 0
    )


def targets():
    subprocess.run(
        ["nft", "list", "chain", "inet", table, "choose"], stdout=subprocess.DEVNULL, check=True
    )
    out = []
    tests = [(4, "ip.brazya.ru", "/", True), (4, "api.ipify.org", "/", False)]
    if arg == "dual":
        tests += [(6, "yandex.ru", "/internet/", True), (6, "api6.ipify.org", "/", False)]
    for fam, host, path, ru in tests:
        family = socket.AF_INET if fam == 4 else socket.AF_INET6
        addrs = socket.getaddrinfo(host, 443, family, socket.SOCK_STREAM)
        address = next((r[4][0] for r in addrs if member(r[4][0], fam) == ru), None)
        if not address:
            raise RuntimeError("The internet test site has changed networks: " + host)
        out.append(
            {
                "Host": host,
                "Path": path,
                "IP": address,
                "Expect": p[("a" if ru else "b") + str(fam)],
            }
        )
    return out


if arg in ("v4", "dual"):
    print(json.dumps(targets()))
else:
    if role == "A":
        with socket.socket(socket.AF_INET6, socket.SOCK_STREAM) as sock:
            sock.settimeout(9)
            sock.bind((p["a6"], 0))
            sock.connect((p["b6"], p["btcp"]))
    limit = time.monotonic() + (30 if arg == "wait" else 0)
    while True:
        raw_time = subprocess.check_output(
            [str(binary), "show", iface, "latest-handshakes"], text=True
        ).strip()
        handshake = int(raw_time.split()[-1]) if raw_time else 0
        age = int(time.time()) - handshake
        if handshake and 0 <= age < 210:
            break
        if time.monotonic() >= limit:
            raise RuntimeError(role + ": no recent VPN handshake between A and B. Check IPv6 and the providers' firewalls.")
        time.sleep(1)
    if role == "B":
        timer = "personal-vpn-geo-refresh.timer" if legacy else "two-vps-country.timer"
        subprocess.run(["systemctl", "is-enabled", "--quiet", timer], check=True)
        subprocess.run(["systemctl", "is-active", "--quiet", timer], check=True)
    print(json.dumps({"handshake_age": age}))
