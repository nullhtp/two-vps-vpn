"""Networking for the optional A-terminated profiles. Changes are scoped to two new interfaces."""

import fcntl
import json
import os
import subprocess
import sys
import time
from pathlib import Path

BASE = Path("/opt/two-vps-entry")
NET = Path("/run/vpn-entry.network")
TAG = "vpn-entry-direct"
CLIENT, SITE = "veclient0", "velink0"
DIRECT, FOREIGN = "19610", "19612"


def call(*args, data=None, check=True):
    r = subprocess.run([str(s) for s in args], input=data, text=True, capture_output=True)
    if check and r.returncode:
        # Crypto tool errors can include private values.
        msg = "" if Path(str(args[0])).name in ("wg", "awg") else ": " + r.stderr.strip()[:450]
        raise RuntimeError(f"{args[0]} {args[1]} failed" + msg)
    return r


def plan():
    return json.loads((BASE / "plan.json").read_text())


def nft_table():
    return call("nft", "list", "table", "inet", "vpn_entry", check=False).returncode == 0


def country_lock():
    fp = (BASE / "country.lock").open("a")
    fcntl.flock(fp, fcntl.LOCK_EX)
    return fp


def firewall(p):
    text = (BASE / "firewall.nft").read_text()
    if p["role"] == "A":
        text += "\n" + (BASE / "ru.nft").read_text()
    if nft_table():
        text = "delete table inet vpn_entry\n" + text
    call("nft", "-c", "-f", "-", data=text)
    return text


def forwarding_pairs(p):
    wan = p["wan"]
    pairs = (
        [(SITE, wan, False), (wan, SITE, True)]
        if p["role"] == "B"
        else [
            (CLIENT, wan, False),
            (CLIENT, SITE, False),
            (wan, CLIENT, True),
            (SITE, CLIENT, True),
        ]
    )
    return pairs


def compat(p, enable):
    # Existing host firewalls have their own forward chains, sometimes with a drop policy.
    # Limit every exception to a new interface and its intended next hop.
    for table in p["compat"]:
        base = ["inet", table, "forward"]
        result = call("nft", "-j", "-a", "list", "chain", *base, check=False)
        if result.returncode:
            continue
        rules = [r["rule"] for r in json.loads(result.stdout)["nftables"] if "rule" in r]
        commands = []
        for index, (incoming, outgoing, reply) in enumerate(forwarding_pairs(p)):
            comment = f"{TAG}-{index}"
            handles = [r["handle"] for r in rules if r.get("comment") == comment]
            if enable and not handles:
                state = "ct state established,related " if reply else ""
                commands.append(
                    f'insert rule inet {table} forward iifname "{incoming}" oifname "{outgoing}" {state}accept comment "{comment}"'
                )
            if not enable:
                commands.extend(f"delete rule inet {table} forward handle {h}" for h in handles)
        if commands:
            call("nft", "-f", "-", data="\n".join(commands) + "\n")
    for tool in ("iptables", "ip6tables"):
        for incoming, outgoing, reply in forwarding_pairs(p):
            rule = ["-i", incoming, "-o", outgoing]
            if reply:
                rule += ["-m", "conntrack", "--ctstate", "ESTABLISHED,RELATED"]
            rule += ["-m", "comment", "--comment", TAG, "-j", "ACCEPT"]
            exists = call(tool, "-w", "5", "-C", "FORWARD", *rule, check=False).returncode == 0
            if enable and not exists:
                call(tool, "-w", "5", "-I", "FORWARD", "1", *rule)
            elif not enable and exists:
                call(tool, "-w", "5", "-D", "FORWARD", *rule)


def rules(family, action):
    for pref, mark, table in (
        ("19610", "0x6d10", DIRECT),
        ("19611", "0x6d11", DIRECT),
        ("19612", "0x6d12", FOREIGN),
    ):
        call(
            "ip",
            family,
            "rule",
            action,
            "pref",
            pref,
            "fwmark",
            mark,
            "lookup",
            table,
            check=action == "add",
        )


def net_down(p):
    if not NET.exists():
        return
    compat(p, False)
    if p["role"] == "A":
        for family in ("-4", "-6"):
            rules(family, "del")
            for table in (DIRECT, FOREIGN):
                call("ip", family, "route", "flush", "table", table, check=False)
    if nft_table():
        call("nft", "delete", "table", "inet", "vpn_entry")
    NET.unlink(missing_ok=True)


def net_up(p):
    if NET.exists() or nft_table():
        raise RuntimeError("An entry routing table already exists. Check the network service.")
    if p["role"] == "A":
        for family in ("-4", "-6"):
            prefs = {r.get("priority") for r in json.loads(call("ip", "-j", family, "rule").stdout)}
            if {19610, 19611, 19612} & prefs:
                raise RuntimeError("Policy priority already in use")
            for table in (DIRECT, FOREIGN):
                if call("ip", family, "route", "show", "table", table, check=False).stdout.strip():
                    raise RuntimeError("Policy table already in use")
    with country_lock():
        program = firewall(p)
        NET.touch(mode=0o600, exist_ok=False)
        try:
            call("nft", "-f", "-", data=program)
            if p["role"] == "A":
                for fam, key in (("-4", "4"), ("-6", "6")):
                    call(
                        "ip",
                        fam,
                        "route",
                        "add",
                        "default",
                        "via",
                        p["gw" + key],
                        "dev",
                        p["wan"],
                        "onlink",
                        "src",
                        p["a" + key],
                        "table",
                        DIRECT,
                    )
                    # Keep a terminal failure route if the inter-server interface disappears.
                    call(
                        "ip",
                        fam,
                        "route",
                        "add",
                        "unreachable",
                        "default",
                        "metric",
                        "32000",
                        "table",
                        FOREIGN,
                    )
                    rules(fam, "add")
            compat(p, True)
        except BaseException:
            net_down(p)
            raise


def link_up(p):
    for _ in range(60):
        if SITE in call(BASE / "awg", "show", "interfaces").stdout.split():
            break
        time.sleep(0.1)
    call(BASE / "awg", "setconf", SITE, BASE / "site.conf")
    n = "1" if p["role"] == "A" else "2"
    call("ip", "addr", "add", f"10.203.72.{n}/30", "dev", SITE)
    call("ip", "-6", "addr", "add", f"fd52:f31b:a42::{n}/126", "dev", SITE, "nodad")
    call("sysctl", "-qw", "net.ipv4.conf.velink0.rp_filter=2")
    call("ip", "link", "set", SITE, "mtu", "1280", "up")
    if p["role"] == "A":
        for family in ("-4", "-6"):
            call(
                "ip",
                family,
                "route",
                "add",
                "default",
                "dev",
                SITE,
                "metric",
                "50",
                "table",
                FOREIGN,
            )


def client_up():
    for _ in range(60):
        if CLIENT in call(BASE / "awg", "show", "interfaces").stdout.split():
            break
        time.sleep(0.1)
    # Recreate the derived client config after an interrupted registration or revocation.
    from entry_node import cfg, save_peers

    with open("/run/lock/vpn-entry-peers", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        save_peers(plan(), cfg("peers.json"))
        call(BASE / "awg", "setconf", CLIENT, BASE / "client.conf")
    call("ip", "addr", "add", "10.203.71.1/24", "dev", CLIENT)
    call("ip", "-6", "addr", "add", "fd52:f31b:a41::1/64", "dev", CLIENT, "nodad")
    call("ip", "link", "set", CLIENT, "mtu", "1280", "up")
    call("sysctl", "-qw", "net.ipv4.conf.veclient0.rp_filter=2")


def refresh():
    import country

    country.base = BASE
    country.table = "inet vpn_entry"
    with country_lock():
        country.update()


if __name__ == "__main__":
    os.umask(0o077)
    cmd = sys.argv[1]
    if cmd == "refresh":
        refresh()
    else:
        with open("/run/lock/vpn-entry-network", "a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            p = plan()
            if cmd == "compat":
                if NET.exists():
                    compat(p, True)
            elif cmd == "net-up":
                net_up(p)
            elif cmd == "net-down":
                net_down(p)
            elif cmd == "link-up":
                link_up(p)
            elif cmd == "client-up":
                client_up()
            else:
                raise ValueError("Unknown command")
