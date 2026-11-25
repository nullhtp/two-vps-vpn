#!/usr/bin/python3
"""Narrow remote entry points invoked by the controller over the user's SSH connection."""

import datetime
import fcntl
from functools import lru_cache
import hashlib
import json
import os
from pathlib import Path
import pwd
import re
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import uuid

from configs import BASE, ETC, awg_conf, render, units, xray_config

HERE = Path(__file__).resolve().parent
SYSTEM = Path("/etc/systemd/system")


def run(*args, **kw):
    subprocess.run([str(x) for x in args], check=True, stdout=sys.stderr, **kw)


def read(*args, data=None):
    return subprocess.check_output([str(x) for x in args], input=data, text=True).strip()


def atomic(path, content, mode=0o600, gid=-1):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        name = tmp.name
        try:
            tmp.write(content.encode() if isinstance(content, str) else content)
            tmp.flush()
            os.fchmod(tmp.fileno(), mode)
            if gid != -1:
                os.fchown(tmp.fileno(), 0, gid)
            os.fsync(tmp.fileno())
            os.replace(name, path)
        finally:
            if os.path.exists(name):
                os.unlink(name)


def record(path, obj):
    atomic(path, json.dumps(obj, indent=2) + "\n")


@lru_cache(maxsize=1)
def refresh_packages():
    run("apt-get", "-q", "-o", "Acquire::Languages=none", "-o", "Acquire::Retries=2", "update")


def packages(names):
    missing = [
        name
        for name in names
        if subprocess.run(
            ["dpkg-query", "-W", "-f=${db:Status-Abbrev}", name], capture_output=True, text=True
        ).stdout
        != "ii "
    ]
    if missing:
        env = dict(os.environ, DEBIAN_FRONTEND="noninteractive", NEEDRESTART_MODE="l")
        refresh_packages()
        run(
            "apt-get",
            "-y",
            "-o",
            "DPkg::Lock::Timeout=120",
            "--no-install-recommends",
            "--no-remove",
            "--no-upgrade",
            "install",
            *missing,
            env=env,
        )


def nginx():
    out = BASE / "bin/nginx"
    module = BASE / "bin/ngx_stream_module.so"
    if out.is_file():
        return
    system = shutil.which("nginx")
    stock = Path("/usr/lib/nginx/modules/ngx_stream_module.so")
    if system:
        flags = subprocess.run([system, "-V"], capture_output=True, text=True).stderr.split()
        if "--with-stream" in flags or ("--with-stream=dynamic" in flags and stock.is_file()):
            if "--with-stream=dynamic" in flags:
                shutil.copyfile(stock, module)
                module.chmod(0o644)
            atomic(out, Path(system).read_bytes(), 0o755)
            return
    # Extract the matched Ubuntu binary and module privately; the distribution's nginx.service never starts.
    refresh_packages()
    with tempfile.TemporaryDirectory() as scratch:
        temp = Path(scratch)
        unpacked = temp / "root"

        def extract(pkg):
            run("apt-get", "-qq", "download", pkg, cwd=temp)
            deb = next(temp.glob(pkg + "_*.deb"))
            run("dpkg-deb", "-x", deb, unpacked)
            return deb

        deb = extract("nginx")
        if not (unpacked / "usr/sbin/nginx").is_file():
            deb = extract("nginx-core")
        mod = extract("libnginx-mod-stream")
        deps = read("dpkg-deb", "-f", deb, "Depends") + "," + read("dpkg-deb", "-f", mod, "Depends")
        libs = set(re.findall(r"(?:^|[,|])\s*((?:lib(?!nginx)[a-z0-9.+-]+|zlib1g))", deps))
        packages(sorted(libs))
        atomic(
            module, (unpacked / "usr/lib/nginx/modules/ngx_stream_module.so").read_bytes(), 0o644
        )
        atomic(out, (unpacked / "usr/sbin/nginx").read_bytes(), 0o755)


def owner(d):
    path = BASE / "deployment.json"
    if not path.is_file() or json.loads(path.read_text()) != d:
        raise RuntimeError(
            "This installation belongs to another pair or has a different plan. Check its status."
        )


def prepare(d):
    if not BASE.exists():
        BASE.mkdir(mode=0o755)
        BASE.chmod(0o755)
        record(BASE / "deployment.json", d)
    owner(d)
    for path, mode in (
        (ETC, 0o700),
        (BASE / "bin", 0o755),
        (BASE / "before", 0o700),
        (BASE / "units", 0o700),
    ):
        path.mkdir(exist_ok=True)
        path.chmod(mode)
    packages(["iproute2", "iptables", "nftables", "curl", "ca-certificates"])
    before = BASE / "before"
    if not (before / "firewall").exists():
        for name, args in (
            ("routes4", ["ip", "-4", "route", "show", "table", "all"]),
            ("routes6", ["ip", "-6", "route", "show", "table", "all"]),
            ("forwarding", ["sysctl", "net.ipv4.ip_forward", "net.ipv6.conf.all.forwarding"]),
            ("firewall", ["nft", "list", "ruleset"]),
        ):
            atomic(before / name, read(*args) + "\n")
    # Replays reuse generated identities. Never copy local keys from this bundle.
    for name in ["awg", "amneziawg-go", "xray"] if d["role"] == "B" else ["awg", "amneziawg-go"]:
        path = BASE / "bin" / name
        source = HERE / name
        if not path.is_file():
            atomic(path, source.read_bytes(), 0o755)
        elif (
            hashlib.sha256(source.read_bytes()).digest()
            != hashlib.sha256(path.read_bytes()).digest()
        ):
            raise RuntimeError("A different version is already installed: " + name)
    for name in ("network.py", "country.py"):
        atomic(BASE / name, (HERE / name).read_bytes(), 0o700)
    if d["role"] == "A":
        nginx()
    else:
        uid = ETC / "created-user"
        try:
            account = pwd.getpwnam("tvpn-xray")
        except KeyError:
            run(
                "useradd",
                "--system",
                "--user-group",
                "--no-create-home",
                "--shell",
                "/usr/sbin/nologin",
                "tvpn-xray",
            )
            account = pwd.getpwnam("tvpn-xray")
            atomic(uid, str(account.pw_uid))
        if not uid.is_file() or uid.read_text() != str(account.pw_uid):
            raise RuntimeError("The tvpn-xray account belongs to another installation.")
    identity = ETC / "identity.json"
    awg = BASE / "bin/awg"
    if not identity.is_file():
        s = {"site_private": read(awg, "genkey")}
        s["site_public"] = read(awg, "pubkey", data=s["site_private"] + "\n")
        if d["role"] == "B":
            s.update(
                site_psk=read(awg, "genpsk"),
                site_header=read(awg, "genkey"),
                private=read(awg, "genkey"),
                psk=read(awg, "genpsk"),
                header=read(awg, "genkey"),
                uuid=str(uuid.uuid4()),
                sid=secrets.token_hex(8),
                path="/" + secrets.token_urlsafe(14),
            )
            s["public"] = read(awg, "pubkey", data=s["private"] + "\n")
            pairs = dict(
                line.split(":", 1)
                for line in read(BASE / "bin/xray", "x25519").splitlines()
                if ":" in line
            )
            s["reality_private"] = next(
                v.strip() for k, v in pairs.items() if k.lower().startswith("private")
            )
            s["reality_public"] = next(
                v.strip() for k, v in pairs.items() if k.lower().startswith(("password", "public"))
            )
        record(identity, s)
    return public_identity()


def public_identity():
    s = json.loads((ETC / "identity.json").read_text())
    return {k: v for k, v in s.items() if k not in ("site_private", "private", "reality_private")}


def setup(d, peer):
    role, p = d["role"], d["plan"]
    s = json.loads((ETC / "identity.json").read_text())
    link = s if role == "B" else peer
    allowed = "0.0.0.0/0, ::/0" if role == "B" else "10.237.91.2/32, fd74:88ba:95a0:1::2/128"
    endpoint = "[{}]:{}".format(p["b6"], p["site"]) if role == "A" else None
    atomic(
        ETC / "site.conf",
        awg_conf(
            s["site_private"],
            p["site"],
            link["site_header"],
            peer["site_public"],
            link["site_psk"],
            allowed,
            endpoint,
        ),
    )
    tokens = {k.upper(): v for k, v in p.items()}
    v4, v6 = p[role.lower() + "if4"], p[role.lower() + "if6"]

    def names(*interfaces):
        return ", ".join('"' + x + '"' for x in sorted(set(interfaces)))

    tokens.update(IF4=v4, IF6=v6, WANS=names(v4, v6), CLIENT_EXITS=names(v4, v6, "tvsite0"))
    atomic(ETC / "firewall.nft", render((HERE / (role + ".nft")).read_text(), tokens))
    if role == "B":
        atomic(
            ETC / "client.conf",
            awg_conf(
                s["private"],
                p["budp"],
                s["header"],
                d["client_public"],
                s["psk"],
                "10.91.73.2/32, fd6c:9a87:735e::2/128",
            ),
        )
        acct = pwd.getpwnam("tvpn-xray")
        path = BASE / "xray"
        path.mkdir(exist_ok=True)
        os.chown(path, 0, acct.pw_gid)
        path.chmod(0o750)
        atomic(path / "config.json", xray_config(p, s), 0o640, acct.pw_gid)
        run(BASE / "bin/xray", "run", "-test", "-config", path / "config.json")
        with socket.create_connection((p["sni"], 443), timeout=10) as tcp:
            tls = ssl.create_default_context()
            tls.minimum_version = ssl.TLSVersion.TLSv1_3
            with tls.wrap_socket(tcp, server_hostname=p["sni"]):
                pass
        run("python3", BASE / "country.py")
    else:
        so = BASE / "bin/ngx_stream_module.so"
        tokens["LOAD_STREAM"] = "load_module " + str(so) + ";" if so.is_file() else ""
        atomic(BASE / "nginx.conf", render((HERE / "nginx.conf.in").read_text(), tokens), 0o644)
        with tempfile.TemporaryDirectory() as temp:
            run(BASE / "bin/nginx", "-t", "-p", temp + "/", "-c", BASE / "nginx.conf")
    run("nft", "-c", "-f", ETC / "firewall.nft")
    files = units(role)
    for name, content in files.items():
        old = BASE / "units" / name
        dest = SYSTEM / name
        if dest.exists() and (not old.is_file() or dest.read_bytes() != old.read_bytes()):
            raise RuntimeError(
                "This service belongs to another installation or was edited: " + name
            )
        atomic(old, content, 0o600)
    run("systemd-analyze", "verify", *[BASE / "units" / n for n in files])
    for name in files:
        atomic(SYSTEM / name, (BASE / "units" / name).read_bytes(), 0o644)
    run("systemctl", "daemon-reload")


def starters(role):
    tail = (
        ["two-vps-relay.service"]
        if role == "A"
        else ["two-vps-awg.service", "two-vps-xray.service", "two-vps-country.timer"]
    )
    return ["two-vps-net.service", "two-vps-site.service", *tail]


def stop(d, archive):
    names = units(d["role"])
    for name in names:
        dest = SYSTEM / name
        if dest.exists() and (
            not (BASE / "units" / name).is_file()
            or dest.read_bytes() != (BASE / "units" / name).read_bytes()
        ):
            raise RuntimeError("This service was edited manually: " + name)
    for name in reversed(starters(d["role"])):
        if (SYSTEM / name).is_file():
            run("systemctl", "disable", "--now", name)
    if not archive:
        return
    if d["role"] == "B" and (SYSTEM / "two-vps-country.service").exists():
        run("systemctl", "stop", "two-vps-country.service")
    for name in names:
        (SYSTEM / name).unlink(missing_ok=True)
    run("systemctl", "daemon-reload")
    uid = ETC / "created-user"
    if uid.is_file() and str(pwd.getpwnam("tvpn-xray").pw_uid) == uid.read_text():
        run("userdel", "tvpn-xray")
    dest = Path(
        tempfile.mkdtemp(
            prefix="two-vps-vpn-"
            + datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ-"),
            dir="/var/backups",
        )
    )
    shutil.move(str(BASE), str(dest / "installation"))
    return {"archive": str(dest)}


def main():
    os.umask(0o077)
    request = json.loads((HERE / "request.json").read_text())
    action, d = request["action"], request["deployment"]
    if (
        os.geteuid() != 0
        or d["plan"][d["role"].lower() + "_machine"] != Path("/etc/machine-id").read_text().strip()
    ):
        raise RuntimeError("The server identity changed or the login has no administrator rights.")
    if action.startswith(("alerts-", "update-")) or action == "ops-retire":
        if d["layout"] == "new":
            owned = (
                json.loads((BASE / "deployment.json").read_text())
                if (BASE / "deployment.json").is_file()
                else None
            )
            if not owned or owned["pair"] != d["pair"] or owned["role"] != d["role"]:
                raise ValueError("This installation belongs to another pair.")
        elif d["layout"] != "legacy" or not Path("/opt/personal-vpn-georoute/network.sh").is_file():
            raise ValueError("Original VPN installation not found.")
        if action == "ops-retire":
            ops = Path("/var/lib/two-vps-ops")
            if (ops / "upgrades/pending.json").is_file():
                raise ValueError("Restore the pending software update before removing the VPN.")
            for unit, marker in (
                ("two-vps-alerts", "# Managed by VPN Access alerts"),
                ("two-vps-update-guard", "# Managed by VPN Access upgrades"),
            ):
                timer = SYSTEM / (unit + ".timer")
                service = SYSTEM / (unit + ".service")
                if not timer.exists() and not service.exists():
                    continue
                if not all(
                    p.is_file() and p.read_text().startswith(marker + "\n")
                    for p in (timer, service)
                ):
                    raise ValueError("Maintenance unit changed outside VPN Access: " + unit)
                run("systemctl", "disable", "--now", timer.name)
                run("systemctl", "stop", service.name)
                timer.unlink()
                service.unlink()
                run("systemctl", "daemon-reload")
            return {}
        if action.startswith("alerts-"):
            from alerts_node import manage
        else:
            from update_node import manage
        return manage(action.split("-", 1)[1], d, request["peer"] or {})
    if action == "prepare":
        result = prepare(d)
        atomic(BASE / "prepared", "1\n")
        return result
    owner(d)
    if action == "identity":
        return public_identity()
    if action == "setup":
        setup(d, request["peer"])
        atomic(BASE / "configured", "1\n")
    elif action == "start":
        for name in starters(d["role"]):
            run("systemctl", "enable", "--now", name)
    elif action == "commit":
        atomic(BASE / "complete", "1\n")
    elif action == "pause":
        if not (BASE / "complete").exists():
            return stop(d, False)
        return {}
    elif action == "rollback":
        return stop(d, True)
    elif action == "export":
        s = json.loads((ETC / "identity.json").read_text())
        return {
            k: s[k] for k in ("public", "psk", "header", "uuid", "sid", "path", "reality_public")
        }
    else:
        raise ValueError("Unknown installer action.")


if __name__ == "__main__":
    with open("/run/lock/two-vps-vpn-deploy.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            print("TVPN " + json.dumps(main() or {}))
        except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
            print("Server error:", str(exc), file=sys.stderr)
            sys.exit(1)
