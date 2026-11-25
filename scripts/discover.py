"""Read-only host discovery. This file can be sent to python3 over SSH before installation."""

import glob
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys


def run(*args):
    p = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    return p.stdout.strip() if p.returncode == 0 else ""


def rows(*args):
    return json.loads(run(*args) or "[]")


def main():
    base = Path("/opt/two-vps-vpn")
    result = {
        "machine": Path("/etc/machine-id").read_text().strip(),
        "arch": run("uname", "-m"),
        "systemd": Path("/run/systemd/system").is_dir(),
        "tun": Path("/dev/net/tun").exists(),
        "os": dict(
            line.split("=", 1)
            for line in Path("/etc/os-release").read_text().splitlines()
            if "=" in line
        ),
    }
    result["addresses"] = {d["ifname"]: d.get("addr_info", []) for d in rows("ip", "-j", "address")}
    result["routes"] = {}
    result["selected"] = {}
    for family, dest in (
        (4, "1.1.1.1"),
        (6, sys.argv[1] if len(sys.argv) > 1 else "2606:4700:4700::1111"),
    ):
        result["routes"][family] = rows("ip", "-j", "-" + str(family), "route", "show")
        routes = rows("ip", "-j", "-" + str(family), "route", "get", dest)
        result["selected"][family] = routes[0] if routes else {}
    ports = {"tcp": set(), "udp": set()}
    for proto, flag in (("tcp", "-lnt"), ("udp", "-lnu")):
        for line in run("ss", "-H", flag).splitlines():
            cols = line.split()
            if len(cols) >= 4 and cols[3].rsplit(":", 1)[-1].isdigit():
                ports[proto].add(int(cols[3].rsplit(":", 1)[-1]))
    if shutil.which("docker"):
        for cid in run("docker", "ps", "-q").split():
            for spec, binds in json.loads(
                run("docker", "inspect", "--format", "{{json .NetworkSettings.Ports}}", cid) or "{}"
            ).items():
                proto = spec.rsplit("/", 1)[-1]
                if proto in ports:
                    ports[proto].update(
                        int(v["HostPort"]) for v in binds or [] if v["HostPort"].isdigit()
                    )
    result["ports"] = {k: sorted(v) for k, v in ports.items()}
    result["occupied"] = {}
    for family in ("-4", "-6"):
        rules = run("ip", family, "rule", "show")
        result["occupied"][family] = bool(
            re.search(r"^(21873|21874):", rules, re.M)
            or run("ip", family, "route", "show", "table", "21873")
        )
    result["table"] = bool(
        shutil.which("nft") and run("nft", "list", "table", "inet", "two_vps_vpn")
    )
    result["units"] = [
        n
        for n in ("net", "site", "xray", "awg", "relay", "country.timer")
        if run("systemctl", "is-active", "two-vps-" + n) == "active"
    ]
    result["foreign_units"] = any(
        glob.glob(p + "/two-vps-*")
        for p in ("/etc/systemd/system", "/usr/lib/systemd/system", "/run/systemd/system")
    )
    result["owned"] = (
        json.loads((base / "deployment.json").read_text())
        if (base / "deployment.json").is_file()
        else None
    )
    result["foreign_dir"] = base.exists() and not result["owned"]
    result["phase"] = next((phase for phase in ("configured", "prepared") if (base / phase).is_file()), None)
    result["complete"] = (base / "complete").exists()
    result["legacy"] = None
    if Path("/opt/personal-vpn-relay/nginx.conf").is_file():
        text = Path("/opt/personal-vpn-relay/nginx.conf").read_text()
        a = re.search(r"listen\s+([\d.]+):(\d+)\s*;", text)
        u = re.search(r"listen\s+[\d.]+:(\d+)\s+udp", text)
        dest = re.findall(r"proxy_pass\s+\[([\da-fA-F:]+)\]:(\d+)", text)
        src = re.search(r"proxy_bind\s+([\da-fA-F:]+)", text)
        if a and u and src and len(dest) == 2:
            result["legacy"] = dict(
                role="A",
                a4=a[1],
                a6=src[1],
                b6=dest[0][0],
                atcp=int(a[2]),
                audp=int(u[1]),
                btcp=int(dest[0][1]),
                budp=int(dest[1][1]),
            )
    elif Path("/opt/personal-vpn/etc/awg.conf").is_file():
        result["legacy"] = {"role": "B"}
    result["legacy_present"] = any(
        Path(x).exists()
        for x in ("/opt/personal-vpn", "/opt/personal-vpn-relay", "/opt/personal-vpn-georoute")
    )
    result["legacy_active"] = (
        {
            n: run("systemctl", "is-active", n) == "active"
            for n in (
                "personal-vpn-ipv6",
                "personal-vpn-relay",
                "personal-vpn-georoute",
                "personal-vpn-geo-refresh.timer",
                "personal-xray",
                "personal-awg",
            )
        }
        if result["legacy_present"]
        else {}
    )
    print(json.dumps(result))


if __name__ == "__main__":
    main()
