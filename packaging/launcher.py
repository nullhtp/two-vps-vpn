"""Native console entry point; a double click opens the access manager."""

import os
import shutil
import subprocess
import sys

from cli import entry
from app_update import launch

if sys.platform == "win32":
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        if not stream.isatty():
            stream.reconfigure(encoding="utf-8")

if sys.argv[1:] == ["--self-test"]:
    import segno
    from assets import ROOT
    from guest_qr import chunks
    from portable import MAGIC, cipher
    from profiles import client_tls_context

    if sys.platform == "darwin":
        assert client_tls_context().cert_store_stats()["x509_ca"] > 0, (
            "macOS trust roots unavailable"
        )

    header = MAGIC + bytes(28)
    aes = cipher(ROOT, "build self test", header)
    data, tag = aes.encrypt_and_digest(b"ok")
    assert cipher(ROOT, "build self test", header).decrypt_and_verify(data, tag) == b"ok"
    assert segno.make(chunks(b"sample")[0]).png_data_uri().startswith("data:image/png;")
    assert all(
        (ROOT / path).is_file()
        for path in (
            "versions.json", "probe/go.sum", "scripts/node.py", "templates/B.nft",
            "scripts/entry_node.py", "scripts/entry_net.py", "scripts/entry_probe.py",
            "templates/entry-A.nft", "templates/entry-B.nft",
        )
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
launch(entry)
