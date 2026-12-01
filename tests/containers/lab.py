"""Exercise the native installer over genuine SSH to two throwaway Docker daemons.

No host networking, host mounts, published ports, SSH agent or existing profiles are used.
The two privileged containers model VPS kernels on a disposable Linux test runner.
All production services deployed inside them use the generated, unmodified Compose files.
"""

import argparse
import configparser
import datetime
import errno
import hashlib
import ipaddress
import json
import os
import pty
import re
import select
import signal
import subprocess
import tempfile
import termios
import time
import tomllib
import uuid
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[2]
with (ROOT / "Cargo.toml").open("rb") as manifest:
    NODE = "vpn-access-node:" + tomllib.load(manifest)["workspace"]["package"]["version"]
HOST = "vpn-access-test-host:28.5.2"
ROOT = Path(__file__).resolve().parents[2]
# Xray rejects documentation and private destinations. Model globally reachable
# addresses (AS112 space) exclusively on a Docker --internal bridge; nothing is advertised.
V4 = "192.31.196."
V6 = "2620:4f:8000:a917::"
ENDPOINTS = {"ru": 31, "world": 32, "reality": 33}


def run(*parts, data=None, check=True, timeout=180, quiet=False):
    proc = subprocess.run(
        [str(x) for x in parts],
        input=b"" if data is None else data,
        capture_output=True,
        timeout=timeout,
        check=False,
    )
    if check and proc.returncode:
        # Never include stdin, configuration files, client links or Docker secrets in a failure.
        detail = "" if quiet else proc.stderr.decode(errors="replace")[-1400:]
        raise RuntimeError(
            f"{Path(str(parts[0])).name} returned {proc.returncode}. {detail}"
        )
    return proc


def wait_for(fn, label, seconds=40):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if fn():
            return
        time.sleep(0.5)
    raise RuntimeError("Timed out waiting for " + label)


class Lab:
    def __init__(self, tmp, desktop, archive):
        self.tmp, self.desktop, self.archive = tmp, desktop.resolve(), archive.resolve()
        self.prefix = "vpn-rs-" + uuid.uuid4().hex[:10]
        self.state = tmp / "state"
        self.ssh = tmp / "ssh.conf"
        self.network_created = False
        self.ca = tmp / "cert.pem"

    def box(self, name):
        return self.prefix + "-" + name

    def start(self, name, suffix, image, options, command):
        return run(
            "docker",
            "run",
            "--platform",
            "linux/amd64",
            "--detach",
            "--name",
            self.box(name),
            "--label",
            "vpn-access-lab=" + self.prefix,
            "--network",
            self.prefix,
            "--ip",
            V4 + str(suffix),
            "--ip6",
            V6 + str(suffix),
            *options,
            image,
            *command,
        ).stdout

    def ex(self, name, *cmd, **kw):
        return run("docker", "exec", "-i", self.box(name), *cmd, **kw)

    def put(self, name, source, target):
        run("docker", "cp", source, self.box(name) + ":" + target)

    def node(self, role, *args, **kw):
        return self.ex(
            role,
            "docker",
            "compose",
            "-p",
            "vpn-access-v2",
            "-f",
            "/opt/vpn-access-containers/compose.json",
            *args,
            **kw,
        )

    def command(self, *args):
        return [
            self.desktop,
            *args,
            "--a",
            "vpn-lab-a",
            "--b",
            "vpn-lab-b",
            "--ssh-config",
            self.ssh,
            "--batch",
            "--state-dir",
            self.state,
        ]

    def cli(self, *args, check=True, data=None):
        return run(*self.command(*args), check=check, data=data, timeout=600)

    def menu(self, *answers):
        return self.cli("access", data=("\n".join(map(str, answers)) + "\n").encode())

    def check_handoff(self):
        """Drive the real terminal and connect a fresh client while the controller waits."""
        # The lab has no graphical browser. The UI still generates its real QR page.
        launcher = self.tmp / "browser-bin"
        launcher.mkdir(exist_ok=True)
        opener = launcher / "xdg-open"
        opener.write_text('#!/bin/sh\ntest -f "$1"\n')
        opener.chmod(0o700)
        pid, terminal = pty.fork()
        if pid == 0:
            termios.tcsetwinsize(0, (21, 55))
            os.environ["PATH"] = str(launcher) + os.pathsep + os.environ["PATH"]
            os.execv(self.desktop, list(map(str, self.command("access", "--output-dir", self.tmp))))
        pending = b""

        def expect(label, seconds=25):
            nonlocal pending
            until = time.monotonic() + seconds
            marker = label.encode()
            while marker not in pending:
                left = until - time.monotonic()
                if left <= 0 or not select.select([terminal], [], [], left)[0]:
                    raise AssertionError("Terminal did not display " + label)
                chunk = os.read(terminal, 65536)
                if not chunk:
                    raise AssertionError("Terminal closed before " + label)
                pending += chunk
            pending = pending.split(marker, 1)[1]

        def press(keys):
            os.write(terminal, keys.encode())

        def screen(word):
            # Ratatui may position the cursor between words when drawing only
            # changed cells. Wait for a new alternate screen and one whole word.
            expect("\x1b[?1049h")
            expect(word)

        try:
            up, down, end = "\x1b[A", "\x1b[B", "\x1b[F"
            screen("Devices")
            press("\t\r")
            screen("name")
            press("Nearby phone\r")
            screen("QR")
            press(down + "\r")
            screen("Destination")
            press("\r")
            screen("folder")
            profile = self.tmp / "Nearby phone.conf"
            assert profile.is_file()
            # Back from the export goes straight to the card for a delayed recipient.
            press("\x1b")
            screen("QR")
            press(up + "\r")
            expect("Enter or Esc")
            self.awg(profile)
            self.https("AmneziaWG", "world")
            screen("recorded")
            press("\x1b")
            screen("QR")
            press("\x1b")
            screen("Devices")
            press("\t" + end + "\r")
            until = time.monotonic() + 6
            while time.monotonic() < until:
                done, status = os.waitpid(pid, os.WNOHANG)
                if done:
                    break
                if select.select([terminal], [], [], 0.1)[0]:
                    try:
                        os.read(terminal, 65536)
                    except OSError as error:
                        if error.errno != errno.EIO:
                            raise
            else:
                raise AssertionError("Terminal did not quit")
        except BaseException:
            if os.waitpid(pid, os.WNOHANG)[0] == 0:
                os.kill(pid, signal.SIGKILL)
            raise
        finally:
            os.close(terminal)
            try:
                os.waitpid(pid, 0)
            except ChildProcessError:
                pass
        assert os.waitstatus_to_exitcode(status) == 0

    def infra(self):
        run(
            "docker",
            "network",
            "create",
            "--internal",
            "--ipv6",
            "--subnet",
            V4 + "0/24",
            "--subnet",
            V6 + "/64",
            "--label",
            "vpn-access-lab=" + self.prefix,
            self.prefix,
        )
        self.network_created = True
        assert (
            run(
                "docker", "network", "inspect", "--format", "{{.Internal}}", self.prefix
            ).stdout.strip()
            == b"true"
        )
        run(
            "ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", self.tmp / "client-key"
        )
        run(
            "openssl",
            "req",
            "-x509",
            "-nodes",
            "-newkey",
            "rsa:2048",
            "-days",
            "2",
            "-subj",
            "/CN=ru.test",
            "-addext",
            "subjectAltName=DNS:ru.test,DNS:world.test,DNS:reality.test",
            "-keyout",
            self.tmp / "tls.key",
            "-out",
            self.ca,
        )
        dns_args = [
            "--no-daemon",
            "--no-resolv",
            "--no-hosts",
            "--bind-interfaces",
            "--local=/test/",
        ]
        dns_args.extend(
            f"--address=/{name}.test/{prefix}{num}"
            for name, num in ENDPOINTS.items()
            for prefix in (V4, V6)
        )
        self.start("dns", 53, HOST, ["--entrypoint", "dnsmasq"], dns_args)
        nginx = self.tmp / "https.conf"
        nginx.write_text("""pid /tmp/nginx.pid;
events {}
http { access_log off; server {
 listen 443 ssl http2; listen [::]:443 ssl http2; ssl_protocols TLSv1.3;
 ssl_certificate /tmp/cert.pem; ssl_certificate_key /tmp/tls.key;
 location / { default_type text/plain; return 200 "$remote_addr"; }
}}
""")
        for name, num in ENDPOINTS.items():
            self.start(name, num, NODE, ["--entrypoint", "sleep"], ["infinity"])
            self.put(name, self.ca, "/tmp/cert.pem")
            self.put(name, self.tmp / "tls.key", "/tmp/tls.key")
            self.put(name, nginx, "/tmp/https.conf")
            self.ex(name, "nginx", "-c", "/tmp/https.conf")
        config = []
        for role, num in (("a", 10), ("b", 20)):
            self.start(
                role,
                num,
                HOST,
                ["--privileged", "--entrypoint", "dockerd"],
                [
                    "--host=unix:///var/run/docker.sock",
                    "--storage-driver=vfs",
                    "--dns=" + V4 + "53",
                ],
            )
            wait_for(
                lambda role=role: (
                    self.ex(role, "docker", "info", check=False).returncode == 0
                ),
                "test Docker " + role,
                90,
            )
            self.ex(role, "ip", "route", "replace", "default", "via", V4 + "1")
            self.ex(role, "ip", "-6", "route", "replace", "default", "via", V6 + "1")
            self.ex(
                role,
                "sh",
                "-ec",
                "mkdir -p /root/.ssh /run/sshd; chmod 700 /root/.ssh; "
                "cat >/root/.ssh/authorized_keys; chmod 600 /root/.ssh/authorized_keys; "
                'ssh-keygen -A; passwd -d root >/dev/null; cat /proc/sys/kernel/random/uuid | tr -d "-" >/etc/machine-id; '
                "/usr/sbin/sshd -o PasswordAuthentication=no -o PermitRootLogin=prohibit-password",
                data=(self.tmp / "client-key.pub").read_bytes(),
            )
            public = (
                self.ex(role, "cat", "/etc/ssh/ssh_host_ed25519_key.pub")
                .stdout.decode()
                .strip()
            )
            with (self.tmp / "known_hosts").open("a") as out:
                print("vpn-lab-" + role, public, file=out)
            config.append(
                f"Host vpn-lab-{role}\n User root\n HostKeyAlias vpn-lab-{role}\n"
                f" ProxyCommand docker exec -i {self.box(role)} nc 127.0.0.1 22\n"
            )
            # No internet on this network. Preload the exact image and deterministic country fixture.
            with self.archive.open("rb") as archive:
                subprocess.run(
                    ["docker", "exec", "-i", self.box(role), "docker", "load"],
                    stdin=archive,
                    stdout=subprocess.DEVNULL,
                    check=True,
                )
            country = {
                "month": datetime.datetime.now(datetime.UTC).strftime("%Y-%m"),
                "v4": [[V4 + "31", V4 + "31"]],
                "v6": [[V6 + "31", V6 + "31"]],
            }
            self.ex(
                role,
                "docker",
                "run",
                "--rm",
                "-i",
                "--entrypoint",
                "sh",
                "-v",
                "vpn-access-v2_state:/var/lib/vpn-access",
                NODE,
                "-ec",
                "cat >/var/lib/vpn-access/countries.json",
                data=json.dumps(country).encode(),
            )
            if role == "a":
                # An independently managed service must keep its TCP/UDP ports through setup and rollback.
                self.ex(
                    role,
                    "docker",
                    "run",
                    "-d",
                    "--name",
                    "existing-service",
                    "-p",
                    V4 + "10:443:9443/tcp",
                    "-p",
                    V4 + "10:1234:9234/udp",
                    "--entrypoint",
                    "sleep",
                    NODE,
                    "infinity",
                )
            else:
                # Exercise the native controller's image upload, including its SSH framing and digest check.
                self.ex(role, "docker", "image", "rm", NODE)
        self.ssh.write_text(
            "".join(config) + f"Host *\n IdentityAgent none\n IdentitiesOnly yes\n"
            f' IdentityFile "{self.tmp}/client-key"\n UserKnownHostsFile "{self.tmp}/known_hosts"\n'
            " StrictHostKeyChecking yes\n GlobalKnownHostsFile /dev/null\n"
        )
        self.ssh.chmod(0o600)

    def start_clients(self):
        for name, num in (("client", 40), ("proxy", 41)):
            opts = ["--entrypoint", "sleep"]
            if name == "client":
                opts.extend(
                    [
                        "--cap-drop",
                        "ALL",
                        "--cap-add",
                        "NET_ADMIN",
                        "--device",
                        "/dev/net/tun",
                    ]
                )
            self.start(name, num, NODE, opts, ["infinity"])
            self.put(name, self.ca, "/tmp/ca.pem")

    def awg(self, path):
        parsed = configparser.ConfigParser(interpolation=None)
        parsed.optionxform = str
        parsed.read(path)
        iface = parsed["Interface"]
        self.ex("client", "ip", "link", "del", "lab-client", check=False)
        self.ex(
            "client",
            "sh",
            "-ec",
            "amneziawg-go -f lab-client >/tmp/client.log 2>&1 </dev/null &",
        )
        wait_for(
            lambda: (
                b"lab-client"
                in self.ex("client", "awg", "show", "interfaces", check=False).stdout
            ),
            "client TUN",
        )
        conf = "[Interface]\n" + "".join(
            f"{k} = {v}\n"
            for k, v in iface.items()
            if k not in ("Address", "MTU", "DNS")
        )
        conf += "[Peer]\n" + "".join(f"{k} = {v}\n" for k, v in parsed["Peer"].items())
        self.ex(
            "client",
            "sh",
            "-ec",
            "umask 077; cat >/tmp/peer.conf; awg setconf lab-client /tmp/peer.conf",
            data=conf.encode(),
            quiet=True,
        )
        for addr in iface["Address"].split(","):
            self.ex("client", "ip", "addr", "add", addr.strip(), "dev", "lab-client")
        self.ex("client", "ip", "link", "set", "lab-client", "mtu", "1280", "up")
        for num in (31, 32):
            self.ex(
                "client",
                "ip",
                "route",
                "replace",
                V4 + str(num) + "/32",
                "dev",
                "lab-client",
            )
            if "," in iface["Address"]:
                self.ex(
                    "client",
                    "ip",
                    "-6",
                    "route",
                    "replace",
                    V6 + str(num) + "/128",
                    "dev",
                    "lab-client",
                )

    def xray(self, path):
        link = urlsplit(path.read_text().strip())
        q = {k: v[0] for k, v in parse_qs(link.query).items()}
        cfg = {
            "log": {"loglevel": "info"},
            "inbounds": [{"listen": "127.0.0.1", "port": 1080, "protocol": "socks"}],
            "outbounds": [
                {
                    "protocol": "vless",
                    "settings": {
                        "vnext": [
                            {
                                "address": link.hostname,
                                "port": link.port,
                                "users": [{"id": link.username, "encryption": "none"}],
                            }
                        ]
                    },
                    "streamSettings": {
                        "network": "xhttp",
                        "security": "reality",
                        "realitySettings": {
                            "serverName": q["sni"],
                            "fingerprint": q["fp"],
                            "password": q["pbk"],
                            "shortId": q["sid"],
                        },
                        "xhttpSettings": {"path": q["path"], "mode": q["mode"]},
                    },
                }
            ],
        }
        self.ex(
            "proxy",
            "sh",
            "-ec",
            'if test -f /tmp/app.pid; then kill "$(cat /tmp/app.pid)" 2>/dev/null || true; fi; '
            "umask 077; cat >/tmp/app.json; xray run -config /tmp/app.json >/tmp/app.log 2>&1 </dev/null & echo $! >/tmp/app.pid",
            data=json.dumps(cfg).encode(),
            quiet=True,
        )
        wait_for(
            lambda: b":1080 " in self.ex("proxy", "ss", "-lnt").stdout,
            "Xray client listener",
        )

    def https(self, proto, name, ipv6=False, reachable=True):
        num = ENDPOINTS[name]
        dst = (V6 if ipv6 else V4) + str(num)
        expected = (V6 if ipv6 else V4) + ("10" if name == "ru" else "20")
        box, extra = (
            ("client", [])
            if proto == "AmneziaWG"
            else ("proxy", ["--socks5", "127.0.0.1:1080"])
        )
        result = self.ex(
            box,
            "curl",
            "--noproxy",
            "",
            *extra,
            "--cacert",
            "/tmp/ca.pem",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "--resolve",
            f"{name}.test:443:" + ("[" + dst + "]" if ipv6 else dst),
            "-fsS",
            "https://" + name + ".test/ip",
            check=False,
        )
        if not reachable:
            if result.returncode == 0:
                raise AssertionError(
                    f"{proto} unexpectedly reached {name} with B stopped"
                )
            return
        if result.returncode or result.stdout.decode().strip() != str(
            ipaddress.ip_address(expected)
        ):
            raise AssertionError(
                f"{proto} {dst}: expected {expected}, received {result.stdout[:90]!r}. "
                + result.stderr.decode()[:240]
            )

    def diagnostics(self):
        def print_tail(data):
            content = data.decode(errors="replace")
            content = re.sub(r"[A-Za-z0-9_+/=-]{28,}", "[redacted]", content)
            for line in content.splitlines()[-8:]:
                print(line[:480], flush=True)

        for role in ("a", "b"):
            print_tail(
                self.node(
                    role,
                    "ps",
                    "--all",
                    "--format",
                    "{{.Service}} {{.State}}",
                    check=False,
                ).stdout
            )
            print_tail(
                self.node(
                    role, "logs", "--tail", "8", "gateway", "relay", "xray", check=False
                ).stdout
            )
            probe = self.node(
                role,
                "exec",
                "-T",
                "relay",
                "openssl",
                "s_client",
                "-connect",
                "127.0.0.1:24114",
                "-servername",
                "reality.test",
                "-alpn",
                "h2",
                "-brief",
                check=False,
                timeout=12,
            )
            print_tail(probe.stderr)
        print_tail(self.ex("proxy", "tail", "-12", "/tmp/app.log", check=False).stdout)

    def cleanup(self):
        if not self.network_created:
            return
        names = run(
            "docker", "ps", "-aq", "--filter", "label=vpn-access-lab=" + self.prefix
        ).stdout.split()
        if names:
            run("docker", "rm", "-fv", *[n.decode() for n in names], timeout=180)
        run("docker", "network", "rm", self.prefix)

    def exercise(self):
        print("Starting two isolated test VPS", flush=True)
        self.infra()
        with self.archive.open("rb") as archive:
            checksum = hashlib.file_digest(archive, "sha256").hexdigest()
        install = [
            "install",
            "--sni",
            "reality.test",
            "--image",
            self.archive,
            "--image-sha256",
            checksum,
            "--yes",
        ]
        print("Installing through the native controller over SSH", flush=True)
        owner_copies = self.tmp / "owner copies"
        installed = self.cli(*install, "--output-dir", owner_copies)
        assert "100%" in installed.stderr.decode()
        language = self.state / "language.json"
        language.write_text(json.dumps("en"))
        deployment = json.loads(
            next(self.state.glob("containers/*/deployment.json")).read_text()
        )
        assert deployment["a"]["tcp"] != 443 and deployment["a"]["udp"] != 1234
        wait_for(
            lambda: self.cli("check", check=False).returncode == 0,
            "IPv6 handshakes",
            80,
        )
        self.start_clients()
        root = next((self.state / "containers").iterdir())
        for group, count in (("direct", 3), ("original", 6)):
            copies = list((owner_copies / group).iterdir())
            assert len(copies) == count
            for path in copies:
                assert path.read_bytes() == (root / group / "profiles" / path.name).read_bytes()
        for role, peer in (("a", "20"), ("b", "10")):
            line = self.node(
                role, "exec", "-T", "gateway", "awg", "show", "va-link", "endpoints"
            ).stdout.decode()
            assert "[" + V6 + peer + "]:" in line, "Inter-server endpoint is not IPv6"
            print(f"{role.upper()} saw its peer at [{V6}{peer}]", flush=True)
        for group, entry in (("direct", "A"), ("original", "A"), ("original", "B")):
            folder = root / group / "profiles"
            self.awg(folder / (entry + "-AWG31.conf"))
            self.xray(folder / (entry + "-Xray.txt"))
            for proto in ("AmneziaWG", "Xray"):
                for family in (False, True):
                    for site in ("ru", "world"):
                        self.https(proto, site, family)
                print(
                    f"{group}/{entry} {proto}: HTTPS IPv4/IPv6 exits A for RU and B for world",
                    flush=True,
                )
        out = self.tmp / "device copies"
        out.mkdir()
        conflict = out / "Тест-02.conf"
        conflict.write_text("existing file")
        batch = ["share-batch", "--prefix", "Тест", "--count", "2", "--output-dir", out]
        partial = self.cli(*batch, check=False)
        assert partial.returncode != 0
        assert partial.stdout.decode().splitlines() == [str(out / "Тест-01.conf")]
        assert conflict.read_text() == "existing file" and b"1/2" in partial.stderr
        conflict.unlink()
        names = self.cli(*batch).stdout.decode().splitlines()
        assert len(names) == 2
        first = Path(names[0])
        assert first.parent == out
        internal = Path(self.cli("share", "Тест-01").stdout.decode().strip())
        assert internal != first and internal.read_bytes() == first.read_bytes()
        assert first.read_bytes() != Path(names[1]).read_bytes()
        assert len(self.cli("users").stdout.decode().splitlines()) == 3
        self.cli("qr", "Тест-01")
        self.awg(first)
        self.https("AmneziaWG", "world")
        listing = self.menu(2, "r", "", "q").stdout.decode()
        assert any("Тест-01" in line and ("Last seen" in line or "Последняя связь" in line)
                   for line in listing.splitlines())
        self.cli("revoke", "Тест-01", "--yes")
        self.https("AmneziaWG", "world", reachable=False)
        route = self.cli("route", V4 + "31")
        assert b"Exit via server A in Russia" in route.stderr
        assert "Device → A → Site" in route.stdout.decode()
        language.write_text(json.dumps("ru"))
        route = self.menu(5, V4 + "32", "", "q").stdout.decode()
        assert "Выход через сервер B за рубежом" in route
        assert "Устройство → A → B → Сайт" in route
        language.write_text(json.dumps("en"))
        # Test a fresh authenticated connection to A while B is completely unavailable.
        self.node("b", "stop")
        diagnosis = self.menu(3, "d", "", "q").stdout.decode()
        assert "Server A · SSH available" in diagnosis
        assert "Server B · SSH available · gateway status unknown" in diagnosis
        assert "Tunnel A ↔ B · IPv6 · unknown" in diagnosis
        self.awg(root / "direct/profiles/A-AWG31.conf")
        self.xray(root / "direct/profiles/A-Xray.txt")
        for proto in ("AmneziaWG", "Xray"):
            self.https(proto, "ru")
            self.https(proto, "world", reachable=False)
        print("B offline: RU still works on A; world traffic is blocked", flush=True)
        self.node("b", "up", "-d", "--wait")
        keep = (root / "direct/profiles/A-AWG31.conf").read_bytes()
        self.cli("rollback", "--yes")
        for role in ("a", "b"):
            assert not self.node(role, "ps", "-q").stdout.strip()
            self.ex(role, "docker", "volume", "inspect", "vpn-access-v2_state")
        assert (
            self.ex(
                "a",
                "docker",
                "inspect",
                "--format",
                "{{.State.Running}}",
                "existing-service",
            ).stdout.strip()
            == b"true"
        )
        # Reinstall using the menu. Correct B's port in place, issue an individual
        # profile, display its QR and save a named copy before returning to Home.
        menu_file = self.tmp / "menu export" / "My phone.conf"
        answers = [
            "7", "1", "", "", "", "", "", "invalid-port", "", "yes",
            "1", "TUI Phone", "1", "2", str(menu_file), "", "3", "", "q",
        ]
        menu = self.cli("access", *install[1:], data=("\n".join(answers) + "\n").encode())
        assert b"Scan.html" in menu.stdout and b"65535" in menu.stderr
        assert menu_file.is_file()
        guide = menu_file.with_suffix(".amnezia-en.txt").read_text()
        assert "AmneziaVPN" in guide and "Connect" in guide and "PrivateKey" not in guide
        assert json.loads((self.state / "export-folder.json").read_text()) == str(menu_file.parent)
        assert menu_file.read_bytes() == Path(self.cli("share", "TUI Phone").stdout.decode().strip()).read_bytes()
        guests = root / "direct/guests"
        phone = next(p.parent for p in guests.glob("*/name.json") if json.loads(p.read_text()) == "TUI Phone")
        # Simulate interruption after the server registered the key and before VPN.conf was written.
        (phone / "VPN.conf").unlink()
        recovered = self.tmp / "recovered phone.conf"
        reopened = self.menu(1, "TUI PHONE", 1, 2, recovered, "", "", "q")
        assert b"already has a profile" in reopened.stdout
        assert recovered.read_bytes() == menu_file.read_bytes()
        collision = out / "Team-02.conf"
        collision.write_text("another profile")
        alternative = self.tmp / "alternative folder"
        retry = self.menu(4, "Team", 2, out, 2, alternative, "", "q")
        assert b"1/2" in retry.stderr and collision.read_text() == "another profile"
        assert (out / "Team-01.conf").read_bytes() == (alternative / "Team-01.conf").read_bytes()
        assert (alternative / "Team-02.conf").is_file()
        fresh = self.tmp / "second batch"
        added = self.menu(4, "Team", 2, 1, fresh, "", "q")
        assert b"Team-03" in added.stdout and b"Team-04" in added.stdout
        copies = self.tmp / "copies of original batch"
        self.menu(4, "team", 2, 2, copies, "", "q")
        for old in alternative.glob("*.conf"):
            assert (copies / old.name).read_bytes() == old.read_bytes()
        devices = self.cli("users").stdout.decode()
        assert len([line for line in devices.splitlines() if line.startswith("Team-")]) == 4
        batch_files = [*alternative.glob("*.conf"), *fresh.glob("*.conf")]
        keys = {next(line for line in f.read_text().splitlines() if line.startswith("PrivateKey")) for f in batch_files}
        assert len(keys) == 4
        assert (root / "direct/profiles/A-AWG31.conf").read_bytes() == keep
        assert "Тест-02" in self.cli("users").stdout.decode()
        wait_for(
            lambda: self.cli("check", check=False).returncode == 0,
            "restored IPv6 handshakes",
            80,
        )
        self.awg(root / "direct/profiles/A-AWG31.conf")
        self.https("AmneziaWG", "world")
        self.check_handoff()
        run("docker", "stop", "--time", "1", self.box("b"))
        diagnosis = self.menu(3, "", "q").stdout.decode()
        assert "Server A · SSH available" in diagnosis and "Server B · SSH unavailable" in diagnosis
        assert "UTC" in diagnosis and "Tunnel A ↔ B · IPv6 · unknown" in diagnosis
        for command in ("status", "check"):
            failed = self.cli(command, check=False)
            assert failed.returncode and b"Server A" in failed.stderr and b"Server B" in failed.stderr
            assert [r["role"].lower() for r in json.loads(failed.stdout)] == ["a"]
        run("docker", "stop", "--time", "1", self.box("a"))
        # Older archives retained the hashed directory and profile, sometimes without the label or sharing copy.
        internal = next(path.parent for path in guests.glob("*/name.json") if json.loads(path.read_text()) == "Team-03")
        (internal / "name.json").unlink()
        (phone / "name.json").unlink()
        label = "Profile " + internal.name[:12]
        listing = self.menu(2, "", "q").stdout.decode()
        slot = re.search(r"(?m)^(\d+)  " + re.escape(label) + r"$", listing)
        assert slot and "TUI Phone" in listing and "access status unknown" in listing
        offline = self.tmp / "offline.conf"
        result = self.menu(2, slot[1], 1, 2, offline, "", "", "", "q")
        assert b"Scan.html" in result.stdout and "Waiting" not in result.stdout.decode()
        assert offline.read_bytes() == (fresh / "Team-03.conf").read_bytes()
        print(
            "Passed distinct batches, handoff, revocation, reinstall, partial diagnostics and offline export",
            flush=True,
        )


def main():
    args = argparse.ArgumentParser()
    args.add_argument("--desktop", type=Path, required=True)
    args.add_argument("--image", type=Path, required=True)
    args = args.parse_args()
    with tempfile.TemporaryDirectory(prefix="vpn-container-lab-") as tmp:
        lab = Lab(Path(tmp), args.desktop, args.image)
        try:
            lab.exercise()
        except BaseException:
            try:
                lab.diagnostics()
            except (OSError, subprocess.SubprocessError):
                pass
            raise
        finally:
            lab.cleanup()


if __name__ == "__main__":
    main()
