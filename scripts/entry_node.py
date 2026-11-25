"""Install or manage the independent A-terminated VPN. Keys are exchanged only over SSH stdin."""

import fcntl
import json
import os
import ipaddress
import socket
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

from configs import AWG, awg_conf, kv, render, xray_config
from entry_net import BASE, CLIENT, NET, call, country_lock, firewall, nft_table, plan

UNIT = Path("/etc/systemd/system")
TAG = "# Managed by two-vps-vpn direct entry\n"
RUN = "/usr/bin/python3 /opt/two-vps-entry/entry_net.py "
os.umask(0o077)


def write(path, content, mode=0o600, backup=True):
    value = content.encode() if isinstance(content, str) else content
    if path.is_symlink():
        raise ValueError("Refusing to replace a symbolic link: " + path.name)
    if path.exists():
        if path.read_bytes() == value:
            return
        if backup:
            dest = BASE / "before"
            dest.mkdir(mode=0o700, exist_ok=True)
            shutil.copy2(path, dest / (path.name + "." + str(time.time_ns())))
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        tmp = Path(f.name)
        try:
            os.fchmod(f.fileno(), mode)
            f.write(value)
            f.flush()
            os.fsync(f.fileno())
        except BaseException:
            tmp.unlink(missing_ok=True)
            raise
    try:
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)


def put_unit(name, content):
    path = UNIT / name
    if path.exists() and not path.read_text().startswith(TAG):
        raise ValueError("A different service owns " + name)
    path.parent.mkdir(mode=0o755, parents=True, exist_ok=True)
    write(path, TAG + content, 0o644)


def cfg(name):
    return json.loads((BASE / name).read_text())


def generate(p):
    wg = BASE / "awg"
    secret = call(wg, "genkey").stdout.strip()
    identity = dict(
        site_private=secret, site_public=call(wg, "pubkey", data=secret + "\n").stdout.strip()
    )
    if p["role"] == "A":
        key = call(BASE / "awg", "genkey").stdout.strip()
        vals = dict(
            line.split(":", 1)
            for line in call(BASE / "xray", "x25519").stdout.splitlines()
            if ":" in line
        )
        identity.update(
            private=key,
            public=call(BASE / "awg", "pubkey", data=key + "\n").stdout.strip(),
            header=call(BASE / "awg", "genkey").stdout.strip(),
            uuid=str(uuid.uuid4()),
            sid=secrets.token_hex(8),
            path="/" + secrets.token_urlsafe(16),
            reality_private=next(
                v.strip() for k, v in vals.items() if k.lower().startswith("private")
            ),
            reality_public=next(
                v.strip() for k, v in vals.items() if k.lower().startswith(("public", "password"))
            ),
        )
    write(BASE / "identity.json", json.dumps(identity))


def init(here):
    p = json.loads((here / "request.json").read_text())
    if p["machine"] != Path("/etc/machine-id").read_text().strip() or os.geteuid():
        raise ValueError("Server identity or root privilege changed.")
    old = cfg("plan.json") if (BASE / "plan.json").is_file() else {}
    old.pop("wg", None)
    if BASE.exists() and old != p:
        raise ValueError("This directory belongs to a different installation.")
    BASE.mkdir(mode=0o755, exist_ok=True)
    BASE.chmod(0o755)
    write(BASE / "plan.json", json.dumps(p))
    for name in ("entry_net.py", "entry_node.py", "configs.py", "guest_node.py", "country.py"):
        write(BASE / name, (here / name).read_bytes(), 0o600)
    for name in ("awg", "amneziawg-go"):
        write(BASE / name, (here / name).read_bytes(), 0o700)
    if p["role"] == "A":
        write(BASE / "xray", (here / "xray").read_bytes(), 0o755)
        if not (BASE / "ru.nft").exists():
            write(BASE / "ru.nft", (here / "ru.nft").read_bytes())
        if not (BASE / "peers.json").exists():
            write(BASE / "peers.json", "{}")
    tokens = {k.upper(): v for k, v in p.items()}
    new_rules = render((here / "firewall.in").read_text(), tokens)
    rules_path = BASE / "firewall.nft"
    changed = not rules_path.exists() or rules_path.read_text() != new_rules
    with country_lock():
        write(rules_path, new_rules)
        program = firewall(p)
        if changed and NET.exists() and nft_table():
            call("nft", "-f", "-", data=program)
    if not (BASE / "identity.json").exists():
        generate(p)
    identity = cfg("identity.json")
    result = {"public": identity["site_public"]}
    if p["role"] == "B":
        if "site_header" not in identity:
            identity["site_header"] = call(BASE / "awg", "genkey").stdout.strip()
            identity["site_psk"] = call(BASE / "awg", "genpsk").stdout.strip()
            write(BASE / "identity.json", json.dumps(identity))
        result.update(header=identity["site_header"], psk=identity["site_psk"])
    return result


def units(p):
    boot = "[Install]\nWantedBy=multi-user.target\n"
    common = "[Unit]\nWants=network-online.target\nAfter=network-online.target docker.service "
    after = "personal-vpn-ipv6.service personal-vpn-georoute.service personal-awg.service two-vps-net.service\n"
    net = "Requires=vpn-entry-network.service\nAfter=vpn-entry-network.service\n"
    oneshot = "[Service]\nType=oneshot\nRemainAfterExit=yes\nUMask=0077\n"
    put_unit(
        "vpn-entry-network.service",
        common
        + after
        + "Description=Direct entry routing\n"
        + oneshot
        + "ExecStart="
        + RUN
        + "net-up\nExecStop="
        + RUN
        + "net-down\n"
        + boot,
    )
    put_unit(
        "vpn-entry-link.service",
        "[Unit]\nDescription=Encrypted IPv6 transit to the other VPS\n"
        + net
        + "[Service]\nType=simple\nEnvironment=WG_PROCESS_FOREGROUND=1\nUMask=0077\n"
        + "ExecStart=/opt/two-vps-entry/amneziawg-go -f velink0\nExecStartPost="
        + RUN
        + "link-up\nRestart=on-failure\nRestartSec=3\n"
        + boot,
    )
    # Reapply the few interface-specific forwarding rules if an older firewall reloads its table.
    parents = {
        "personal_vpn_geo": "personal-vpn-georoute",
        "personal_vpn_egress": "personal-awg",
        "two_vps_vpn": "two-vps-net",
    }
    for tab in p["compat"]:
        put_unit(
            parents[tab] + ".service.d/80-vpn-entry.conf",
            "[Service]\nExecStartPost=" + RUN + "compat\n",
        )
    if p["role"] != "A":
        return
    put_unit(
        "vpn-entry-awg.service",
        "[Unit]\nDescription=AmneziaWG clients on A\n"
        + net
        + "[Service]\nType=simple\nEnvironment=WG_PROCESS_FOREGROUND=1\nUMask=0077\n"
        "ExecStart=/opt/two-vps-entry/amneziawg-go -f veclient0\nExecStartPost="
        + RUN
        + "client-up\nRestart=on-failure\nRestartSec=3\n"
        + boot,
    )
    cap = "CAP_NET_RAW" if p["mark_raw"] else "CAP_NET_ADMIN"
    xr = "/opt/two-vps-entry/xray run "
    put_unit(
        "vpn-entry-xray.service",
        "[Unit]\nDescription=VLESS REALITY XHTTP on A\n"
        + net
        + "[Service]\nDynamicUser=true\nLoadCredential=xray.json:/opt/two-vps-entry/xray.json\n"
        "UMask=0077\nNoNewPrivileges=yes\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\n"
        "RestrictNamespaces=yes\nRestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK\n"
        "AmbientCapabilities="
        + cap
        + "\nCapabilityBoundingSet="
        + cap
        + "\nExecStartPre="
        + xr
        + "-test -config %d/xray.json\n"
        "ExecStart=" + xr + "-config %d/xray.json\nRestart=on-failure\nRestartSec=3\n" + boot,
    )
    put_unit(
        "vpn-entry-country.service",
        "[Unit]\nDescription=Refresh Russian addresses on A\nAfter=vpn-entry-network.service\n"
        "[Service]\nType=oneshot\nUMask=0077\nExecStart=" + RUN + "refresh\n",
    )
    put_unit(
        "vpn-entry-country.timer",
        "[Unit]\nDescription=Keep the Russian destination list current on A\n"
        "[Timer]\nOnCalendar=*-*-* 04:45:00 UTC\nRandomizedDelaySec=25m\nPersistent=yes\n[Install]\nWantedBy=timers.target\n",
    )


def configure(p, req):
    from guest_node import key

    s = cfg("identity.json")
    peer = key(req["peer"])
    side = p["role"]
    allowed = "0.0.0.0/0, ::/0" if side == "A" else "10.203.72.1/32, fd52:f31b:a42::1/128"
    endpoint = f"[{p['b6']}]:{p['site']}" if side == "A" else None
    site = awg_conf(
        s["site_private"],
        0 if side == "A" else p["site"],
        key(req["header"]),
        peer,
        key(req["psk"]),
        allowed,
        endpoint,
    )
    write(BASE / "site.conf", site)
    if side == "A":
        data = json.loads(xray_config({"sni": p["sni"], "btcp": p["usertcp"]}, s))
        data["inbounds"][0]["listen"] = p["a4"]
        data["outbounds"][0]["streamSettings"] = {"sockopt": {"mark": 0x6D10}}
        write(BASE / "xray.json", json.dumps(data))
        call(BASE / "xray", "run", "-test", "-config", BASE / "xray.json")
    units(p)
    call("systemctl", "daemon-reload")
    return {}


def save_peers(p, peers):
    s = cfg("identity.json")
    txt = "[Interface]\n" + kv(
        dict(
            PrivateKey=s["private"], ListenPort=p["userudp"], HeaderProtectionKey=s["header"], **AWG
        )
    )
    for item in peers.values():
        txt += "\n[Peer]\n" + kv(
            dict(PublicKey=item["public"], PresharedKey=item["psk"], AllowedIPs=addresses(item))
        )
    write(BASE / "peers.json", json.dumps(peers))
    write(BASE / "client.conf", txt)


def addresses(item):
    slot = item["slot"]
    return f"10.203.71.{slot}/32" + (f", fd52:f31b:a41::{slot:x}/128" if item["owner"] else "")


def peer_action(p, req):
    from guest_node import key, label

    if p["role"] != "A":
        raise ValueError("Client keys are managed on A.")
    peers = cfg("peers.json")
    action = req["action"]
    running = Path("/sys/class/net", CLIENT).exists()
    if action == "list":
        times = {}
        if running:
            times = dict(
                line.split()
                for line in call(
                    BASE / "awg", "show", CLIENT, "latest-handshakes"
                ).stdout.splitlines()
            )
        return {
            "devices": [
                dict(
                    name=row["name"],
                    public=row["public"],
                    seen=int(times.get(row["public"], 0)),
                    owner=row["owner"],
                )
                for row in peers.values()
            ]
        }
    name = label(req["name"])
    item = peers.get(name.casefold())
    public = key(req["public"])
    if req.get("existing") and not item:
        raise ValueError("This device was revoked. Refresh Devices.")
    reopened = bool(item)
    if any(
        row["public"] == public and name.casefold() != name_id for name_id, row in peers.items()
    ):
        raise ValueError("This key already belongs to another device.")
    if item and item["public"] != public:
        raise ValueError("This name already belongs to a different device key.")
    if action == "revoke":
        if item and item["owner"]:
            raise ValueError("The owner profile must be kept.")
        if running:
            call(BASE / "awg", "set", CLIENT, "peer", public, "remove")
        # Keep the device in the inventory if live removal fails, so the operator can retry.
        if item:
            del peers[name.casefold()]
            save_peers(p, peers)
        return {"revoked": bool(item)}
    owner = name.casefold() == "owner"
    if not item:
        used = {r["slot"] for r in peers.values()}
        slot = 2 if owner else next((n for n in range(3, 255) if n not in used), None)
        if slot is None:
            raise ValueError("This address pool is full.")
        item = dict(
            name=name,
            public=public,
            owner=owner,
            slot=slot,
            psk=call(BASE / "awg", "genpsk").stdout.strip(),
        )
        peers[name.casefold()] = item
    save_peers(p, peers)
    if running:
        call(
            BASE / "awg",
            "set",
            CLIENT,
            "peer",
            public,
            "preshared-key",
            "/dev/stdin",
            "allowed-ips",
            addresses(item),
            data=item["psk"] + "\n",
        )
    s = cfg("identity.json")
    out = dict(
        name=item["name"],
        address=addresses(item),
        public=s["public"],
        header=s["header"],
        psk=item["psk"],
    )
    out["reopened"] = reopened
    if owner:
        out.update({k: s[k] for k in ("uuid", "reality_public", "sid", "path")})
    return out


def service(p, action):
    net = "vpn-entry-network.service"
    link = "vpn-entry-link.service"
    frontend = (
        ["vpn-entry-awg.service", "vpn-entry-xray.service", "vpn-entry-country.timer"]
        if p["role"] == "A"
        else []
    )
    if action == "front":
        call("systemctl", "start", net, *frontend)
    elif action == "up":
        call("systemctl", "enable", "--now", net, link, *frontend)
    elif action == "rollback":
        if frontend:
            call("systemctl", "stop", "vpn-entry-country.service")
        call("systemctl", "disable", "--now", *frontend, link, net)
    return {}


def destinations(name, p):
    answers = {row[4][0] for row in socket.getaddrinfo(name, 443, type=socket.SOCK_STREAM)}
    rows = []
    for address in sorted(answers, key=lambda a: (ipaddress.ip_address(a).version, a)):
        ip = ipaddress.ip_address(address)
        exit_name = "Special address"
        if ip.is_global and not ip.is_multicast:
            ru = (
                call(
                    "nft",
                    "get",
                    "element",
                    "inet",
                    "vpn_entry",
                    "ru" + str(ip.version),
                    "{",
                    address,
                    "}",
                    check=False,
                ).returncode
                == 0
            )
            mark = "0x6d11" if ru else "0x6d12"
            r = call(
                "ip",
                "-j",
                "-" + str(ip.version),
                "route",
                "get",
                address,
                "mark",
                mark,
                check=False,
            )
            dev = json.loads(r.stdout)[0].get("dev") if r.returncode == 0 else None
            exit_name = (
                "A"
                if ru and dev == p["wan"]
                else "B"
                if not ru and dev == "velink0"
                else "Unavailable"
            )
        rows.append({"ip": address, "exit": exit_name})
    return rows


def targets(p, offline):
    out = []
    for fam, host, path, side in [
        (4, "ip.brazya.ru", "/", "A"),
        (4, "api.ipify.org", "/", "B"),
        (6, "yandex.ru", "/internet/", "A"),
        (6, "api6.ipify.org", "/", "B"),
    ]:
        if offline and side == "B":
            continue
        rows = destinations(host, p)
        addr = next(
            (
                x["ip"]
                for x in rows
                if ipaddress.ip_address(x["ip"]).version == fam and x["exit"] == side
            ),
            None,
        )
        if not addr:
            raise ValueError("No verified IPv" + str(fam) + " route to " + host + " via " + side)
        out.append(dict(Host=host, IP=addr, Path=path, Expect=p[side.lower() + str(fam)]))
    return out


def main():
    if Path(__file__).name == "node.py":
        return init(Path(__file__).resolve().parent)
    p = plan()
    req = json.load(sys.stdin)
    if req.get("pair") != p["pair"] or p["machine"] != Path("/etc/machine-id").read_text().strip():
        raise ValueError("Server pair identity mismatch.")
    action = req["action"]
    if action == "configure":
        return configure(p, req)
    if action in ("peer", "list", "revoke"):
        with open("/run/lock/vpn-entry-peers", "a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            return peer_action(p, req)
    if action in ("front", "up", "rollback"):
        return service(p, action)
    if action == "targets":
        return targets(p, req.get("offline", False))
    if action == "route":
        with (BASE / "ru.nft").open() as source:
            month = source.readline().split()[1]
        return {"addresses": destinations(req["name"], p), "month": month}
    if action == "status":
        names = ["network", "link"] + (["awg", "xray"] if p["role"] == "A" else [])
        info = {
            n: call("systemctl", "is-active", "vpn-entry-" + n, check=False).stdout.strip()
            for n in names
        }
        if info["link"] == "active":
            info["handshake"] = max(
                [0]
                + [
                    int(l.split()[-1])
                    for l in call(
                        BASE / "awg", "show", "velink0", "latest-handshakes"
                    ).stdout.splitlines()
                ]
            )
            info["endpoint"] = [
                l.split()[-1]
                for l in call(BASE / "awg", "show", "velink0", "endpoints").stdout.splitlines()
            ]
        return info
    raise ValueError("Unknown entry operation")


if __name__ == "__main__":
    try:
        with open("/run/lock/vpn-entry-install", "a") as fp:
            fcntl.flock(fp, fcntl.LOCK_EX)
            print(json.dumps(main()))
    except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))
