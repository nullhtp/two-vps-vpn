"""Build the Linux/amd64 runtime from locked Rust/Go inputs and checksum-pinned releases.

Run on a Linux amd64 builder with Cargo, Python, curl and Docker. Build tools stay on
the builder. The small Docker context contains only four native executables.
"""

import argparse
import gzip
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))
from archive_output import sha256, staged_archive


def fetch(folder, url, digest):
    target = folder / url.rsplit("/", 1)[-1]
    subprocess.run(
        [
            "curl",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "-fLsS",
            "--retry",
            "3",
            "-o",
            str(target),
            url,
        ],
        check=True,
    )
    if sha256(target) != digest:
        raise ValueError("Upstream checksum mismatch for " + target.name)
    return target


def member(archive, name, target):
    with (
        zipfile.ZipFile(archive) as packed,
        packed.open(name) as src,
        target.open("wb") as out,
    ):
        shutil.copyfileobj(src, out)
    target.chmod(0o755)


def build_node(destination):
    build = subprocess.run(
        [
            "cargo", "build", "--locked", "--release",
            "--target", "x86_64-unknown-linux-musl", "-p", "vpn-node",
            "--bin", "vpn-node", "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    )
    for line in build.stdout.splitlines():
        event = json.loads(line)
        if (
            event["reason"] == "compiler-artifact"
            and event["target"]["name"] == "vpn-node"
            and event["executable"]
        ):
            shutil.copy2(event["executable"], destination)
            return
    raise RuntimeError("Cargo did not report the vpn-node executable")


def save_image(image, target):
    with (
        staged_archive(target) as archive,
        subprocess.Popen(
            ["docker", "image", "save", "--platform", "linux/amd64", image],
            stdout=subprocess.PIPE,
        ) as child,
        child.stdout as stream,
        archive.open("wb") as file,
        gzip.GzipFile(filename="", fileobj=file, mode="wb", compresslevel=4, mtime=0) as compressed,
    ):
        archive.chmod(0o600)
        shutil.copyfileobj(stream, compressed)
        if child.wait():
            raise RuntimeError("docker image save failed")
    print(target.with_name(target.name + ".sha256").read_text(encoding="utf-8"), end="")


def workspace_version():
    import tomllib

    with (ROOT / "Cargo.toml").open("rb") as manifest:
        return tomllib.load(manifest)["workspace"]["package"]["version"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        help="also save a compressed OCI-compatible Docker archive",
    )
    args = parser.parse_args()
    image = "vpn-access-node:" + workspace_version()
    versions = json.loads((ROOT / "containers/versions.json").read_text())
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        ctx = work / "context"
        binaries = ctx / "bin"
        binaries.mkdir(parents=True)
        build_node(binaries / "vpn-node")
        name = "Xray-linux-64.zip"
        archive = fetch(
            work,
            f"https://github.com/XTLS/Xray-core/releases/download/{versions['xray']['version']}/{name}",
            versions["xray"]["linux_amd64_sha256"],
        )
        member(archive, "xray", binaries / "xray")
        tools = versions["awg_tools"]
        member(
            fetch(work, tools["url"], tools["sha256"]),
            "ubuntu-22.04-amneziawg-tools/awg",
            binaries / "awg",
        )
        sdk = versions["go"]["version"] + ".linux-amd64.tar.gz"
        with tarfile.open(
            fetch(work, "https://go.dev/dl/" + sdk, versions["go"]["linux_amd64_sha256"])
        ) as archive:
            archive.extractall(work, filter="data")
        subprocess.run(
            [
                work / "go/bin/go",
                "build",
                "-mod=readonly",
                "-trimpath",
                "-ldflags=-s -w",
                "-o",
                binaries / "amneziawg-go",
                "github.com/amnezia-vpn/amneziawg-go/v3",
            ],
            cwd=ROOT / "containers/amneziawg",
            env={
                **os.environ,
                "GOTOOLCHAIN": "local",
                "GOWORK": "off",
                "GOOS": "linux",
                "GOARCH": "amd64",
                "CGO_ENABLED": "0",
                "GOSUMDB": "sum.golang.org",
            },
            check=True,
        )
        subprocess.run(
            [
                "docker",
                "build",
                "--provenance=false",
                "--platform",
                "linux/amd64",
                "-t",
                image,
                "-f",
                ROOT / "containers/Dockerfile",
                ctx,
            ],
            check=True,
        )
        if args.output:
            save_image(image, args.output)


if __name__ == "__main__":
    main()
