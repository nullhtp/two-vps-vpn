"""Exercise the packaged terminal entry point with a local-only profile."""
import contextlib
import errno
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import select
import shutil
import signal
import struct
import sys
import tempfile
import termios
import time

ENTER = b"\r"
ESC = b"\x1b"
DOWN = ESC + b"[B"
UP = ESC + b"[A"
END = ESC + b"[F"


class Terminal:
    def __init__(self, fd):
        self.fd = fd
        self.pending = b""

    def send(self, keys):
        os.write(self.fd, keys)

    def resize(self, columns):
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, columns, 0, 0))

    def expect(self, word, timeout=8):
        token = word.encode()
        end = time.monotonic() + timeout
        while token not in self.pending:
            remaining = end - time.monotonic()
            if remaining <= 0 or not select.select([self.fd], [], [], remaining)[0]:
                raise AssertionError(f"Missing terminal text {word!r}: {self.pending[-500:]!r}")
            chunk = os.read(self.fd, 65536)
            if not chunk:
                raise AssertionError(f"Terminal closed before {word!r}")
            self.pending += chunk
        self.pending = self.pending.split(token, 1)[1]

    def screen(self, word, timeout=8):
        self.expect("\x1b[?1049h", timeout)
        self.expect(word)


@contextlib.contextmanager
def launch(binary, root, extra=(), state=None):
    pid, fd = pty.fork()
    if pid == 0:
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 96, 0, 0))
        env = dict(os.environ, PATH=f"{root}/bin:{os.environ['PATH']}", LC_ALL="C")
        args = [binary, "access", "--state-dir", str(state or root / "state"), *extra]
        os.execve(binary, args, env)
    try:
        terminal = Terminal(fd)
        yield terminal
        deadline = time.monotonic() + 5
        closing = bytearray(terminal.pending)
        while time.monotonic() < deadline:
            if select.select([fd], [], [], 0.05)[0]:
                try:
                    closing.extend(os.read(fd, 65536))
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                pid = None
                assert os.waitstatus_to_exitcode(status) == 0
                assert b"\x1b[?1049l\x1b[?25h" in closing
                break
        else:
            raise AssertionError("Terminal did not exit")
    finally:
        os.close(fd)
        if pid is not None:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)


def run(binary, root):
    state = root / "state"
    state.mkdir(mode=0o700)
    probe = root / "bin"
    probe.mkdir()
    for name in ("open", "xdg-open", "ssh"):
        script = probe / name
        # Reject the QR page, but record the folder opened after an export.
        script.write_text(f'#!/bin/sh\ntouch "{root}/{name}.called"\n'
                          f'[ -d "$1" ] || exit 1\nprintf "%s" "$1" > "{root}/opened-folder"\n')
        script.chmod(0o700)

    with launch(binary, root) as terminal:
        terminal.screen("Set")
        terminal.expect("Restore")
        terminal.send(DOWN * 2 + ENTER)
        terminal.screen("Настроить")
        terminal.expect("Восстановить")
        terminal.send(DOWN * 2 + ENTER)
        terminal.screen("Set")
        terminal.send(ENTER)
        terminal.screen("Entrance")
        terminal.send(ENTER)
        terminal.screen("Entrance")
        terminal.send(b"first-host" + ENTER)
        terminal.screen("first-host")
        terminal.send(DOWN * 2 + ENTER)
        terminal.screen("Exit")
        terminal.send(b"second-host" + ENTER)
        terminal.screen("first-host")
        terminal.send(DOWN + ENTER)
        terminal.screen("Login")
        terminal.send(DOWN * 2 + ENTER)
        terminal.screen("port")
        terminal.send(b"65536" + ENTER)
        terminal.screen("65536")
        terminal.send(DOWN + ENTER)
        terminal.screen("65535")
        terminal.expect("first-host")
        # Accept the first endpoint using the real sudo password reader;
        # fail B so the form can be corrected without losing either address.
        (probe / "ssh").write_text(
            "#!/bin/sh\n"
            'while [ "$1" != "--" ]; do shift; done\n'
            'if [ "$2" != "root@first-host" ]; then exit 1; fi\n'
            'echo "VPN-ACCESS SUDO" >&2\n'
            'IFS= read -r password && [ "$password" = fixture ] || exit 1\n'
            'echo "VPN-ACCESS/2 READY"\n'
            'exec cat >/dev/null\n'
        )
        terminal.send(ENTER)
        terminal.screen("port")
        terminal.send(b"\x152222" + ENTER)
        terminal.screen("2222")
        terminal.send(DOWN + ENTER)
        terminal.expect("sudo (A")
        terminal.send(b"\x04")
        terminal.screen("cancelled")
        terminal.expect("first-host")
        terminal.send(END + UP + ENTER)
        terminal.expect("sudo (A")
        terminal.send(b"fixture" + ENTER)
        terminal.screen("failed")
        terminal.expect("first-host")
        terminal.send(ENTER)
        terminal.screen("second-host")
        terminal.send(ESC)
        terminal.screen("first-host")
        terminal.send(ESC)
        terminal.screen("Restore")
        terminal.send(END + ENTER)

    (probe / "ssh").write_text(f'#!/bin/sh\ntouch "{root}/ssh.called"\nexit 1\n')
    identity = "1" * 24
    hosts = {"a": "test-a", "b": "test-b", "profile_store": identity}
    (state / "hosts.json").write_text(json.dumps(hosts))
    pair = state / "containers" / identity
    guest = pair / "direct" / "guests" / hashlib.sha256(b"phone").hexdigest()
    guest.mkdir(parents=True)
    deployment = {
        "format": 2, "pair": "1234567890abcdef00",
        "a": {"v4": "192.0.2.10", "v6": "2001:db8::10", "tcp": 443, "udp": 1234},
        "b": {"v4": "192.0.2.20", "v6": "2001:db8::20", "tcp": 443, "udp": 1234},
        "relay_tcp": 8443, "relay_udp": 1236, "transit": 51873, "sni": "example.org",
    }
    (pair / "deployment.json").write_text(json.dumps(deployment))
    profile = "[Interface]\nAddress = 10.1.1.2\nPrivateKey = test\nDNS = 1.1.1.1\nMTU = 1280\n[Peer]\nPublicKey = fixture\nPresharedKey = fixture\nEndpoint = example.org:443\nAllowedIPs = 0.0.0.0/0\nPersistentKeepalive = 25\n"
    (guest / "VPN.conf").write_text(profile)
    owner = pair / "direct" / "profiles" / "A-AmneziaVPN.conf"
    owner.parent.mkdir()
    owner.write_text(profile)
    output = root / "export"
    with launch(binary, root, ["--output-dir", str(output)]) as terminal:
        terminal.screen("Devices")
        terminal.send(ENTER)
        terminal.screen("Export")
        terminal.send(ESC)
        terminal.screen("Devices")
        terminal.send(DOWN + ENTER)
        terminal.screen("QR")
        terminal.resize(200)
        terminal.send(ENTER)
        terminal.screen("Scan")
        terminal.expect("Scan.html")
        terminal.resize(48)
        terminal.send(ESC)
        terminal.screen("QR")
        terminal.send(DOWN + ENTER)
        terminal.screen("Destination")
        terminal.send(DOWN + ENTER)
        terminal.screen("Browse")
        terminal.send(ESC)
        terminal.screen("Destination")
        terminal.send(ESC)
        terminal.screen("instructions")
        assert not output.exists()
        terminal.send(ENTER)
        terminal.screen("Destination")
        terminal.send(ENTER)
        terminal.screen("folder")
        terminal.send(ENTER)
        terminal.screen("QR")
        assert Path((root / "opened-folder").read_text()) == output
        # A conflicting guide must leave the already exported configuration
        # and the recipient's existing file intact.
        guide = next(output.glob("*.txt"))
        assert "AmneziaVPN" in guide.read_text()
        guide.write_text("Existing instructions")
        terminal.resize(200)
        terminal.send(ENTER)
        terminal.screen("Destination")
        terminal.send(ENTER)
        terminal.screen("guide")
        terminal.expect("AmneziaVPN")
        terminal.send(ESC)
        terminal.screen("QR")
        terminal.send(ESC)
        terminal.screen("Devices")
        # A known name in an old backup is resolved by its directory identity.
        terminal.send(b"\t" + ENTER)
        terminal.screen("name")
        terminal.send(b"Phone" + ENTER)
        terminal.screen("existing")
        terminal.send(ENTER)
        terminal.screen("QR")
        terminal.send(ESC)
        terminal.screen("Devices")
        terminal.send(ESC)
    assert (guest / "Scan.html").is_file()
    assert any((root / f"{name}.called").exists() for name in ("open", "xdg-open"))
    assert not (root / "ssh.called").exists()
    assert next(output.glob("*.conf")).read_text() == profile
    assert guide.read_text() == "Existing instructions"

    check_backup_restore(binary, root, guest.relative_to(state), profile)
    (state / "language.json").write_text(json.dumps("ru"))
    with launch(binary, root) as terminal:
        terminal.screen("Устройства")
        terminal.send(DOWN + ENTER)
        terminal.screen("QR")
        terminal.send(ENTER)
        terminal.screen("Отсканируйте")
        terminal.send(ESC)
        terminal.screen("QR")
        terminal.send(ESC)
        terminal.screen("Устройства")
        terminal.send(ENTER)
        terminal.screen("QR")
        terminal.send(ESC)
        terminal.screen("Устройства")
        terminal.send(b"\t" + DOWN * 5 + ENTER)
        terminal.screen("Настройки")
        terminal.send(DOWN + ENTER)
        terminal.screen("Выбрать")
        terminal.send(ENTER)
        terminal.screen("Обзор")
        terminal.send(ESC)
        terminal.screen("Выбрать")
        terminal.send(ESC)
        terminal.screen("Настройки")
        terminal.send(ESC)
        terminal.screen("Устройства")
        terminal.send(END + ENTER)


def check_backup_restore(binary, root, guest, profile):
    backups = root / "backups"
    backups.mkdir()
    (root / "state" / "backup-folder.json").write_text(json.dumps(str(backups)))
    archive = backups / "VPNAccess.tvpn"
    with launch(binary, root) as terminal:
        terminal.screen("Devices")
        terminal.send(b"\t" + DOWN * 5 + ENTER)
        terminal.screen("Settings")
        terminal.send(ENTER)
        terminal.screen("Destination")
        terminal.send(ENTER)
        terminal.expect("Backup password")
        terminal.send(b"fixture-password" + ENTER)
        terminal.expect("Repeat password")
        terminal.send(b"fixture-password" + ENTER)
        terminal.screen("VPNAccess.tvpn", timeout=60)
        terminal.send(ESC)
        terminal.screen("Settings")
        terminal.send(ESC)
        terminal.screen("Devices")
        terminal.send(ESC)
    assert archive.read_bytes().startswith(b"TVPN-BACKUP")

    restored = root / "restored"
    restored.mkdir(mode=0o700)
    (restored / "backup-folder.json").write_text(json.dumps(str(backups)))
    invalid = backups / "invalid.tvpn"
    invalid.write_text("invalid")
    with launch(binary, root, state=restored) as terminal:
        terminal.screen("Restore")
        terminal.send(DOWN + ENTER)
        terminal.screen("Choose")
        terminal.send(ENTER)
        terminal.screen("Browse")
        terminal.send(ESC)
        terminal.screen("Choose")
        terminal.send(DOWN + ENTER)
        terminal.screen("Restore")
        terminal.send(os.fsencode(invalid) + ENTER)
        terminal.screen("encrypted")
        terminal.send(ENTER)
        terminal.screen("invalid.tvpn")
        terminal.send(b"\x15" + os.fsencode(archive) + ENTER)
        terminal.screen("VPNAccess.tvpn")
        terminal.send(ENTER)
        terminal.expect("Backup password")
        terminal.send(b"fixture-password" + ENTER)
        terminal.screen("restored", timeout=60)
        terminal.send(ESC)
        terminal.screen("Devices")
        terminal.send(DOWN + ENTER)
        terminal.screen("QR")
        terminal.send(ESC)
        terminal.screen("Devices")
        terminal.send(ESC)
    assert (restored / guest / "VPN.conf").read_text() == profile
    assert not (root / "ssh.called").exists()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        launcher = root / "vpn"
        shutil.copy2(Path(__file__).resolve().parents[3] / "vpn", launcher)
        (root / "VPNAccess").symlink_to(Path(sys.argv[1]).resolve())
        run(str(launcher), root)
