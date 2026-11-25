"""Plan addresses and ports from observed host state, before making changes."""

import hashlib
import ipaddress as ip
import re

from issues import ProviderSettingsError

BLOCKS = tuple(
    map(
        ip.ip_network,
        ("10.91.73.0/24", "fd6c:9a87:735e::/64", "10.237.91.0/30", "fd74:88ba:95a0:1::/126"),
    )
)


def addresses(host, family):
    rows = []
    for dev, records in host["addresses"].items():
        for record in records:
            addr = ip.ip_address(record["local"])
            if (
                addr.version != family
                or record["scope"] != "global"
                or record.get("tentative")
                or record.get("dadfailed")
            ):
                continue
            if family == 6 and addr not in ip.ip_network("2000::/3"):
                continue
            if family == 4 and not (
                addr.is_global or str(addr).startswith(("192.0.2.", "198.51.100.", "203.0.113."))
            ):
                continue
            rows.append((str(addr), dev))
    return rows


def choose(host, family, explicit, role, ask=None):
    rows = addresses(host, family)
    if explicit:
        wanted = str(ip.ip_interface(explicit).ip)
        for addr, dev in rows:
            if addr == wanted:
                return addr, dev
        raise ValueError(
            f"{role}: the selected IPv{family} address was not found on its interfaces"
        )
    route = host["selected"][str(family)]
    source = route.get("prefsrc") or route.get("src")
    for addr, dev in rows:
        if addr == source:
            return addr, dev
    if len(rows) == 1:
        return rows[0]
    if not rows:
        if family == 6:
            raise ProviderSettingsError(
                role, "address", f"Ask the provider to assign and enable IPv6 on server {role}."
            )
        raise ValueError(
            f"Server {role} needs a public IPv{family}. Ask the provider to assign and enable IPv{family} on server {role}, then reopen setup."
        )
    if ask:
        choices = {str(i): row for i, row in enumerate(rows, 1)}
        options = "\n".join(f"  {i}. {row[0]}" for i, row in choices.items())
        while True:
            value = (
                ask(
                    f"Server {role} has several IPv{family} addresses. Choose the one in your provider's panel.\n"
                    + options
                    + "\nEnter a number, or press Enter to use the first address"
                )
                or "1"
            )
            if value in choices:
                return choices[value]
    raise ValueError(
        f"{role}: multiple IPv{family} addresses found. Specify --{role.lower()}-v{family}"
    )


def port(candidates, busy):
    for v in candidates:
        if v not in busy:
            return v
    raise ValueError(
        "All candidate VPN ports are occupied. Check existing services and Docker port mappings."
    )


def pair_id(a, b):
    if a["machine"] == b["machine"]:
        raise ValueError("Both SSH addresses refer to the same machine.")
    return hashlib.sha256((a["machine"] + "|" + b["machine"]).encode()).hexdigest()[:18]


def legacy(a, b, b4=None, ask=None):
    if not (a["legacy_present"] or b["legacy_present"]):
        return None
    if (
        not a["legacy"]
        or a["legacy"].get("role") != "A"
        or not b["legacy"]
        or b["legacy"].get("role") != "B"
    ):
        raise ValueError(
            "Only part of the original installation was found. Check the A/B roles and SSH addresses."
        )
    p = dict(a["legacy"])
    if p["b6"] not in dict(addresses(b, 6)) or p["a4"] not in dict(addresses(a, 4)):
        raise ValueError("The running relay addresses do not match the selected server pair.")
    p["b4"] = choose(b, 4, b4, "B", ask)[0]
    return p


def fresh(a, b, args, ask):
    p = {}
    guided_ask = ask if getattr(args, "command", None) == "setup" else None
    for role, h in (("A", a), ("B", b)):
        if not h["systemd"] or not h["tun"] or h["arch"] != "x86_64":
            raise ValueError(
                f"Server {role} needs a 64-bit Intel/AMD VPS with systemd and TUN. Ask the provider to enable /dev/net/tun."
            )
        if h["os"].get("ID", "").strip('"') != "ubuntu" or h["os"].get("VERSION_ID", "").strip(
            '"'
        ) not in ("22.04", "24.04"):
            raise ValueError(
                f"Server {role} needs Ubuntu 22.04 or 24.04. Choose one of these images for a fresh VPS."
            )
        if (
            h["foreign_dir"]
            or h["foreign_units"]
            or h["table"]
            or any(h["occupied"].values())
            or any(x in h["addresses"] for x in ("tvclient0", "tvsite0"))
        ):
            raise ValueError(
                f"Server {role} already uses a service, interface or routing rule reserved for this VPN."
            )
        for family, routes in h["routes"].items():
            for route in routes:
                dest = route.get("dst", "default")
                if dest == "default":
                    continue
                network = ip.ip_network(dest, strict=False)
                if any(network.version == x.version and network.overlaps(x) for x in BLOCKS):
                    raise ValueError(
                        f"Server {role}: an existing route ({dest}) overlaps the VPN network."
                    )
        nr = role.lower()
        p[nr + "_machine"] = h["machine"]
        p[nr + "4"], p[nr + "if4"] = choose(h, 4, getattr(args, nr + "_v4"), role, guided_ask)
    p["b6"], p["bif6"] = choose(b, 6, args.b_v6, "B")
    v6 = args.a_v6
    if not addresses(a, 6) and not v6:
        v6 = ask(
            "Server A has no public IPv6 configured. Paste its assigned IPv6 from the provider's network panel (blank if none)"
        )
        if not v6:
            raise ProviderSettingsError(
                "A",
                "address",
                "Ask the provider to enable public IPv6 on server A and supply its address, prefix length and gateway.",
            )
    if v6 and not addresses(a, 6) and "/" not in v6 and guided_ask:
        try:
            args.a_v6 = str(ip.IPv6Address(v6))
        except ValueError:
            raise ProviderSettingsError(
                "A", "address", "Copy the full IPv6 address for server A from its provider panel."
            ) from None
        prefix = ask(
            "Copy the IPv6 prefix length for server A from that panel (e.g. 48 or 64)"
        ).lstrip("/")
        if not prefix.isascii() or not prefix.isdigit() or len(prefix) > 3 or int(prefix) > 128:
            raise ProviderSettingsError(
                "A", "prefix", "Ask the provider for server A's IPv6 prefix length (0 to 128)."
            )
        v6 += "/" + prefix
    if v6 and guided_ask:
        try:
            selected_v6 = ip.IPv6Interface(v6)
            if selected_v6.ip not in ip.ip_network("2000::/3"):
                raise ValueError
        except ValueError:
            args.a_v6 = None
            raise ProviderSettingsError(
                "A",
                "address",
                "Copy the public IPv6 address and prefix for server A from its provider panel.",
            ) from None
        args.a_v6 = v6
    p["add_v6"] = False
    p["a_prefix"] = 128
    if v6 and str(ip.ip_interface(v6).ip) not in dict(addresses(a, 6)):
        if "/" not in v6:
            raise ValueError("Include the IPv6 prefix assigned to A, e.g. /64.")
        addr = ip.IPv6Interface(v6)
        if addr.ip not in ip.ip_network("2000::/3"):
            raise ValueError("Server A needs a public IPv6 address from its provider.")
        p.update(a6=str(addr.ip), aif6=p["aif4"], a_prefix=addr.network.prefixlen, add_v6=True)
    else:
        p["a6"], p["aif6"] = choose(a, 6, v6, "A", guided_ask)
    selected = a["selected"]["6"]
    default = next(
        (r for r in a["routes"]["6"] if r.get("dst") == "default" and r.get("dev") == p["aif6"]), {}
    )
    gateway = args.a_gateway or selected.get("gateway") or default.get("gateway")
    if not gateway and not default:
        gateway = ask("Copy the IPv6 gateway for server A from the provider's network panel")
        if not gateway:
            raise ProviderSettingsError(
                "A", "gateway", "Ask the provider for server A's IPv6 gateway."
            )
    try:
        p["gateway"] = str(ip.IPv6Address(gateway)) if gateway else ""
    except ValueError:
        if not guided_ask:
            raise
        args.a_gateway = None
        raise ProviderSettingsError(
            "A", "gateway", "Copy the IPv6 gateway for server A from its provider panel."
        ) from None
    if guided_ask and gateway:
        args.a_gateway = p["gateway"]
    p["add_peer_route"] = (
        p["add_v6"]
        or selected.get("dev") != p["aif6"]
        or (selected.get("prefsrc") or selected.get("src")) != p["a6"]
    )
    if p["a4"] == p["b4"] or p["a6"] == p["b6"]:
        raise ValueError("Servers A and B must have different addresses.")
    for k in ("aif4", "aif6", "bif4", "bif6"):
        if not re.fullmatch(r"[a-zA-Z0-9_.-]{1,15}", p[k]):
            raise ValueError("Unsupported network interface name.")
    p["sni"] = args.sni.lower()
    if len(p["sni"]) > 253 or not all(
        re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", s) for s in p["sni"].split(".")
    ):
        raise ValueError("The REALITY server name must be a domain name.")
    for nr, host in (("a", a), ("b", b)):
        p[nr + "tcp"] = port([443, 8443, 9443, *range(10443, 10463)], host["ports"]["tcp"])
        p[nr + "udp"] = port([1234, 51234, *range(51235, 51255)], host["ports"]["udp"])
    p["site"] = port(
        range(51873, 51904), set(a["ports"]["udp"] + b["ports"]["udp"] + [p["audp"], p["budp"]])
    )
    return p
