"""Package one native desktop binary with its verified Linux/amd64 server image."""

import argparse
import gzip
import hashlib
import shutil
import stat
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
IMAGE = "VPN-Node-linux-x64.tar.gz"
PLATFORMS = tuple(
    f"{system}-{arch}" for system in ("Linux", "macOS", "Windows") for arch in ("x64", "arm64")
)


def archive_name(platform):
    extension = ".zip" if platform.startswith("Windows-") else ".tar.gz"
    return f"VPNAccess-{platform}{extension}"


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as file:
        while chunk := file.read(1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def bundle(platform, source, output):
    binary = "VPNAccess.exe" if platform.startswith("Windows-") else "VPNAccess"
    sidecar = source / (IMAGE + ".sha256")
    if sidecar.read_text("ascii").split() != [sha256(source / IMAGE), IMAGE]:
        raise ValueError("Server image checksum mismatch")
    files = [
        (source / binary, binary, 0o755),
        (source / IMAGE, IMAGE, 0o644),
        (sidecar, sidecar.name, 0o644),
    ]
    if platform.startswith("macOS-"):
        files.append((ROOT / "vpn", "Open VPN Access.command", 0o755))
    output.mkdir(parents=True, exist_ok=True)
    archive = output / archive_name(platform)
    prefix = f"VPNAccess-{platform}/"
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive, "w") as packed:
            for path, name, mode in files:
                info = zipfile.ZipInfo(prefix + name)
                info.create_system = 3
                info.external_attr = (stat.S_IFREG | mode) << 16
                info.compress_type = zipfile.ZIP_STORED if name == IMAGE else zipfile.ZIP_DEFLATED
                with path.open("rb") as src, packed.open(info, "w") as dest:
                    shutil.copyfileobj(src, dest)
    else:
        with (
            archive.open("wb") as file,
            gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0, compresslevel=1) as compressed,
            tarfile.open(fileobj=compressed, mode="w|") as packed,
        ):
            for path, name, mode in files:
                info = tarfile.TarInfo(prefix + name)
                info.mode = mode
                info.size = path.stat().st_size
                with path.open("rb") as src:
                    packed.addfile(info, src)
    digest = sha256(archive)
    archive.with_name(archive.name + ".sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=PLATFORMS)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    bundle(args.platform, args.input, args.output)
