"""Generate only this installation's files. Secret values are never logged."""

import json
from pathlib import Path
import re

BASE = Path("/opt/two-vps-vpn")
ETC = BASE / "etc"
AWG = {
    "Jc": "5",
    "Jmin": "10",
    "Jmax": "50",
    "S1": "12",
    "S2": "12",
    "S3": "12",
    "S4": "12",
    "H1": "1",
    "H2": "2",
    "H3": "3",
    "H4": "4",
    "ContentPaddingAddition": "16-64",
    "RekeyAfterTime": "105-125",
    "RekeyTimeout": "4-6",
    "RejectAfterTime": "170-190",
    "KeepaliveTimeout": "9-12",
    "MaxHandshakeAttempts": "16-20",
    "RandomTrailers": "on",
    "DisableCookies": "off",
}


def awg_conf(private, port, header, public, psk, allowed, endpoint=None):
    interface = dict(PrivateKey=private, ListenPort=str(port), HeaderProtectionKey=header, **AWG)
    peer = dict(PublicKey=public, PresharedKey=psk, AllowedIPs=allowed)
    if endpoint:
        peer.update(Endpoint=endpoint, PersistentKeepalive="20")
    return "[Interface]\n" + kv(interface) + "\n[Peer]\n" + kv(peer)


def kv(items):
    return "".join(f"{key} = {value}\n" for key, value in items.items())


def render(text, tokens):
    return re.sub(r"@([A-Z0-9_]+)@", lambda match: str(tokens[match[1]]), text)


def xray_config(p, cred):
    settings = {
        "network": "xhttp",
        "security": "reality",
        "realitySettings": {
            "target": p["sni"] + ":443",
            "serverNames": [p["sni"]],
            "privateKey": cred["reality_private"],
            "shortIds": [cred["sid"]],
        },
        "xhttpSettings": {"path": cred["path"], "mode": "auto"},
    }
    return (
        json.dumps(
            {
                "log": {"loglevel": "warning"},
                "inbounds": [
                    {
                        "listen": "::",
                        "port": p["btcp"],
                        "protocol": "vless",
                        "settings": {"clients": [{"id": cred["uuid"]}], "decryption": "none"},
                        "streamSettings": settings,
                    }
                ],
                "outbounds": [{"protocol": "freedom"}],
            },
            indent=2,
        )
        + "\n"
    )


def units(role):
    root = str(BASE)
    hook = "/usr/bin/python3 " + root + "/network.py "
    common = "Wants=network-online.target\nAfter=network-online.target\n"
    needs = "Requires=two-vps-net.service\nAfter=two-vps-net.service\n"

    def service(description, ordering, body):
        return (
            "[Unit]\nDescription="
            + description
            + "\n"
            + ordering
            + "\n[Service]\n"
            + body
            + "\n[Install]\nWantedBy=multi-user.target\n"
        )

    out = {
        "two-vps-net.service": service(
            "Two VPS network rules",
            common + "After=docker.service\n",
            "Type=oneshot\nRemainAfterExit=yes\nUMask=0077\nExecStart="
            + hook
            + "net up\nExecStop="
            + hook
            + "net down\n",
        )
    }
    for suffix, dev, kind in (
        [("site", "tvsite0", "site"), ("awg", "tvclient0", "client")]
        if role == "B"
        else [("site", "tvsite0", "site")]
    ):
        out["two-vps-" + suffix + ".service"] = service(
            "Two VPS AmneziaWG " + kind,
            needs,
            "Type=simple\nEnvironment=WG_PROCESS_FOREGROUND=1\nUMask=0077\n"
            + "ExecStart="
            + root
            + "/bin/amneziawg-go -f "
            + dev
            + "\nExecStartPost="
            + hook
            + kind
            + " up\nExecStopPost="
            + hook
            + kind
            + " down\nRestart=on-failure\nRestartSec=4\n",
        )
    sandbox = "NoNewPrivileges=yes\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\nAmbientCapabilities=CAP_NET_BIND_SERVICE\nCapabilityBoundingSet=CAP_NET_BIND_SERVICE\n"
    if role == "B":
        xray = root + "/bin/xray run "
        out["two-vps-xray.service"] = service(
            "Two VPS Xray VLESS REALITY XHTTP",
            needs,
            "User=tvpn-xray\nGroup=tvpn-xray\nExecStartPre="
            + xray
            + "-test -config "
            + root
            + "/xray/config.json\nExecStart="
            + xray
            + "-config "
            + root
            + "/xray/config.json\nRestart=on-failure\nRestartSec=4\n"
            + sandbox,
        )
        out["two-vps-country.service"] = (
            "[Unit]\nDescription=Update Russian destination addresses (DB-IP)\nAfter=network-online.target two-vps-net.service\nWants=network-online.target\n[Service]\nType=oneshot\nUMask=0077\nExecStart=/usr/bin/python3 "
            + root
            + "/country.py\n"
        )
        out["two-vps-country.timer"] = (
            "[Unit]\nDescription=Check for the monthly DB-IP release\n[Timer]\nOnCalendar=*-*-* 04:20:00 UTC\nRandomizedDelaySec=40m\nPersistent=true\n[Install]\nWantedBy=timers.target\n"
        )
    else:
        nginx = root + "/bin/nginx "
        args = "-p /run/two-vps-relay/ -c " + root + "/nginx.conf"
        out["two-vps-relay.service"] = service(
            "Two VPS encrypted TCP/UDP relay",
            needs,
            "DynamicUser=yes\nRuntimeDirectory=two-vps-relay\nExecStartPre="
            + nginx
            + "-t "
            + args
            + "\nExecStart="
            + nginx
            + args
            + "\nKillSignal=SIGQUIT\nRestart=on-failure\nRestartSec=4\n"
            + sandbox,
        )
    return out
