"""Fetch pinned releases and build the official AmneziaWG module on the controller."""

import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSIONS = json.loads((ROOT / "versions.json").read_text())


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
        raise RuntimeError("Не совпала SHA-256 для " + path.name)


def zip_binary(temp, url, expected, member, out):
    archive = temp / "release.zip"
    download(archive, url, expected)
    with zipfile.ZipFile(archive) as package, package.open(member) as src, out.open("wb") as dest:
        shutil.copyfileobj(src, dest)
    out.chmod(0o700)


def go_sdk(temp, target_os, arch):
    filename = f"{VERSIONS['go_version']}.{target_os}-{arch}.tar.gz"
    archive = temp / filename
    download(archive, "https://dl.google.com/go/" + filename, VERSIONS["go"][filename])
    with tarfile.open(archive) as package:
        for item in package:
            path = Path(item.name)
            if path.is_absolute() or not path.parts or path.parts[0] != "go" or ".." in path.parts:
                raise ValueError("Некорректный путь в архиве Go")
            dest = temp / path
            if item.isdir():
                dest.mkdir(parents=True, exist_ok=True)
            elif item.isfile():
                dest.parent.mkdir(parents=True, exist_ok=True)
                with package.extractfile(item) as src, dest.open("wb") as out:
                    shutil.copyfileobj(src, out)
                dest.chmod(item.mode & 0o755)
            else:
                raise ValueError("Неожиданный тип файла в архиве Go")
    return temp / "go/bin/go"


def ensure(cache):
    machine = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "amd64", "AMD64": "amd64"}.get(
        platform.machine()
    )
    system = platform.system().lower()
    if system not in ("darwin", "linux") or machine is None:
        raise RuntimeError("Для запуска нужен macOS или Linux на arm64/x86_64")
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
    expected_names = {"awg", "amneziawg-go", "xray", "xray-local", "probe"}
    with (cache / ".build.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        marker = folder / "manifest.json"
        if marker.is_file():
            hashes = json.loads(marker.read_text())
            if set(hashes) == expected_names and all(
                (folder / n).is_file() and digest(folder / n) == h for n, h in hashes.items()
            ):
                return folder
            raise RuntimeError(
                f"Повреждён кэш программ. Удалите каталог {folder} и повторите команду."
            )
        print(
            "Загружаю официальные выпуски и собираю AmneziaWG. Первый запуск занимает несколько минут.",
            flush=True,
        )
        with tempfile.TemporaryDirectory(dir=cache) as scratch:
            temp = Path(scratch)
            out = temp / "ready"
            out.mkdir()
            local_name = ("Xray-macos-" if system == "darwin" else "Xray-linux-") + (
                "arm64-v8a.zip" if machine == "arm64" else "64.zip"
            )
            release = (
                "https://github.com/XTLS/Xray-core/releases/download/"
                + VERSIONS["xray_version"]
                + "/"
            )
            for name, output in (("Xray-linux-64.zip", "xray"), (local_name, "xray-local")):
                zip_binary(temp, release + name, VERSIONS["xray"][name], "xray", out / output)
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
                    (".", "probe", system, machine),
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
            out.rename(folder)
    return folder
