"""Package one native desktop binary with its verified Linux/amd64 server image."""

import argparse
import gzip
import os
import shutil
import stat
import tarfile
import zipfile
from contextlib import ExitStack
from pathlib import Path

from archive_output import sha256, staged_archive, stream_sha256

ROOT = Path(__file__).resolve().parents[1]
IMAGE = "VPN-Node-linux-x64.tar.gz"
PLATFORMS = tuple(
    f"{system}-{arch}" for system in ("Linux", "macOS", "Windows") for arch in ("x64", "arm64")
)


def archive_name(platform):
    extension = ".zip" if platform.startswith("Windows-") else ".tar.gz"
    return f"VPNAccess-{platform}{extension}"


def write_zip(archive, prefix, files):
    with zipfile.ZipFile(archive, "w") as packed:
        for src, name, mode in files:
            info = zipfile.ZipInfo(prefix + name)
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | mode) << 16
            info.compress_type = zipfile.ZIP_STORED if name == IMAGE else zipfile.ZIP_DEFLATED
            info.file_size = os.fstat(src.fileno()).st_size
            with packed.open(info, "w") as dest:
                shutil.copyfileobj(src, dest)


def write_tar(archive, prefix, files):
    with (
        archive.open("wb") as file,
        gzip.GzipFile(filename="", fileobj=file, mode="wb", mtime=0, compresslevel=1) as compressed,
        tarfile.open(fileobj=compressed, mode="w|") as packed,
    ):
        for src, name, mode in files:
            info = tarfile.TarInfo(prefix + name)
            info.mode = mode
            info.size = os.fstat(src.fileno()).st_size
            packed.addfile(info, src)


def bundle(platform, source, output):
    binary = "VPNAccess.exe" if platform.startswith("Windows-") else "VPNAccess"
    target = output / archive_name(platform)
    with ExitStack() as inputs:
        def open_input(path):
            return inputs.enter_context(path.open("rb"))

        # Pack the exact image and checksum we verified, even if a new image replaces them.
        image = open_input(source / IMAGE)
        sidecar = open_input(source / (IMAGE + ".sha256"))
        if sidecar.read().decode("ascii").split() != [stream_sha256(image), IMAGE]:
            raise ValueError("Server image checksum mismatch")
        image.seek(0)
        sidecar.seek(0)
        files = [
            (open_input(source / binary), binary, 0o755),
            (image, IMAGE, 0o644),
            (sidecar, IMAGE + ".sha256", 0o644),
        ]
        if platform.startswith("macOS-"):
            files.append((open_input(ROOT / "vpn"), "Open VPN Access.command", 0o755))
        writer = write_zip if target.suffix == ".zip" else write_tar
        with staged_archive(target) as archive:
            writer(archive, f"VPNAccess-{platform}/", files)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=PLATFORMS)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    bundle(args.platform, args.input, args.output)
