"""Use the bundled libraries, or install the locked wheels in private local state."""

import hashlib
import importlib
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from controller import local_lock, make_private_subdir
from i18n import tr


def library(name, root):
    if getattr(sys, "frozen", False):
        return importlib.import_module(name)
    lock = Path(__file__).resolve().parents[1] / "packaging/runtime.txt"
    fingerprint = hashlib.sha256(lock.read_bytes()).hexdigest()[:12]
    tag = sys.implementation.cache_tag + "-" + fingerprint
    store = root / "runtime"
    make_private_subdir(store)
    target = store / tag
    with local_lock(store / ".install.lock"):
        if not target.exists():
            print(tr("Preparing QR and encrypted backup support on this computer…"), flush=True)
            with tempfile.TemporaryDirectory(dir=store) as temp:
                staging = Path(temp) / "packages"
                subprocess.run(
                    [
                        sys.executable,
                        "-m",
                        "pip",
                        "--isolated",
                        "--disable-pip-version-check",
                        "install",
                        "--no-input",
                        "--quiet",
                        "--index-url",
                        "https://pypi.org/simple",
                        "--only-binary=:all:",
                        "--require-hashes",
                        "--target",
                        str(staging),
                        "-r",
                        str(lock),
                    ],
                    check=True,
                )
                os.replace(staging, target)
    if str(target) not in sys.path:
        sys.path.insert(0, str(target))
    return importlib.import_module(name)
