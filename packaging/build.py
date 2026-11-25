"""Build and smoke-test a native console application on the target OS."""

import hashlib
import os
import platform
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from app_version import VERSION

if os.environ.get("GITHUB_REF_TYPE") == "tag" and os.environ.get("GITHUB_REF_NAME") != VERSION:
    raise ValueError("The embedded application version must match the release tag.")
system = platform.system()
arch = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "x64", "amd64": "x64"}[
    platform.machine().lower()
]
label = {"Windows": "Windows", "Darwin": "macOS", "Linux": "Linux"}[system] + "-" + arch
out = ROOT / "artifacts"
out.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory() as tmp:
    temp = Path(tmp)
    assets = [
        ("--add-data", str(ROOT / path) + ":" + target)
        for path, target in (
            ("scripts/*.py", "scripts"),
            ("templates", "templates"),
            ("probe", "probe"),
            ("versions.json", "."),
        )
    ]
    args = [item for group in assets for item in group]
    subprocess.run(
        [
            sys.executable,
            "-m",
            "PyInstaller",
            "--clean",
            "--noconfirm",
            "--onefile",
            "--console",
            "--name",
            "VPNAccess",
            "--paths",
            str(ROOT / "scripts"),
            "--collect-all",
            "segno",
            "--hidden-import",
            "Cryptodome.Cipher._mode_gcm",
            "--distpath",
            str(temp / "dist"),
            "--workpath",
            str(temp / "build"),
            "--specpath",
            str(temp),
            *args,
            str(ROOT / "packaging/launcher.py"),
        ],
        check=True,
        env={**os.environ, "PYINSTALLER_CONFIG_DIR": str(temp / "cache")},
    )
    exe = temp / "dist" / ("VPNAccess.exe" if system == "Windows" else "VPNAccess")
    subprocess.run([str(exe), "--self-test"], check=True, cwd=temp)
    subprocess.run([str(exe), "--help"], check=True, cwd=temp, stdout=subprocess.DEVNULL)
    name = "VPN-Access-" + label
    if system == "Windows":
        archive = out / (name + ".zip")
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            z.write(exe, name + "/" + exe.name)
    else:
        archive = out / (name + ".tar.gz")
        with tarfile.open(archive, "w:gz") as t:
            t.add(exe, name + "/" + exe.name)
            if system == "Darwin":
                launcher = temp / "Open VPN Access.command"
                launcher.write_text(
                    '#!/bin/sh\ncd "$(dirname "$0")" || exit 1\nexec ./VPNAccess access\n'
                )
                launcher.chmod(0o755)
                t.add(launcher, name + "/" + launcher.name)
    subprocess.run(
        [sys.executable, "-B", str(ROOT / "tests/native_update.py"), str(archive)], check=True
    )
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    (out / (archive.name + ".sha256")).write_text(f"{digest}  {archive.name}\n", encoding="ascii")
