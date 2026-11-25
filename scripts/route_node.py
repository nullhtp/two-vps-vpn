"""Read the live selector and kernel route on B, for a new VPN connection."""

import ipaddress
import json
import re
import socket
import subprocess
import sys
from pathlib import Path


def output(*cmd):
    return subprocess.check_output(cmd, text=True, timeout=15)


def matches(table, network, address):
    if isinstance(network, str) and network.startswith("@"):
        name = network[1:]
        if not re.fullmatch(r"[a-zA-Z0-9_]+", name):
            raise ValueError("Unknown destination set")
        p = subprocess.run(
            ["nft", "get", "element", "inet", table, name, "{", str(address), "}"],
            capture_output=True,
            text=True,
            env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LC_ALL": "C"},
        )
        if p.returncode and "No such file" not in p.stderr and "not found" not in p.stderr:
            raise ValueError("Could not read the active destination set")
        if p.returncode:
            # Missing set and missing element can return the same errno.
            output("nft", "-t", "list", "set", "inet", table, name)
        return p.returncode == 0
    if isinstance(network, dict) and "prefix" in network:
        network = "{addr}/{len}".format(**network["prefix"])
    if isinstance(network, dict) and "set" in network:
        return any(matches(table, entry, address) for entry in network["set"])
    return address in ipaddress.ip_network(network, strict=False)


def selected_mark(rules, table, address):
    mark = 0
    packet_mark = 0
    for rule in rules:
        for expr in rule["expr"]:
            if "counter" in expr:
                continue
            if "match" in expr:
                m = expr["match"]
                left, right, op = m["left"], m["right"], m["op"]
                if left == {"ct": {"key": "state"}} and right == "new" and op in ("in", "=="):
                    continue
                if left == {"&": [{"ct": {"key": "mark"}}, 33554432]} and right == 0 and op == "!=":
                    if not mark:
                        break
                    continue
                field = left.get("payload", {}) if isinstance(left, dict) else {}
                if field.get("field") != "daddr" or op not in ("==", "!=", "in"):
                    raise ValueError("Unrecognized live routing condition")
                if field["protocol"] != ("ip" if address.version == 4 else "ip6"):
                    break
                if matches(table, right, address) == (op == "!="):
                    break
            elif "mangle" in expr:
                key, val = expr["mangle"]["key"], expr["mangle"]["value"]
                if key not in ({"ct": {"key": "mark"}}, {"meta": {"key": "mark"}}):
                    raise ValueError("Unrecognized routing action")
                if val == {"|": [key, 33554432]}:
                    updated = (mark if "ct" in key else packet_mark) | 33554432
                elif type(val) is int:
                    updated = val
                else:
                    raise ValueError("Unrecognized routing mark")
                if "ct" in key:
                    mark = updated
                else:
                    packet_mark = updated
            elif "return" in expr:
                return packet_mark
            else:
                raise ValueError("Unrecognized live routing rule")
    return packet_mark


def inspect(layout, name):
    legacy = layout == "legacy"
    table = "personal_vpn_geo" if legacy else "two_vps_vpn"
    base = Path("/opt/personal-vpn-georoute" if legacy else "/opt/two-vps-vpn/etc")
    with (base / "ru.nft").open() as f:
        release = re.search(r"\d{4}-\d{2}", f.readline()).group()
    chain = json.loads(output("nft", "-j", "list", "chain", "inet", table, "choose"))
    rules = [item["rule"] for item in chain["nftables"] if "rule" in item]
    if not rules:
        raise ValueError("The VPN exit selector is empty.")
    addresses = {
        ipaddress.ip_address(row[4][0])
        for row in socket.getaddrinfo(name, None, type=socket.SOCK_STREAM)
    }
    rows = []
    for ip in sorted(addresses, key=lambda addr: (addr.version, int(addr))):
        result = {"ip": str(ip), "exit": "Unknown"}
        if not ip.is_global or ip.is_multicast:
            result["exit"] = "Special address"
        else:
            try:
                mark = selected_mark(rules, table, ip)
                family = "-" + str(ip.version)
                route = json.loads(
                    output("ip", "-j", family, "route", "get", str(ip), "mark", str(mark))
                )[0]
                dev = route["dev"]
                if dev == ("pvru0" if legacy else "tvsite0"):
                    result["exit"] = "A"
                elif dev in {
                    r.get("dev")
                    for r in json.loads(output("ip", "-j", family, "route", "show", "default"))
                }:
                    result["exit"] = "B"
                result["interface"] = dev
            except (ValueError, KeyError, subprocess.SubprocessError) as exc:
                result["reason"] = str(exc)
        rows.append(result)
    return {"month": release, "addresses": rows}


if __name__ == "__main__":
    print(json.dumps(inspect(*sys.argv[1:])))
