"""Write private profiles on the controller and check them with the original clients."""

import base64
import configparser
import http.client
import ipaddress
import json
import os
import platform
import re
import socket
import ssl
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.parse import parse_qs, urlencode, urlsplit

from assets import local_binary
from configs import AWG, kv
from controller import make_private_subdir
from issues import CheckIssue


def has_address(body, expected):
    address = ipaddress.ip_address(expected)
    for candidate in re.findall(rb"[0-9A-Fa-f:.]{3,}", body):
        try:
            seen = ipaddress.ip_address(candidate.strip(b".").decode("ascii"))
        except ValueError:
            continue
        if seen == address:
            return True
    return False


def private(path, value):
    out = tempfile.NamedTemporaryFile(
        dir=path.parent, mode="w", encoding="utf-8", newline="\n", delete=False
    )
    temp = Path(out.name)
    try:
        # mkstemp uses 0600 on POSIX. On Windows files inherit the private directory ACL.
        with out:
            out.write(value)
            out.flush()
            os.fsync(out.fileno())
        os.replace(temp, path)
    finally:
        temp.unlink(missing_ok=True)


def export(folder, p, client, server):
    make_private_subdir(folder)
    if os.name != "nt":
        folder.chmod(0o700)
    for role in ("A", "B"):
        key = role.lower()
        iface = {
            "PrivateKey": client["private"],
            "DNS": "1.1.1.1, 9.9.9.9",
            "MTU": 1280,
            **AWG,
            "HeaderProtectionKey": server["header"],
        }
        peer = {
            "PublicKey": server["public"],
            "PresharedKey": server["psk"],
            "Endpoint": f"{p[key + '4']}:{p[key + 'udp']}",
            "AllowedIPs": "0.0.0.0/0, ::/0",
            "PersistentKeepalive": "25",
        }
        for suffix, address in (
            ("AmneziaVPN", "10.91.73.2/32"),
            ("AWG31", "10.91.73.2/32, fd6c:9a87:735e::2/128"),
        ):
            private(
                folder / (role + "-" + suffix + ".conf"),
                "[Interface]\n" + kv({"Address": address, **iface}) + "\n[Peer]\n" + kv(peer),
            )
        query = urlencode(
            dict(
                encryption="none",
                security="reality",
                type="xhttp",
                sni=p["sni"],
                fp="chrome",
                pbk=server["reality_public"],
                sid=server["sid"],
                path=server["path"],
                mode="auto",
            )
        )
        private(
            folder / (role + "-Xray.txt"),
            f"vless://{server['uuid']}@{p[key + '4']}:{p[key + 'tcp']}?{query}#{role}-Xray\n",
        )


def mac_uplink():
    if platform.system() != "Darwin":
        return None
    result = subprocess.run(["/usr/sbin/scutil", "--nwi"], capture_output=True, text=True)
    for line in result.stdout.splitlines():
        if line.startswith("Network interfaces:"):
            for name in line.split(":", 1)[1].split():
                if not name.startswith(("utun", "tun", "ppp", "lo")):
                    return name
    return None


def active_amnezia():
    if platform.system() != "Darwin":
        return None
    listing = subprocess.run(["/sbin/ifconfig", "-a"], capture_output=True, text=True)
    current = None
    for line in listing.stdout.splitlines():
        if line and not line[0].isspace():
            current = line.split(":", 1)[0]
        elif current and current.startswith("utun") and line.strip().startswith("inet 10.91.73.2 "):
            return current
    return None


def xray(folder, role, bins, targets, uplink=None):
    link = urlsplit((folder / (role + "-Xray.txt")).read_text().strip())
    q = {k: v[0] for k, v in parse_qs(link.query).items()}
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    stream = {
        "network": q["type"],
        "security": q["security"],
        "realitySettings": {
            "serverName": q["sni"],
            "fingerprint": q["fp"],
            "password": q["pbk"],
            "shortId": q["sid"],
        },
        "xhttpSettings": {"path": q["path"], "mode": q["mode"]},
    }
    if uplink:
        stream["sockopt"] = {"interface": uplink}
    config = {
        "log": {"loglevel": "none"},
        "inbounds": [{"listen": "127.0.0.1", "port": port, "protocol": "socks"}],
        "outbounds": [
            {
                "protocol": "vless",
                "settings": {
                    "vnext": [
                        {
                            "address": link.hostname,
                            "port": link.port,
                            "users": [{"id": link.username, "encryption": q["encryption"]}],
                        }
                    ]
                },
                "streamSettings": stream,
            }
        ],
    }
    with tempfile.TemporaryDirectory(dir=folder) as temp:
        cfg_path = Path(temp) / "client.json"
        private(cfg_path, json.dumps(config))
        proc = subprocess.Popen(
            [str(local_binary(bins, "xray-local")), "run", "-config", str(cfg_path)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            for _ in range(50):
                if proc.poll() is not None:
                    raise RuntimeError("Xray stopped during startup on this computer.")
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                        break
                except OSError:
                    time.sleep(0.1)
            for target in targets:
                addr = target["IP"]
                literal = f"[{addr}]" if ":" in addr else addr
                result = subprocess.run(
                    [
                        "curl",
                        "--disable",
                        "--silent",
                        "--show-error",
                        "--fail",
                        "--retry",
                        "1",
                        "--retry-max-time",
                        "55",
                        "--max-time",
                        "25",
                        "--proto",
                        "=https",
                        "--noproxy",
                        "",
                        "--socks5",
                        f"127.0.0.1:{port}",
                        "--resolve",
                        f"{target['Host']}:443:{literal}",
                        "--max-filesize",
                        "2097152",
                        "--write-out",
                        "\n%{http_code}",
                        f"https://{target['Host']}{target['Path']}",
                    ],
                    stdout=subprocess.PIPE,
                )
                if result.returncode:
                    failure = {
                        6: "dns",
                        22: "http",
                        28: "timeout",
                        51: "certificate",
                        60: "certificate",
                        77: "certificate",
                    }
                    raise CheckIssue(failure.get(result.returncode, "client"))
                body, code = result.stdout.rsplit(b"\n", 1)
                if code != b"200":
                    raise CheckIssue("http")
                if not has_address(body, target["Expect"]):
                    raise CheckIssue("exit")
                print(target["Host"], "→", target["Expect"], "(HTTPS 200)", flush=True)
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=4)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def amnezia(folder, role, bins, targets, dual, uplink=None):
    name = role + ("-AWG31.conf" if dual else "-AmneziaVPN.conf")
    cfg = configparser.ConfigParser(interpolation=None)
    with (folder / name).open() as file:
        cfg.read_file(file)
    iface = cfg["Interface"]
    lines = []
    mapping = {
        "privatekey": "private_key",
        "publickey": "public_key",
        "presharedkey": "preshared_key",
        "headerprotectionkey": "header_protection_key",
        "contentpaddingaddition": "content_padding_addition",
        "rekeyaftertime": "rekey_after_time",
        "rekeytimeout": "rekey_timeout",
        "rejectaftertime": "reject_after_time",
        "keepalivetimeout": "keepalive_timeout",
        "maxhandshakeattempts": "max_handshake_attempts",
        "randomtrailers": "random_trailers",
        "disablecookies": "disable_cookies",
        "persistentkeepalive": "persistent_keepalive_interval",
        "allowedips": "allowed_ip",
    }
    for sec in (iface, cfg["Peer"]):
        for key, value in sec.items():
            if key in ("address", "dns", "mtu"):
                continue
            if key.endswith("key"):
                value = base64.b64decode(value, validate=True).hex()
            if key in ("randomtrailers", "disablecookies"):
                value = {"on": "true", "off": "false"}[value]
            lines.extend(mapping.get(key, key) + "=" + s.strip() for s in value.split(","))
    job = {
        "Addresses": [
            str(ipaddress.ip_interface(s.strip()).ip) for s in iface["Address"].split(",")
        ],
        "DNS": [s.strip() for s in iface["DNS"].split(",")],
        "MTU": int(iface["MTU"]),
        "UAPI": "\n".join(lines) + "\n",
        "Interface": uplink or "",
        "Targets": targets,
    }
    proc = subprocess.run(
        [str(local_binary(bins, "probe"))], input=json.dumps(job).encode(), stderr=subprocess.PIPE
    )
    if proc.returncode:
        raise CheckIssue(
            {20: "certificate", 21: "timeout", 22: "http", 23: "exit", 24: "dns"}.get(
                proc.returncode, "client"
            )
        )


def client_tls_context():
    context = ssl.create_default_context()
    if platform.system() == "Darwin" and not any(
        os.environ.get(k) for k in ("SSL_CERT_FILE", "SSL_CERT_DIR")
    ):
        # A frozen interpreter can have OpenSSL defaults pointing at the build runner.
        # Add the roots maintained by macOS, preserving normal hostname verification.
        system_roots = Path("/etc/ssl/cert.pem")
        if system_roots.is_file():
            context.load_verify_locations(cafile=str(system_roots))
    return context


def active_mac(interface, targets):
    # Darwin IP_BOUND_IF pins even when another VPN also owns a default route.
    index = socket.if_nametoindex(interface)
    result = subprocess.check_output(["/sbin/ifconfig", interface], text=True)
    if not any(row.strip().startswith("inet 10.91.73.2 ") for row in result.splitlines()):
        raise ValueError("This interface does not have the profile's IPv4 address.")
    context = client_tls_context()
    for target in targets:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            s.setsockopt(socket.IPPROTO_IP, 25, index)
            s.settimeout(15)
            s.bind(("10.91.73.2", 0))
            s.connect((target["IP"], 443))
            with context.wrap_socket(s, server_hostname=target["Host"]) as tls:
                msg = "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n".format(
                    target["Path"], target["Host"]
                )
                tls.sendall(msg.encode())
                resp = http.client.HTTPResponse(tls)
                resp.begin()
                if resp.status != 200:
                    raise CheckIssue("http")
                if not has_address(resp.read(2 << 20), target["Expect"]):
                    raise CheckIssue("exit")
                print(target["Host"], "→", target["Expect"], "(HTTPS 200)", flush=True)
