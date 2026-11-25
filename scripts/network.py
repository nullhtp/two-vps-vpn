#!/usr/bin/python3
"""systemd hooks. Each hook records its own changes and undoes them in reverse."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

BASE = Path("/opt/two-vps-vpn")
ETC = BASE / "etc"
RUN = Path("/run/two-vps-vpn")
MARK = "0x02000000/0x02000000"
TABLE = "21873"
SITE = "tvsite0"
CLIENT = "tvclient0"


def call(args, **kwargs):
    return subprocess.run(list(map(str, args)), check=True, **kwargs)


class Changes:
    def __init__(self, name):
        RUN.mkdir(mode=0o700, exist_ok=True)
        self.file = RUN / (name + ".jsonl")

    def remember(self, inverse):
        with self.file.open("a") as output:
            output.write(json.dumps(inverse) + "\n")
            output.flush()
            os.fsync(output.fileno())

    def add(self, command, inverse):
        call(command)
        self.remember(inverse)

    def restore(self):
        if not self.file.is_file():
            return
        for cmd in reversed([json.loads(s) for s in self.file.read_text().splitlines()]):
            subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.file.unlink()


def sysctl(name):
    return subprocess.check_output(["sysctl", "-n", name], text=True).strip()


def forwarding(changes, fam, uplink, role):
    name = "net.ipv4.ip_forward" if fam == 4 else "net.ipv6.conf.all.forwarding"
    if sysctl(name) == "1":
        return
    devices = [SITE] if role == "A" else [SITE, CLIENT]
    guard = [
        "nft",
        "add",
        "rule",
        "inet",
        "two_vps_vpn",
        "forward",
        "meta",
        "nfproto",
        "ipv4" if fam == 4 else "ipv6",
    ]
    for dev in devices:
        guard += ["iifname", "!=", dev, "oifname", "!=", dev]
    call(guard + ["drop"])
    if fam == 6:
        ra = f"net.ipv6.conf.{uplink}.accept_ra"
        if sysctl(ra) == "1":
            changes.add(["sysctl", "-qw", ra + "=2"], ["sysctl", "-qw", ra + "=1"])
        # The kernel also changes per-interface flags when all.forwarding is set.
        for path in Path("/proc/sys/net/ipv6/conf").glob("*/forwarding"):
            if path.parent.name != "all":
                key = "net.ipv6.conf." + path.parent.name + ".forwarding"
                changes.remember(["sysctl", "-qw", key + "=" + path.read_text().strip()])
    changes.add(["sysctl", "-qw", name + "=1"], ["sysctl", "-qw", name + "=0"])


def allow(changes, tool, chain, args):
    common = [tool, "-w", "8"]
    rule = args + ["-m", "comment", "--comment", "two-vps-vpn", "-j", "ACCEPT"]
    changes.add(common + ["-I", chain, "1"] + rule, common + ["-D", chain] + rule)


def network(changes, p, role):
    nr = role.lower()
    v4, v6 = p[nr + "4"], p[nr + "6"]
    wan4, wan6 = p[nr + "if4"], p[nr + "if6"]
    if (
        subprocess.run(
            ["nft", "list", "table", "inet", "two_vps_vpn"], capture_output=True
        ).returncode
        == 0
    ):
        raise RuntimeError("The two_vps_vpn firewall table is already in use.")
    batch = (ETC / "firewall.nft").read_bytes()
    if role == "B":
        batch += b"\n" + (ETC / "ru.nft").read_bytes()
    call(["nft", "-c", "-f", "-"], input=batch)
    call(["nft", "-f", "-"], input=batch)
    changes.remember(["nft", "delete", "table", "inet", "two_vps_vpn"])
    if role == "A" and p["add_v6"]:
        pre = [
            "nft",
            "add",
            "rule",
            "inet",
            "two_vps_vpn",
            "input",
            "iifname",
            wan6,
            "ip6",
            "daddr",
            v6,
        ]
        call(pre + ["ct", "state", "established,related", "accept"])
        call(
            pre
            + [
                "icmpv6",
                "type",
                "{",
                "nd-neighbor-solicit,",
                "nd-neighbor-advert,",
                "nd-router-advert,",
                "packet-too-big,",
                "destination-unreachable,",
                "time-exceeded,",
                "parameter-problem",
                "}",
                "accept",
            ]
        )
        call(pre + ["ip6", "saddr", p["b6"], "udp", "dport", str(p["site"]), "accept"])
        call(pre + ["drop"])
        addr = [v6 + "/" + str(p["a_prefix"]), "dev", wan6]
        changes.add(
            ["ip", "-6", "addr", "add", *addr, "noprefixroute"], ["ip", "-6", "addr", "del", *addr]
        )
        for _ in range(30):
            states = json.loads(
                subprocess.check_output(["ip", "-j", "-6", "addr", "show", "dev", wan6])
            )
            records = [i for dev in states for i in dev.get("addr_info", []) if i["local"] == v6]
            if records and not records[0].get("tentative") and not records[0].get("dadfailed"):
                break
            time.sleep(0.2)
        else:
            raise RuntimeError("Server A's IPv6 address failed duplicate address detection.")
    if role == "A" and p["add_peer_route"]:
        if p["gateway"] and p["add_v6"]:
            gateway_route = subprocess.run(
                ["ip", "-6", "route", "get", p["gateway"], "oif", wan6],
                capture_output=True,
            )
            if gateway_route.returncode:
                neighbor = [p["gateway"] + "/128", "dev", wan6]
                changes.add(
                    ["ip", "-6", "route", "add", *neighbor], ["ip", "-6", "route", "del", *neighbor]
                )
        nexthop = ["via", p["gateway"], "dev", wan6, "onlink"] if p["gateway"] else ["dev", wan6]
        dest = [p["b6"] + "/128", *nexthop, "src", v6]
        changes.add(["ip", "-6", "route", "add", *dest], ["ip", "-6", "route", "del", *dest])
    for fam, wan, tool in ((4, wan4, "iptables"), (6, wan6, "ip6tables")):
        forwarding(changes, fam, wan, role)
        protoaddr = v4 if fam == 4 else v6
        remote = p["b6" if role == "A" else "a6"]
        if fam == 6:
            allow(
                changes,
                tool,
                "INPUT",
                ["-i", wan, "-s", remote, "-d", v6, "-p", "udp", "--dport", str(p["site"])],
            )
        if role == "B" or fam == 4:
            for proto in ("tcp", "udp"):
                extra = ["-s", remote] if fam == 6 else []
                allow(
                    changes,
                    tool,
                    "INPUT",
                    [
                        "-i",
                        wan,
                        *extra,
                        "-d",
                        protoaddr,
                        "-p",
                        proto,
                        "--dport",
                        str(p[nr + proto]),
                    ],
                )
        paths = [(SITE, wan)] if role == "A" else [(CLIENT, wan), (CLIENT, SITE)]
        for inside, outside in paths:
            allow(changes, tool, "FORWARD", ["-i", inside, "-o", outside])
            allow(
                changes,
                tool,
                "FORWARD",
                [
                    "-i",
                    outside,
                    "-o",
                    inside,
                    "-m",
                    "conntrack",
                    "--ctstate",
                    "ESTABLISHED,RELATED",
                ],
            )
        if role == "B":
            for pref, action in (("21874", ["prohibit"]), (TABLE, ["lookup", TABLE])):
                rule = ["pref", pref, "fwmark", MARK, *action]
                changes.add(
                    ["ip", f"-{fam}", "rule", "add", *rule], ["ip", f"-{fam}", "rule", "del", *rule]
                )


def interface(changes, p, role, kind):
    name = SITE if kind == "site" else CLIENT
    awg = str(BASE / "bin/awg")
    for _ in range(70):
        if name in subprocess.check_output([awg, "show", "interfaces"], text=True).split():
            break
        time.sleep(0.1)
    call([awg, "setconf", name, ETC / (kind + ".conf")])
    n = 1 if role == "A" else 2
    addresses = (
        (f"10.237.91.{n}/30", f"fd74:88ba:95a0:1::{n}/126")
        if kind == "site"
        else ("10.91.73.1/24", "fd6c:9a87:735e::1/64")
    )
    for fam, addr in zip((4, 6), addresses):
        call(["ip", f"-{fam}", "addr", "add", addr, "dev", name, *(["nodad"] if fam == 6 else [])])
    call(["ip", "link", "set", name, "mtu", "1420" if kind == "site" else "1280", "up"])
    if kind != "site":
        return
    if role == "B":
        for fam in ("-4", "-6"):
            call(["ip", fam, "route", "add", "default", "dev", name, "table", TABLE])
    else:
        nxt = (
            ["via", p["gateway"], "dev", p["aif6"], "onlink"]
            if p["gateway"]
            else ["dev", p["aif6"]]
        )
        route = ["default", *nxt, "table", TABLE]
        changes.add(["ip", "-6", "route", "add", *route], ["ip", "-6", "route", "del", *route])
        changes.add(
            ["ip", "-6", "rule", "add", "pref", TABLE, "iif", name, "lookup", TABLE],
            ["ip", "-6", "rule", "del", "pref", TABLE, "lookup", TABLE],
        )


def main():
    os.umask(0o077)
    kind, action = sys.argv[1:]
    assert kind in ("net", "site", "client") and action in ("up", "down")
    changes = Changes(kind)
    changes.restore()
    if action == "down":
        return
    d = json.loads((BASE / "deployment.json").read_text())
    try:
        if kind == "net":
            network(changes, d["plan"], d["role"])
        else:
            interface(changes, d["plan"], d["role"], kind)
    except BaseException:
        changes.restore()
        raise


if __name__ == "__main__":
    main()
