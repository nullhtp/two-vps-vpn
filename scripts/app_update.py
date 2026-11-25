"""Install verified native releases alongside the original launcher and keep a rollback slot."""

import hashlib
import io
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

from app_release import platform_label, verify_manifest, version_number
from app_version import VERSION
from controller import local_lock, make_private_subdir, prepare_state, state_directory
from i18n import configure, tr
from profiles import private

BINARY_LIMIT = 256 * 1024 * 1024


def checksum(file):
    digest = hashlib.sha256()
    with file.open("rb") as src:
        for chunk in iter(lambda: src.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def child_env():
    env = dict(os.environ, PYINSTALLER_RESET_ENVIRONMENT="1")
    if getattr(sys, "frozen", False) and sys.platform.startswith("linux"):
        if "LD_LIBRARY_PATH_ORIG" in env:
            env["LD_LIBRARY_PATH"] = env["LD_LIBRARY_PATH_ORIG"]
        else:
            env.pop("LD_LIBRARY_PATH", None)
    return env


def unpack(archive, destination, label):
    directory = "VPN-Access-" + label
    exe = "VPNAccess.exe" if label.startswith("Windows-") else "VPNAccess"
    expected = directory + "/" + exe
    allowed = {expected: BINARY_LIMIT}
    if label.startswith("macOS-"):
        allowed[directory + "/Open VPN Access.command"] = 8192
    seen = set()

    def process(name, size, regular, isdir, reader):
        if isdir and name.rstrip("/") == directory:
            return
        if name not in allowed or name in seen or not regular or not 0 < size <= allowed[name]:
            raise ValueError(tr("The archive contains unexpected files or links."))
        seen.add(name)
        if name == expected:
            with reader() as src, destination.open("xb") as out:
                shutil.copyfileobj(src, out)
            if destination.stat().st_size != size:
                raise ValueError(tr("The extracted program has an unexpected size."))

    if label.startswith("Windows-"):
        with zipfile.ZipFile(archive) as bundle:
            for item in bundle.infolist():
                mode = stat.S_IFMT(item.external_attr >> 16)
                process(
                    item.filename,
                    item.file_size,
                    mode in (0, stat.S_IFREG),
                    item.is_dir(),
                    lambda item=item: bundle.open(item),
                )
    else:
        with tarfile.open(archive, "r:gz") as bundle:
            for item in bundle:
                process(
                    item.name,
                    item.size,
                    item.isfile(),
                    item.isdir(),
                    lambda item=item: bundle.extractfile(item),
                )
    if expected not in seen:
        raise ValueError(tr("The downloaded archive has no VPN Access program."))
    destination.chmod(0o700)


class AppUpdates:
    def __init__(self, root, base=VERSION):
        version_number(base)
        self.base, self.label, self.root = base, platform_label(), root
        self.folder = root / "app-updates" / self.label / base
        self.pointer = self.folder / "selection.json"
        self.exe = "VPNAccess.exe" if self.label.startswith("Windows-") else "VPNAccess"

    def state(self):
        if not self.pointer.exists():
            return {"active": None}
        state = json.loads(self.pointer.read_text(encoding="utf-8"))
        if (
            not isinstance(state, dict)
            or "active" not in state
            or set(state) - {"active", "previous"}
        ):
            raise ValueError(tr("The saved application selection is invalid."))
        for ref in state.values():
            if ref is not None:
                if not isinstance(ref, dict) or set(ref) != {"version", "sha256"}:
                    raise ValueError(tr("Invalid saved app version."))
                version_number(ref["version"])
                if not isinstance(ref["sha256"], str) or not re.fullmatch(
                    "[0-9a-f]{64}", ref["sha256"]
                ):
                    raise ValueError(tr("The saved program digest is invalid."))
        return state

    def binary(self, ref):
        return self.folder / "builds" / ref["sha256"] / self.exe

    def checked(self, ref):
        path = self.binary(ref)
        if path.is_symlink() or not path.is_file() or checksum(path) != ref["sha256"]:
            raise ValueError(tr("The selected VPN Access program is missing or damaged."))
        return path

    def apply(self, github, reviewed, running=VERSION):
        if reviewed.label != self.label or version_number(reviewed.version) <= version_number(
            running
        ):
            raise ValueError(tr("Choose a newer stable release for this computer."))
        make_private_subdir(self.folder)
        with local_lock(self.folder / ".lock"):
            state = self.state()
            active = state["active"]
            current = active["version"] if active else self.base
            if current != running:
                raise ValueError(tr("An update is already selected. Close and reopen VPN Access."))
            if github.latest(self.label) != reviewed:
                raise ValueError(tr("The release changed. Check for updates again before installing."))
            with tempfile.TemporaryDirectory(dir=self.folder) as tmp:
                temp = Path(tmp)
                manifest = io.BytesIO()
                github.download(reviewed.sums, manifest)
                verify_manifest(manifest.getvalue(), reviewed)
                archive = temp / reviewed.filename
                with archive.open("xb") as file:
                    github.download(reviewed.archive, file)
                program = temp / self.exe
                try:
                    unpack(archive, program, self.label)
                except (tarfile.TarError, zipfile.BadZipFile, EOFError) as exc:
                    raise ValueError(tr("The downloaded release archive could not be opened.")) from exc
                env = child_env()
                for flag in ("--app-version", "--self-test"):
                    result = subprocess.run(
                        [str(program), flag],
                        cwd=temp,
                        env=env,
                        capture_output=True,
                        timeout=90,
                        check=False,
                    )
                    if (
                        result.returncode
                        or flag == "--app-version"
                        and result.stdout.decode().strip() != reviewed.version
                    ):
                        raise ValueError(
                            tr("The downloaded program failed its version or startup check.")
                        )
                ref = {"version": reviewed.version, "sha256": checksum(program)}
                target = self.binary(ref)
                make_private_subdir(target.parent)
                if target.exists():
                    self.checked(ref)
                else:
                    os.replace(program, target)
                private(self.pointer, json.dumps({"active": ref, "previous": active}))
        return reviewed.version

    def rollback(self, reviewed=None):
        make_private_subdir(self.folder)
        with local_lock(self.folder / ".lock"):
            state = self.state()
            if reviewed is not None and state != reviewed:
                raise ValueError(tr("The selected version has changed. Review the rollback again."))
            if "previous" not in state:
                raise ValueError(tr("There is no previous app version to restore."))
            ref = state["previous"]
            if ref:
                self.checked(ref)
            private(self.pointer, json.dumps({"active": ref}))
            return ref["version"] if ref else self.base


def managed_root(argv):
    root = state_directory()
    for i, arg in enumerate(argv):
        if arg == "--state-dir" and i + 1 < len(argv):
            root = Path(argv[i + 1])
        elif arg.startswith("--state-dir="):
            root = Path(arg.split("=", 1)[1])
    return root.expanduser().resolve()


def base_version():
    return (
        os.environ.get("TVPN_LAUNCHER_VERSION", VERSION)
        if os.environ.get("TVPN_MANAGED_CHILD") == "1"
        else VERSION
    )


def launch(entry):
    argv = sys.argv[1:]
    if argv == ["--app-version"]:
        print(VERSION)
        return
    configure(managed_root(argv))
    options = argv[: argv.index("--")] if "--" in argv else argv
    try:
        try:
            manager = AppUpdates(managed_root(argv), base_version())
        except ValueError:
            if "--rollback-app" in options:
                raise
            return entry()
        if "--rollback-app" in options and "--help" not in options and "-h" not in options:
            prepare_state(manager.root)
            print(tr("Restored VPN Access ") + manager.rollback() + tr(". Reopen your usual launcher."))
            return
        if os.environ.get("TVPN_MANAGED_CHILD") != "1" and manager.pointer.is_file():
            prepare_state(manager.root)
            try:
                selected = manager.state()["active"]
                if selected:
                    program = manager.checked(selected)
            except (ValueError, KeyError, OSError, TypeError):
                print(
                    tr("The saved update could not start. Using the original launcher. Open Update VPN Access to restore the previous version."),
                    file=sys.stderr,
                )
            else:
                if selected:
                    env = dict(child_env(), TVPN_MANAGED_CHILD="1", TVPN_LAUNCHER_VERSION=VERSION)
                    sys.exit(subprocess.call([str(program), *(argv or ["install"])], env=env))
        if "--version" in options:
            print(VERSION)
            return
    except (ValueError, OSError) as exc:
        print(str(exc), file=sys.stderr)
        raise SystemExit(1)
    entry()
