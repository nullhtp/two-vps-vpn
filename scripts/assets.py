"""Fetch pinned releases and build the official AmneziaWG module on the controller."""

import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

from controller import local_lock
from i18n import tr

ROOT = Path(sys._MEIPASS) if getattr(sys, "frozen", False) else Path(__file__).resolve().parents[1]
VERSIONS = json.loads((ROOT / "versions.json").read_text())


def local_binary(folder, name):
    return folder / (name + (".exe" if os.name == "nt" else ""))


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def download(path, url, expected):
    subprocess.run(
        [
            "curl",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "-fsSL",
            "--retry",
            "3",
            "--connect-timeout",
            "12",
            "--max-time",
            "240",
            "-o",
            str(path),
            url,
        ],
        check=True,
    )
    if digest(path) != expected:
        raise RuntimeError(tr("The download failed its integrity check. Download again: ") + path.name)


def zip_binary(temp, url, expected, member, out):
    archive = temp / "release.zip"
    download(archive, url, expected)
    with zipfile.ZipFile(archive) as package, package.open(member) as src, out.open("wb") as dest:
        shutil.copyfileobj(src, dest)
    out.chmod(0o700)


def go_sdk(temp, target_os, arch):
    extension = "zip" if target_os == "windows" else "tar.gz"
    filename = f"{VERSIONS['go_version']}.{target_os}-{arch}.{extension}"
    archive = temp / filename
    download(archive, "https://dl.google.com/go/" + filename, VERSIONS["go"][filename])
    if target_os == "windows":
        with zipfile.ZipFile(archive) as package:
            for member in package.namelist():
                if not member.startswith("go/") or ".." in Path(member).parts or "\\" in member:
                    raise ValueError(tr("Unexpected path in the Go archive."))
            package.extractall(temp)
        return temp / "go/bin/go.exe"
    with tarfile.open(archive) as package:
        for item in package:
            path = Path(item.name)
            if path.is_absolute() or not path.parts or path.parts[0] != "go" or ".." in path.parts:
                raise ValueError(tr("Unexpected path in the Go archive."))
            dest = temp / path
            if item.isdir():
                dest.mkdir(parents=True, exist_ok=True)
            elif item.isfile():
                dest.parent.mkdir(parents=True, exist_ok=True)
                with package.extractfile(item) as src, dest.open("wb") as out:
                    shutil.copyfileobj(src, out)
                dest.chmod(item.mode & 0o755)
            else:
                raise ValueError(tr("Unexpected file type in the Go archive."))
    return temp / "go/bin/go"


def ensure(cache):
    machine = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "amd64", "amd64": "amd64"}.get(
        platform.machine().lower()
    )
    system = platform.system().lower()
    if system not in ("darwin", "linux", "windows") or machine is None:
        raise RuntimeError(tr("Use a 64-bit Mac, Windows or Linux computer (Intel/AMD or ARM)."))
    fingerprint = hashlib.sha256((system + machine).encode())
    for src in [
        ROOT / "versions.json",
        ROOT / "scripts/assets.py",
        *sorted((ROOT / "probe").glob("*")),
    ]:
        if src.is_file():
            fingerprint.update(src.read_bytes())
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    folder = cache / fingerprint.hexdigest()[:20]
    expected_names = {
        "awg",
        "amneziawg-go",
        "xray",
        local_binary(folder, "xray-local").name,
        local_binary(folder, "probe").name,
    }
    with local_lock(cache / ".build.lock"):
        marker = folder / "manifest.json"
        if marker.is_file():
            try:
                hashes = json.loads(marker.read_text())
                if (
                    isinstance(hashes, dict)
                    and set(hashes) == expected_names
                    and all(
                        (folder / n).is_file() and digest(folder / n) == h
                        for n, h in hashes.items()
                    )
                ):
                    return folder
            except (ValueError, OSError):
                pass
            print(tr("Refreshing the local software cache after an integrity check."), flush=True)
        print(
            tr("Downloading verified software and preparing the VPN. The first run takes a few minutes."),
            flush=True,
        )
        with tempfile.TemporaryDirectory(dir=cache) as scratch:
            temp = Path(scratch)
            out = temp / "ready"
            out.mkdir()
            local_name = (
                "Xray-"
                + {"darwin": "macos", "linux": "linux", "windows": "windows"}[system]
                + "-"
                + ("arm64-v8a.zip" if machine == "arm64" else "64.zip")
            )
            release = (
                "https://github.com/XTLS/Xray-core/releases/download/"
                + VERSIONS["xray_version"]
                + "/"
            )
            zip_binary(
                temp,
                release + "Xray-linux-64.zip",
                VERSIONS["xray"]["Xray-linux-64.zip"],
                "xray",
                out / "xray",
            )
            zip_binary(
                temp,
                release + local_name,
                VERSIONS["xray"][local_name],
                "xray.exe" if system == "windows" else "xray",
                local_binary(out, "xray-local"),
            )
            tool = VERSIONS["awg_tools"]
            zip_binary(
                temp, tool["url"], tool["sha256"], "ubuntu-22.04-amneziawg-tools/awg", out / "awg"
            )
            go = go_sdk(temp, system, machine)
            env = dict(
                os.environ,
                GOTOOLCHAIN="local",
                GOWORK="off",
                GOENV="off",
                GOFLAGS="",
                CGO_ENABLED="0",
                GOPATH=str(temp / "gopath"),
                GOCACHE=str(temp / "gocache"),
                GOPROXY="https://proxy.golang.org",
                GOSUMDB="sum.golang.org",
                GOPRIVATE="",
                GONOSUMDB="",
                GONOPROXY="",
                GOMAXPROCS="4",
            )
            try:
                for pkg, name, goos, goarch in (
                    ("github.com/amnezia-vpn/amneziawg-go/v3", "amneziawg-go", "linux", "amd64"),
                    (".", local_binary(out, "probe").name, system, machine),
                ):
                    subprocess.run(
                        [
                            str(go),
                            "build",
                            "-mod=readonly",
                            "-trimpath",
                            "-ldflags=-s -w",
                            "-o",
                            str(out / name),
                            pkg,
                        ],
                        cwd=ROOT / "probe",
                        env=dict(env, GOOS=goos, GOARCH=goarch),
                        check=True,
                    )
            finally:
                subprocess.run([str(go), "clean", "-modcache"], cwd=temp, env=env, check=False)
            (out / "manifest.json").write_text(
                json.dumps({name: digest(out / name) for name in expected_names}, indent=2)
            )
            previous = temp / "previous"
            if folder.exists():
                folder.rename(previous)
            try:
                out.rename(folder)
            except OSError:
                if previous.exists():
                    previous.rename(folder)
                raise
    return folder
