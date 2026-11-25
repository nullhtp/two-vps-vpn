"""Encode the guest format used by AmneziaVPN's native Qt exporter and QR scanner."""

import base64
import configparser
import html
import json
import struct
import zlib

from guest_node import OPTIONS
from i18n import current, tr
from profiles import private
from runtime_deps import library


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def native_payload(name, text):
    config = configparser.ConfigParser(interpolation=None)
    config.optionxform = str
    config.read_string(text)
    iface, peer = config["Interface"], config["Peer"]
    host, port = peer["Endpoint"].rsplit(":", 1)
    dns = [address.strip() for address in iface["DNS"].split(",")]
    client = {
        "config": text,
        "hostName": host,
        "port": int(port),
        "client_priv_key": iface["PrivateKey"],
        "client_ip": iface["Address"],
        "server_pub_key": peer["PublicKey"],
        "psk_key": peer["PresharedKey"],
        "allowed_ips": [net.strip() for net in peer["AllowedIPs"].split(",")],
        "mtu": iface["MTU"],
        "persistent_keep_alive": peer["PersistentKeepalive"],
        **{k: iface[k] for k in OPTIONS if k in iface},
    }
    protocol = {
        "last_config": compact(client),
        "isThirdPartyConfig": True,
        "port": port,
        "transport_proto": "udp",
    }
    guest = {
        "containers": [{"container": "amnezia-awg", "awg": protocol}],
        "defaultContainer": "amnezia-awg",
        "description": name,
        "hostName": host,
        "dns1": dns[0],
        "dns2": dns[-1],
    }
    raw = compact(guest).encode()
    return struct.pack(">I", len(raw)) + zlib.compress(raw, 8)


def url64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def chunks(data):
    parts = [data[n : n + 850] for n in range(0, len(data), 850)]
    return [
        url64(struct.pack(">hBBI", 1984, len(parts), i, len(part)) + part)
        for i, part in enumerate(parts)
    ]


def create(root, profile):
    segno = library("segno", root)
    folder = profile.path.parent
    data = native_payload(profile.name, profile.path.read_text(encoding="utf-8"))
    private(folder / "Access.vpn", "vpn://" + url64(data))
    codes = chunks(data)
    pages = []
    alt = html.escape(tr('AmneziaVPN access code'))
    for n, payload in enumerate(codes, 1):
        uri = segno.make(payload, error="L", micro=False, boost_error=False).png_data_uri(
            scale=7, border=4
        )
        pages.append(
            f'<figure><img src="{uri}" alt="{alt}"><figcaption>{n} / {len(codes)}</figcaption></figure>'
        )
    path = folder / "Scan.html"
    title = html.escape(profile.name)
    page_title = html.escape(tr("Connect {0}").format(profile.name))
    instruction = html.escape(tr('In AmneziaVPN, tap + and scan each code on this page.'))
    private(
        path,
        f'<!doctype html><html lang="{current()}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">'
        '<meta http-equiv="Content-Security-Policy" content="default-src &#39;none&#39;; img-src data:; style-src &#39;unsafe-inline&#39;">'
        f"<title>{page_title}</title><style>body{{font:18px system-ui;text-align:center;margin:2rem auto;max-width:44rem}}"
        "img{max-width:100%;height:auto;image-rendering:pixelated}figure{margin:1rem 0 2rem}</style>"
        f"<h1>{title}</h1><p>{instruction}</p>"
        + "".join(pages)
        + "</html>",
    )
    return path
