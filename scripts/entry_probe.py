"""Read only the addresses, routing and occupied resources relevant to the parallel entry."""

import ipaddress
import json
import os
import re
import subprocess
import sys
from pathlib import Path


def rows(*cmd):
    res = subprocess.run(cmd, capture_output=True, text=True)
    return json.loads(res.stdout) if res.returncode == 0 else []


def inspect(role, other6):
    base = Path("/opt/two-vps-entry")
    machine = Path("/etc/machine-id").read_text().strip()
    owned = json.loads((base / "plan.json").read_text()) if (base / "plan.json").is_file() else {}
    if os.geteuid() or (
        base.exists() and (owned.get("role"), owned.get("machine")) != (role, machine)
    ):
        raise ValueError("Root access or an unoccupied installation directory is required.")
    owned.pop("wg", None)
    if not owned:
        names = ["veclient0", "velink0"]
        if any(Path("/sys/class/net", n).exists() for n in names):
            raise ValueError("A proposed interface name is already in use.")
        if (
            subprocess.run(
                ["nft", "list", "table", "inet", "vpn_entry"], capture_output=True
            ).returncode
            == 0
        ):
            raise ValueError("Routing table vpn_entry is already in use.")
        wanted = [
            ipaddress.ip_network(n)
            for n in (
                "10.203.71.0/24",
                "10.203.72.0/30",
                "fd52:f31b:a41::/64",
                "fd52:f31b:a42::/126",
            )
        ]
        for fam in ("-4", "-6"):
            for row in rows("ip", "-j", fam, "route", "show", "table", "all"):
                if row.get("dst", "default") == "default":
                    continue
                net = ipaddress.ip_network(row["dst"], strict=False)
                if any(net.version == n.version and net.overlaps(n) for n in wanted):
                    raise ValueError("An internal address range is already in use: " + str(net))
    gateway = {}
    for fam, dest in (("4", "1.1.1.1"), ("6", other6)):
        selected = rows("ip", "-j", "-" + fam, "route", "get", dest)
        if not selected:
            raise ValueError("Missing IPv" + fam + " route.")
        gateway[fam] = selected[0]
    if gateway["4"]["dev"] != gateway["6"]["dev"]:
        raise ValueError("This entry requires one public uplink interface per VPS.")
    wan = gateway["4"]["dev"]
    if not re.fullmatch(r"[a-zA-Z0-9_.-]{1,15}", wan):
        raise ValueError("Invalid uplink name.")
    for f in ("/proc/sys/net/ipv4/ip_forward", "/proc/sys/net/ipv6/conf/all/forwarding"):
        if Path(f).read_text().strip() != "1":
            raise ValueError("Enable IP forwarding with the original installer first.")
    compat = [
        tab
        for tab in ("personal_vpn_geo" if role == "A" else "personal_vpn_egress", "two_vps_vpn")
        if subprocess.run(
            ["nft", "list", "chain", "inet", tab, "forward"], capture_output=True
        ).returncode
        == 0
    ]
    kernel = tuple(int(x) for x in os.uname().release.split("-")[0].split(".")[:2])
    return dict(
        owned=owned,
        machine=machine,
        wan=wan,
        gw4=gateway["4"].get("gateway"),
        gw6=gateway["6"].get("gateway"),
        compat=compat,
        mark_raw=kernel >= (5, 17),
    )


if __name__ == "__main__":
    print(json.dumps(inspect(*sys.argv[1:])))
