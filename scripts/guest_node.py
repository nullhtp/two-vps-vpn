"""Manage individual AmneziaWG peers on B. Also importable for offline tests."""

import base64
import configparser
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unicodedata


BEGIN = "# BEGIN two-vps-vpn guests\n"
END = "# END two-vps-vpn guests\n"
ENTRY = "# guest "
POOL_TAG = "# two-vps-vpn guest subnet "
CHAINS = ("tv_guest_input", "tv_guest_forward", "tv_guest_nat")
OPTIONS = {
    "Jc",
    "Jmin",
    "Jmax",
    *(f"S{i}" for i in range(1, 5)),
    *(f"H{i}" for i in range(1, 5)),
    *(f"I{i}" for i in range(1, 6)),
    "HeaderProtectionKey",
    "ContentPaddingAddition",
    "RekeyAfterTime",
    "RekeyTimeout",
    "RejectAfterTime",
    "KeepaliveTimeout",
    "MaxHandshakeAttempts",
    "RandomTrailers",
    "DisableCookies",
}


def label(value):
    name = " ".join(unicodedata.normalize("NFKC", value).split())
    if not 1 <= len(name) <= 48 or not name[0].isalnum() or not name[-1].isalnum():
        raise ValueError(
            "Use 1 to 48 characters and start and end with a letter or digit, e.g. Alex Phone."
        )
    if not all(c.isalnum() or c in " -_" for c in name):
        raise ValueError("Use letters, digits, spaces, hyphens or underscores in device names.")
    return name


def key(value):
    if len(base64.b64decode(value, validate=True)) != 32:
        raise ValueError("Invalid AmneziaWG key")
    return value


def capture(*args, data=None):
    result = subprocess.run([str(x) for x in args], input=data, capture_output=True, text=True)
    if result.returncode:
        # Errors from crypto tools may contain configuration values.
        raise RuntimeError(f"{Path(args[0]).name} {args[1]} exited with code {result.returncode}.")
    return result.stdout.strip()


def config(text):
    parsed = configparser.ConfigParser(interpolation=None)
    parsed.optionxform = str
    parsed.read_string(text)
    return parsed


def split_config(text):
    if BEGIN not in text and END not in text:
        return text, {}, ""
    if text.count(BEGIN) != 1 or text.count(END) != 1:
        raise ValueError("The guest section markers in the AmneziaWG configuration are damaged.")
    before, middle = text.split(BEGIN)
    body, after = middle.split(END)
    records = {}
    public_keys = set()
    addresses = set()
    for chunk in body.split(ENTRY)[1:]:
        metadata, lines = chunk.split("\n", 1)
        name, public = json.loads(metadata)
        record = {"name": label(name), "public": key(public)}
        if lines.strip():
            peer = config(lines)["Peer"]
            if peer["PublicKey"] != public:
                raise ValueError("The device record and the peer have different keys.")
            record.update(
                ip=str(ipaddress.IPv4Interface(peer["AllowedIPs"])), psk=key(peer["PresharedKey"])
            )
            if not record["ip"].endswith("/32"):
                raise ValueError("Each guest needs one internal IPv4 address.")
        if name.casefold() in records or public in public_keys or record.get("ip") in addresses:
            raise ValueError("Duplicate guest name, key or address.")
        public_keys.add(public)
        if "ip" in record:
            addresses.add(record["ip"])
        records[name.casefold()] = record
    if render_records(records) != body:
        raise ValueError("The guest section was edited manually. Check its entries on B.")
    return before, records, after


def render_records(records):
    lines = []
    for name in sorted(records):
        item = records[name]
        lines.append(ENTRY + json.dumps([item["name"], item["public"]], ensure_ascii=False) + "\n")
        if "ip" in item:
            lines.extend(
                (
                    "[Peer]\n",
                    "PublicKey = " + item["public"] + "\n",
                    "PresharedKey = " + item["psk"] + "\n",
                    "AllowedIPs = " + item["ip"] + "\n",
                )
            )
        lines.append("\n")
    return "".join(lines)


def render_config(before, records, after):
    newline = "" if before.endswith("\n") else "\n"
    return before + newline + BEGIN + render_records(records) + END + after


def peer_networks(text):
    result = {}
    for peer in re.split(r"(?mi)^\s*\[Peer\]\s*$", text)[1:]:
        fields = config("[Peer]\n" + peer)["Peer"]
        public = key(fields["PublicKey"])
        result[public] = [
            ipaddress.ip_network(x.strip(), strict=False)
            for x in fields.get("AllowedIPs", "").split(",")
            if x.strip()
        ]
    return result


def select_pool(existing, occupied):
    available = [ipaddress.ip_network(f"10.91.73.{1 << (32 - n)}/{n}") for n in range(25, 31)]
    if existing:
        if existing not in available:
            raise ValueError("Unrecognized guest subnet.")
        available = [existing]
    for pool in available:
        if not any(net.version == 4 and net.overlaps(pool) for net in occupied):
            return pool
    raise ValueError("The guest subnet overlaps another peer's addresses.")


def firewall_rules(table, iface, wan, exit_ip, pool):
    prefix = f"inet {table} "
    source = f'iifname "{iface}" ip saddr {pool} '
    marker = ' comment "two-vps-vpn guests"'
    input_chain, forward, nat = (prefix + name for name in CHAINS)
    private_ranges = "{ 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16, 198.18.0.0/15, 224.0.0.0/4, 240.0.0.0/4 }"
    return "\n".join(
        (
            POOL_TAG + str(pool),
            f"add chain {input_chain} {{ type filter hook input priority -20; policy accept; }}",
            f"add rule {input_chain} {source}drop{marker}",
            f"add chain {forward} {{ type filter hook forward priority -20; policy accept; }}",
            f'add rule {forward} {source}oifname "{iface}" drop{marker}',
            f"add rule {forward} {source}ip daddr {private_ranges} drop{marker}",
            f"add chain {nat} {{ type nat hook postrouting priority 95; policy accept; }}",
            f'add rule {nat} {source}oifname "{wan}" snat ip to {exit_ip}{marker}',
            "# END two-vps-vpn guest firewall\n",
        )
    )


def replace(path, old, new, backups):
    if old == new:
        return
    if path.is_symlink() or path.read_bytes() != old.encode():
        raise RuntimeError(f"{path.name} changed during the operation. Try again.")
    backups.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=backups, prefix=path.name + ".", delete=False) as backup:
        backup.write(old.encode())
        backup.flush()
        os.fsync(backup.fileno())
    st = path.stat()
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        temp = Path(out.name)
        try:
            os.fchown(out.fileno(), st.st_uid, st.st_gid)
            os.fchmod(out.fileno(), st.st_mode & 0o777)
            out.write(new.encode())
            out.flush()
            os.fsync(out.fileno())
            os.replace(temp, path)
            fd = os.open(path.parent, os.O_DIRECTORY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
        finally:
            temp.unlink(missing_ok=True)


class Guests:
    def __init__(self, request):
        if os.geteuid() != 0 or Path("/etc/machine-id").read_text().strip() != request["machine"]:
            raise RuntimeError("Server B's identity changed or root privileges are unavailable.")
        legacy = request["layout"] == "legacy"
        if legacy:
            self.base = Path("/opt/personal-vpn")
            self.iface, self.table = "pvawg0", "personal_vpn_egress"
            self.path, self.firewall = self.base / "etc/awg.conf", self.base / "egress.nft"
        else:
            self.base = Path("/opt/two-vps-vpn")
            if json.loads((self.base / "deployment.json").read_text())["role"] != "B":
                raise ValueError("Issue profiles on server B.")
            self.iface, self.table = "tvclient0", "two_vps_vpn"
            self.path, self.firewall = self.base / "etc/client.conf", self.base / "etc/firewall.nft"
        self.awg = self.base / "bin/awg"
        self.backups = self.base / "before/guest-access"
        self.original = self.path.read_bytes().decode()
        self.before, self.records, self.after = split_config(self.original)
        self.unmanaged = peer_networks(self.before + self.after)

    def live(self):
        if self.iface not in capture(self.awg, "show", "interfaces").split():
            return None
        return peer_networks(capture(self.awg, "showconf", self.iface))

    def firewall_pool(self, live, exit_ip):
        exit_ip = str(ipaddress.IPv4Address(exit_ip))
        links = json.loads(capture("ip", "-j", "-4", "addr", "show"))
        matches = [
            link["ifname"]
            for link in links
            if any(a["local"] == exit_ip for a in link["addr_info"])
        ]
        if len(matches) != 1 or not re.fullmatch(r"[a-zA-Z0-9_.-]{1,15}", matches[0]):
            raise ValueError("Could not find B's external network interface.")
        text = self.firewall.read_bytes().decode()
        pools = re.findall(r"^" + re.escape(POOL_TAG) + r"(\S+)$", text, re.M)
        if len(pools) > 1:
            raise ValueError("The firewall contains multiple guest subnets.")
        owned = {r["public"]: r.get("ip") for r in self.records.values()}
        occupied = [net for nets in self.unmanaged.values() for net in nets]
        occupied += [
            net for pub, nets in live.items() for net in nets if str(net) != owned.get(pub)
        ]
        pool = select_pool(ipaddress.ip_network(pools[0]) if pools else None, occupied)
        block = firewall_rules(self.table, self.iface, matches[0], exit_ip, pool)
        if pools and text.count(block) != 1:
            raise ValueError("The guest firewall rules were edited manually.")
        found = []
        for chain, count in zip(CHAINS, (1, 2, 1)):
            result = subprocess.run(
                ["nft", "-j", "list", "chain", "inet", self.table, chain],
                capture_output=True,
                text=True,
            )
            if result.returncode == 0:
                rules = [v["rule"] for v in json.loads(result.stdout)["nftables"] if "rule" in v]
                if (
                    not pools
                    or len(rules) != count
                    or any(r.get("comment") != "two-vps-vpn guests" for r in rules)
                ):
                    raise ValueError("Firewall chain name already in use: " + chain)
                found.append(chain)
        if found and len(found) != len(CHAINS):
            raise ValueError("Some guest firewall rules are missing on B.")
        if not found:
            capture("nft", "-c", "-f", "-", data=block)
            if not pools:
                separator = "\n" if text.endswith("\n") else "\n\n"
                replace(self.firewall, text, text + separator + block, self.backups)
            capture("nft", "-f", "-", data=block)
        return pool

    def persist(self):
        replace(
            self.path,
            self.original,
            render_config(self.before, self.records, self.after),
            self.backups,
        )

    def remove_live(self, item, live):
        public = item["public"]
        if public in self.unmanaged:
            raise ValueError("This guest key also belongs to a separately configured peer.")
        if live is not None and public in live:
            capture(self.awg, "set", self.iface, "peer", public, "remove")

    def process(self, req):
        action = req["action"]
        if action == "inventory":
            try:
                stamps = dict(
                    line.split()
                    for line in capture(
                        self.awg, "show", self.iface, "latest-handshakes"
                    ).splitlines()
                )
            except RuntimeError:
                stamps = None
            return {
                "devices": [
                    {
                        "name": row["name"],
                        "public": row["public"],
                        "seen": int(stamps.get(row["public"], 0)) if stamps is not None else None,
                    }
                    for row in sorted(self.records.values(), key=lambda r: r["name"].casefold())
                    if "ip" in row
                ]
            }
        if action == "list":
            return {
                "names": sorted(
                    (r["name"] for r in self.records.values() if "ip" in r), key=str.casefold
                )
            }
        name = label(req["name"])
        item = self.records.get(name.casefold())
        active = item is not None and "ip" in item
        if action == "get":
            return {"public": item["public"] if active else None}
        if action == "handshake":
            if not active or item["public"] != req["public"]:
                raise ValueError("This profile was revoked or replaced.")
            peers = dict(
                line.split()
                for line in capture(self.awg, "show", self.iface, "latest-handshakes").splitlines()
            )
            return {"timestamp": int(peers.get(item["public"], 0))}
        if action == "keygen":
            private = key(capture(self.awg, "genkey"))
            return {
                "private": private,
                "public": key(capture(self.awg, "pubkey", data=private + "\n")),
            }
        if req.get("must_exist") and (not active or item["public"] != req.get("public")):
            raise ValueError("This profile changed or was revoked. Refresh Devices.")
        live = self.live()
        if action == "revoke":
            if item:
                if active and item["public"] != req["public"]:
                    raise ValueError(
                        "This device was reissued. Review it before revoking its new key."
                    )
                if item["public"] in self.unmanaged:
                    raise ValueError("This key also belongs to a separately configured peer.")
                if active:
                    self.records[name.casefold()] = {"name": item["name"], "public": item["public"]}
                    self.persist()
                self.remove_live(item, live)
            return {"revoked": active}
        if action != "share" or live is None:
            raise ValueError("AmneziaWG must be running on B before a profile can be issued.")
        public = key(req["public"])
        if public in self.unmanaged or (active and item["public"] != public):
            raise ValueError("This name or key is already in use. Choose another device name.")
        if not active and (
            public in live or any(r["public"] == public for r in self.records.values())
        ):
            raise ValueError("A newly issued profile needs a fresh key.")
        fields = config(re.split(r"(?mi)^\s*\[Peer\]\s*$", self.original, maxsplit=1)[0])[
            "Interface"
        ]
        options = {k: v for k, v in fields.items() if k in OPTIONS}
        server_public = key(capture(self.awg, "show", self.iface, "public-key"))
        if server_public != capture(self.awg, "pubkey", data=fields["PrivateKey"] + "\n"):
            raise ValueError("B's running interface key differs from the saved configuration.")
        if capture(self.awg, "show", self.iface, "listen-port") != str(req["port"]):
            raise ValueError("The relay and AmneziaWG specify different UDP ports on B.")
        if item and not active:
            self.remove_live(item, live)
            live.pop(item["public"], None)
        pool = self.firewall_pool(live, req["exit"])
        if not active:
            used = {r.get("ip") for r in self.records.values()}
            address = next(
                (str(ip) + "/32" for ip in pool.hosts() if str(ip) + "/32" not in used), None
            )
            if not address:
                raise ValueError(
                    "The guest subnet is full. Revoke an unused device to free an address."
                )
            item = {
                "name": name,
                "public": public,
                "psk": key(capture(self.awg, "genpsk")),
                "ip": address,
            }
            self.records[name.casefold()] = item
            self.persist()
        if ipaddress.ip_interface(item["ip"]).ip not in pool:
            raise ValueError("The device address is outside the managed guest subnet.")
        if public not in live:
            capture(
                self.awg,
                "set",
                self.iface,
                "peer",
                public,
                "preshared-key",
                "/dev/stdin",
                "allowed-ips",
                item["ip"],
                data=item["psk"] + "\n",
            )
        elif live[public] != [ipaddress.ip_network(item["ip"])]:
            raise ValueError("The active peer differs from its saved configuration. Check B.")
        return {
            "name": item["name"],
            "ip": item["ip"],
            "psk": item["psk"],
            "options": options,
            "server_public": server_public,
        }


if __name__ == "__main__":
    import fcntl

    os.umask(0o077)
    try:
        request = json.loads(sys.argv[1])
        with open("/run/lock/two-vps-vpn-deploy.lock", "a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            print(json.dumps(Guests(request).process(request)))
    except (ValueError, OSError, RuntimeError, KeyError, configparser.Error) as exc:
        # ConfigParser messages occasionally quote the offending config line.
        reason = (
            "Invalid AmneziaWG configuration." if isinstance(exc, configparser.Error) else str(exc)
        )
        print(json.dumps({"error": "Server B: " + reason}))
