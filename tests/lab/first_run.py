"""Manual CI integration test on two disposable Ubuntu systems. Uses no production credentials."""

import http.server
import ipaddress
import os
from pathlib import Path
import re
import secrets
import ssl
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
NET = "vpn-setup-lab"
SERVERS = {"a": ("192.0.2.21", "vpnsetupuser"), "b": ("192.0.2.22", "root")}
# Two /32 aliases on the disposable runner's bridge. Xray blocks TEST-NET as
# a private destination; these globally scoped AS112 addresses remain on the bridge.
RU, WORLD = "192.31.196.3", "192.31.196.4"


def run(*args, **kw):
    return subprocess.run(list(map(str, args)), check=True, **kw)


def client():
    # The CI runner has one public address. Two local HTTPS destinations independently
    # report the actual source address after SNAT on each virtual server.
    sys.path.insert(0, str(ROOT / "scripts"))
    import cli
    import profiles
    from login_session import LoginSession

    read = LoginSession.read
    private = profiles.private

    def trace_client(path, value):
        if path.name == "client.json":
            import json

            obj = json.loads(value)
            obj["log"] = {
                "loglevel": "info",
                "error": str(Path(sys.argv[-1]).parent / "xray-test.log"),
            }
            value = json.dumps(obj)
        private(path, value)

    profiles.private = trace_client

    need_retry = True

    def lab_targets(self, script, *args, **kw):
        nonlocal need_retry
        if script == "audit.py" and args[2] == "v4":
            if need_retry and sys.argv[1] == "access":
                need_retry = False
                raise TimeoutError("Simulated first internet check timeout")
            run(
                "docker",
                "exec",
                NET + "-b",
                "nft",
                "add",
                "element",
                "inet",
                "two_vps_vpn",
                "ru4",
                "{",
                RU,
                "}",
            )
            fixtures = [
                dict(Host=h + ".vpn.test", IP=ip, Path="/", Expect=SERVERS[role][0])
                for h, ip, role in (("ru", RU, "a"), ("world", WORLD, "b"))
            ]
            # Both containers share the CI host's public NAT. Also exercise the real
            # internet, using B's independently measured public address for comparison.
            host = "api.ipify.org"
            on_b = ["docker", "exec", NET + "-b"]
            address = run(
                *on_b, "getent", "ahostsv4", host, capture_output=True, text=True
            ).stdout.split()[0]
            seen = run(
                *on_b,
                "curl",
                "-4fsS",
                "--noproxy",
                "*",
                "--max-time",
                "15",
                "--retry",
                "2",
                "--resolve",
                f"{host}:443:{address}",
                f"https://{host}/",
                capture_output=True,
                text=True,
            ).stdout.strip()
            fixtures.append(
                dict(Host=host, IP=address, Path="/", Expect=str(ipaddress.IPv4Address(seen)))
            )
            return fixtures
        return read(self, script, *args, **kw)

    LoginSession.read = lab_targets
    if sys.argv[1] == "maintenance":
        from operator_checks import check

        check(Path(sys.argv[2]))
        return
    sys.argv = ["vpn", "access", "--state-dir", sys.argv[2], "--ssh-config", sys.argv[3]]
    cli.entry()


def web(folder):
    class Echo(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            body = self.client_address[0].encode("ascii")
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(folder / "cert.pem", folder / "key.pem")
    for address in (RU, WORLD):
        httpd = http.server.ThreadingHTTPServer((address, 443), Echo)
        httpd.socket = ctx.wrap_socket(httpd.socket, server_side=True)
        threading.Thread(target=httpd.serve_forever, daemon=True).start()
    print("ready", flush=True)
    sys.stdin.read()


def drive(folder, passwords):
    import pexpect

    env = {
        **os.environ,
        "TERM": "xterm",
        "CURL_CA_BUNDLE": str(folder / "ca.pem"),
        "SSL_CERT_FILE": str(folder / "ca.pem"),
    }
    proc = pexpect.spawn(
        sys.executable,
        [__file__, "client", str(folder / "state"), str(folder / "ssh")],
        cwd=ROOT,
        env=env,
        encoding="utf-8",
        dimensions=(36, 110),
        timeout=300,
    )
    try:
        proc.expect_exact("Esc/Q Quit")
        proc.send("5")
        proc.expect_exact("Your two servers")
        for n, (ip, user) in enumerate(SERVERS.values()):
            proc.send("\x1b[200~IPv4: " + ip + "\nLogin: " + user + "\nSSH port: 22\x1b[201~")
            proc.send("\t\t" + ("\r" if n else "\t"))
        seen = []
        while True:
            step = proc.expect(
                [
                    r"root@192\.0\.2\.22's password:",
                    r"vpnsetupuser@192\.0\.2\.21's password:",
                    r"Administrator password for vpnsetupuser@192\.0\.2\.21[^:]*:",
                    "Review your servers",
                    "Error:",
                    pexpect.EOF,
                ],
                timeout=60,
            )
            if step == 3:
                break
            if step > 3 or step in seen:
                raise AssertionError("Password login or discovery failed: " + proc.before[-1000:])
            seen.append(step)
            proc.sendline(passwords["b" if step == 0 else "a"])
        assert set(seen) == {0, 1, 2}, seen
        proc.expect_exact("Esc/Q Back")
        proc.send("1")
        proc.expect_exact("Internet access needs attention", timeout=720)
        before_retry = proc.before
        proc.expect_exact("Esc/Q Back")
        proc.send("1")
        result = proc.expect(
            ["Both VPN connections passed the internet test.", "Error:", pexpect.EOF], timeout=720
        )
        transcript = proc.before
        assert "Installing software on server" not in transcript
        assert before_retry.count("Installing software on server") == 2
        if result != 0:
            proc.expect([r"Press Enter to return", pexpect.EOF], timeout=10)
            raise AssertionError("Clean setup failed:\n" + transcript[-2500:] + proc.before[-1800:])
        for protocol in ("TCP", "UDP"):
            assert "Server B received " + protocol in transcript, protocol
        for dest, (ip, _) in zip(("ru", "world"), SERVERS.values()):
            assert transcript.count(f"{dest}.vpn.test → {ip} (HTTPS 200)") == 2, dest
        assert transcript.count("api.ipify.org → ") == 2, "public HTTPS"
        proc.expect_exact("Esc/Q Back")
        proc.send("\r")
        proc.expect_exact("Esc/Q Quit")
        proc.send("q")
        proc.expect(pexpect.EOF)
        assert len(list((folder / "state").glob("*/profiles/*"))) == 6
        for path in (folder / "state").rglob("*"):
            if path.is_file() and "cache" not in path.relative_to(folder / "state").parts:
                data = path.read_bytes()
                assert all(p.encode() not in data for p in passwords.values()), path.name
        print(
            "Fresh password-only setup, IPv6 ingress and HTTPS exits verified through both client profiles."
        )
    except (AssertionError, pexpect.ExceptionPexpect) as exc:
        message = str(exc)
        for password in passwords.values():
            message = message.replace(password, "[hidden]")
        raise AssertionError(message) from None
    finally:
        proc.close(force=True)


def lab(folder):
    run("docker", "build", "--progress=plain", "-t", NET, ROOT / "tests/lab")
    run(
        "docker",
        "network",
        "create",
        "--ipv6",
        "--subnet",
        "192.0.2.0/24",
        "--subnet",
        "2001:db8:70::/64",
        "-o",
        "com.docker.network.bridge.name=br-vpnsetup",
        NET,
    )
    try:
        passwords = {}
        known = []
        for r, (ip, user) in SERVERS.items():
            node = NET + "-" + r
            run(
                "docker",
                "run",
                "-d",
                "--privileged",
                "--cgroupns=private",
                "--tmpfs",
                "/run",
                "--tmpfs",
                "/tmp",
                "--network",
                NET,
                "--ip",
                ip,
                "--ip6",
                "2001:db8:70::" + ip.split(".")[-1],
                "--name",
                node,
                NET,
            )
            for _ in range(40):
                check = subprocess.run(
                    ["docker", "exec", node, "systemctl", "show", "-p", "Version"],
                    capture_output=True,
                )
                if check.returncode == 0:
                    break
                time.sleep(0.5)
            else:
                subprocess.run(["docker", "logs", "--tail", "30", node])
                raise RuntimeError("systemd did not start in " + node)
            run(
                "docker",
                "exec",
                node,
                "sh",
                "-ec",
                "mkdir -p /dev/net; test -c /dev/net/tun || mknod -m 0600 /dev/net/tun c 10 200",
            )
            run("docker", "exec", node, "ssh-keygen", "-A")
            passwords[r] = secrets.token_urlsafe(24)
            run(
                "docker",
                "exec",
                "-i",
                node,
                "chpasswd",
                input=(user + ":" + passwords[r] + "\n").encode(),
            )
            run("docker", "exec", node, "systemctl", "start", "ssh")
            key = run(
                "docker",
                "exec",
                node,
                "cat",
                "/etc/ssh/ssh_host_ed25519_key.pub",
                capture_output=True,
                text=True,
            ).stdout
            known.append(ip + " " + key.strip())
        (folder / "known").write_text("\n".join(known) + "\n")
        (folder / "ssh").write_text(
            f"Host *\n  UserKnownHostsFile {folder}/known\n  PubkeyAuthentication no\n  HostKeyAlgorithms ssh-ed25519\n"
        )
        for ip in (RU, WORLD):
            run("sudo", "ip", "addr", "add", ip + "/32", "dev", "br-vpnsetup")
        run(
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=VPN setup test",
            "-addext",
            "subjectAltName=DNS:ru.vpn.test,DNS:world.vpn.test",
            "-keyout",
            folder / "key.pem",
            "-out",
            folder / "cert.pem",
            stderr=subprocess.DEVNULL,
        )
        (folder / "ca.pem").write_bytes(
            Path("/etc/ssl/certs/ca-certificates.crt").read_bytes()
            + (folder / "cert.pem").read_bytes()
        )
        with subprocess.Popen(
            ["sudo", sys.executable, __file__, "web", str(folder)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        ) as server:
            try:
                assert server.stdout.readline().strip() == b"ready"
                try:
                    drive(folder, passwords)
                    run(
                        sys.executable,
                        __file__,
                        "maintenance",
                        folder,
                        env={
                            **os.environ,
                            "CURL_CA_BUNDLE": str(folder / "ca.pem"),
                            "SSL_CERT_FILE": str(folder / "ca.pem"),
                        },
                    )
                except Exception:
                    # Only diagnostic lines from the disposable instances. Never dump an Xray configuration.
                    for role, unit in (("a", "two-vps-relay"), ("b", "two-vps-xray")):
                        run(
                            "docker",
                            "exec",
                            NET + "-" + role,
                            "journalctl",
                            "-u",
                            unit,
                            "--no-pager",
                            "-n",
                            "12",
                            "-o",
                            "cat",
                        )
                    for chain in ("xray_out", "choose", "nat"):
                        run(
                            "docker",
                            "exec",
                            NET + "-b",
                            "nft",
                            "list",
                            "chain",
                            "inet",
                            "two_vps_vpn",
                            chain,
                        )
                    log = folder / "xray-test.log"
                    if log.is_file():
                        lines = log.read_text(errors="replace").splitlines()
                        print(re.sub(r"[a-zA-Z0-9_/+=-]{32,}", "…", "\n".join(lines[-25:])))
                    raise
            finally:
                server.stdin.close()
    finally:
        for r in SERVERS:
            subprocess.run(["docker", "rm", "-f", NET + "-" + r], check=False)
        subprocess.run(["docker", "network", "rm", NET], check=False)


if __name__ == "__main__":
    if sys.argv[1:] and sys.argv[1] in ("client", "maintenance"):
        client()
    elif sys.argv[1:] and sys.argv[1] == "web":
        web(Path(sys.argv[2]))
    elif os.environ.get("GITHUB_ACTIONS") == "true":
        with tempfile.TemporaryDirectory() as directory:
            lab(Path(directory))
