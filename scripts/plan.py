"""Plan addresses and ports from observed host state, before making changes."""

import hashlib
import ipaddress as ip
import re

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


def choose(host, family, explicit, role):
    rows = addresses(host, family)
    if explicit:
        wanted = str(ip.ip_interface(explicit).ip)
        for addr, dev in rows:
            if addr == wanted:
                return addr, dev
        raise ValueError(f"{role}: the selected IPv{family} address was not found on its interfaces")
    route = host["selected"][str(family)]
    source = route.get("prefsrc") or route.get("src")
    for addr, dev in rows:
        if addr == source:
            return addr, dev
    if len(rows) == 1:
        return rows[0]
    if not rows:
        raise ValueError(f"{role}: a provider-assigned public IPv{family} address is required")
    raise ValueError(f"{role}: multiple IPv{family} addresses found. Specify --{role.lower()}-v{family}")


def port(candidates, busy):
    for v in candidates:
        if v not in busy:
            return v
    raise ValueError("Все порты-кандидаты заняты. Проверьте службы и публикации Docker.")


def pair_id(a, b):
    if a["machine"] == b["machine"]:
        raise ValueError("Both SSH addresses refer to the same machine.")
    return hashlib.sha256((a["machine"] + "|" + b["machine"]).encode()).hexdigest()[:18]


def legacy(a, b):
    if not (a["legacy_present"] or b["legacy_present"]):
        return None
    if (
        not a["legacy"]
        or a["legacy"].get("role") != "A"
        or not b["legacy"]
        or b["legacy"].get("role") != "B"
    ):
        raise ValueError("Only part of the original installation was found. Check the A/B roles and SSH addresses.")
    p = dict(a["legacy"])
    if p["b6"] not in dict(addresses(b, 6)) or p["a4"] not in dict(addresses(a, 4)):
        raise ValueError("The running relay addresses do not match the selected server pair.")
    p["b4"] = choose(b, 4, None, "B")[0]
    return p


def fresh(a, b, args, ask):
    p = {}
    for role, h in (("A", a), ("B", b)):
        if not h["systemd"] or not h["tun"] or h["arch"] != "x86_64":
            raise ValueError(f"{role}: нужны systemd, /dev/net/tun и x86_64")
        if h["os"].get("ID", "").strip('"') != "ubuntu" or h["os"].get("VERSION_ID", "").strip(
            '"'
        ) not in ("22.04", "24.04"):
            raise ValueError(f"{role}: этот установщик рассчитан на Ubuntu 22.04 или 24.04")
        if (
            h["foreign_dir"]
            or h["foreign_units"]
            or h["table"]
            or any(h["occupied"].values())
            or any(x in h["addresses"] for x in ("tvclient0", "tvsite0"))
        ):
            raise ValueError(
                f"{role}: имена служб, таблица 21873, правила или интерфейс уже заняты"
            )
        for family, routes in h["routes"].items():
            for route in routes:
                dest = route.get("dst", "default")
                if dest == "default":
                    continue
                network = ip.ip_network(dest, strict=False)
                if any(network.version == x.version and network.overlaps(x) for x in BLOCKS):
                    raise ValueError(
                        f"{role}: существующий маршрут {dest} пересекается с внутренней сетью VPN"
                    )
        nr = role.lower()
        p[nr + "_machine"] = h["machine"]
        p[nr + "4"], p[nr + "if4"] = choose(h, 4, getattr(args, nr + "_v4"), role)
    p["b6"], p["bif6"] = choose(b, 6, args.b_v6, "B")
    v6 = args.a_v6
    if not addresses(a, 6) and not v6:
        v6 = ask("IPv6 сервера A с длиной префикса из панели хостера")
    p["add_v6"] = False
    p["a_prefix"] = 128
    if v6 and str(ip.ip_interface(v6).ip) not in dict(addresses(a, 6)):
        if "/" not in v6:
            raise ValueError("Для нового IPv6 на A укажите префикс, например /64")
        addr = ip.IPv6Interface(v6)
        if addr.ip not in ip.ip_network("2000::/3"):
            raise ValueError("A: нужен глобальный IPv6 из панели")
        p.update(a6=str(addr.ip), aif6=p["aif4"], a_prefix=addr.network.prefixlen, add_v6=True)
    else:
        p["a6"], p["aif6"] = choose(a, 6, v6, "A")
    selected = a["selected"]["6"]
    default = next(
        (r for r in a["routes"]["6"] if r.get("dst") == "default" and r.get("dev") == p["aif6"]), {}
    )
    gateway = args.a_gateway or selected.get("gateway") or default.get("gateway")
    if not gateway and not default:
        gateway = ask("IPv6-шлюз сервера A из панели хостера")
    p["gateway"] = str(ip.IPv6Address(gateway)) if gateway else ""
    p["add_peer_route"] = (
        p["add_v6"]
        or selected.get("dev") != p["aif6"]
        or (selected.get("prefsrc") or selected.get("src")) != p["a6"]
    )
    if p["a4"] == p["b4"] or p["a6"] == p["b6"]:
        raise ValueError("У A и B должны быть разные адреса")
    for k in ("aif4", "aif6", "bif4", "bif6"):
        if not re.fullmatch(r"[a-zA-Z0-9_.-]{1,15}", p[k]):
            raise ValueError("Неподдерживаемое имя сетевого интерфейса")
    p["sni"] = args.sni.lower()
    if len(p["sni"]) > 253 or not all(
        re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", s) for s in p["sni"].split(".")
    ):
        raise ValueError("SNI должен быть доменным именем")
    for nr, host in (("a", a), ("b", b)):
        p[nr + "tcp"] = port([443, 8443, 9443, *range(10443, 10463)], host["ports"]["tcp"])
        p[nr + "udp"] = port([1234, 51234, *range(51235, 51255)], host["ports"]["udp"])
    p["site"] = port(
        range(51873, 51904), set(a["ports"]["udp"] + b["ports"]["udp"] + [p["audp"], p["budp"]])
    )
    return p
