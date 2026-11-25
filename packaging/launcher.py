"""Native console entry point; a double click opens the access manager."""

import os
import shutil
import subprocess
import sys

from cli import entry

if sys.platform == "win32":
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        if not stream.isatty():
            stream.reconfigure(encoding="utf-8")

if sys.argv[1:] == ["--self-test"]:
    import segno
    from assets import ROOT
    from cryptography.hazmat.primitives.ciphers.aead import AESGCM
    from cryptography.hazmat.primitives.kdf.scrypt import Scrypt
    from guest_qr import chunks
    from portable import MAGIC

    key = Scrypt(salt=bytes(16), length=32, n=16384, r=8, p=1).derive(b"build self test")
    aes = AESGCM(key)
    assert aes.decrypt(bytes(12), aes.encrypt(bytes(12), b"ok", MAGIC), MAGIC) == b"ok"
    assert segno.make(chunks(b"sample")[0]).png_data_uri().startswith("data:image/png;")
    assert all(
        (ROOT / path).is_file()
        for path in ("versions.json", "probe/go.sum", "scripts/node.py", "templates/B.nft")
    )
    print("VPN Access: console, QR, encrypted backups and installer resources ready.")
    sys.exit(0)
if len(sys.argv) == 1:
    if (
        sys.platform.startswith("linux")
        and not sys.stdin.isatty()
        and (os.getenv("DISPLAY") or os.getenv("WAYLAND_DISPLAY"))
    ):
        for name, flag in (
            ("x-terminal-emulator", "-e"),
            ("gnome-terminal", "--"),
            ("konsole", "-e"),
            ("xterm", "-e"),
        ):
            terminal = shutil.which(name)
            if terminal:
                sys.exit(subprocess.call([terminal, flag, sys.executable, "access"]))
    sys.argv.append("access")
entry()
