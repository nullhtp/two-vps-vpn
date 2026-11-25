"""Build the Linux/amd64 runtime from locked Rust/Go inputs and checksum-pinned releases.

Run on a Linux amd64 builder with Cargo, Python, curl and Docker. Build tools stay on
the builder. The small Docker context contains only four native executables.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VERSIONS = json.loads((ROOT / "containers/versions.json").read_text())
with (ROOT / "Cargo.toml").open("rb") as manifest:
    VERSION = tomllib.load(manifest)["workspace"]["package"]["version"]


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
    if hashlib.sha256(target.read_bytes()).hexdigest() != digest:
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


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--output",
        type=Path,
        help="also save a compressed OCI-compatible Docker archive",
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        ctx = work / "context"
        binaries = ctx / "bin"
        binaries.mkdir(parents=True)
        target = "x86_64-unknown-linux-musl"
        subprocess.run(
            [
                "cargo",
                "build",
                "--locked",
                "--release",
                "--target",
                target,
                "-p",
                "vpn-node",
            ],
            cwd=ROOT,
            check=True,
        )
        shutil.copy2(
            ROOT / "target" / target / "release/vpn-node", binaries / "vpn-node"
        )
        name = "Xray-linux-64.zip"
        archive = fetch(
            work,
            f"https://github.com/XTLS/Xray-core/releases/download/{VERSIONS['xray']['version']}/{name}",
            VERSIONS["xray"]["linux_amd64_sha256"],
        )
        member(archive, "xray", binaries / "xray")
        tools = VERSIONS["awg_tools"]
        member(
            fetch(work, tools["url"], tools["sha256"]),
            "ubuntu-22.04-amneziawg-tools/awg",
            binaries / "awg",
        )
        sdk = VERSIONS["go"]["version"] + ".linux-amd64.tar.gz"
        with tarfile.open(
            fetch(work, "https://go.dev/dl/" + sdk, VERSIONS["go"]["linux_amd64_sha256"])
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
        image = "vpn-access-node:" + VERSION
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
            import gzip

            with tempfile.NamedTemporaryFile(
                dir=args.output.parent, delete=False
            ) as part:
                name = Path(part.name)
                try:
                    with (
                        subprocess.Popen(
                            [
                                "docker",
                                "image",
                                "save",
                                "--platform",
                                "linux/amd64",
                                image,
                            ],
                            stdout=subprocess.PIPE,
                        ) as child,
                        gzip.GzipFile(
                            fileobj=part, mode="wb", compresslevel=4, mtime=0
                        ) as out,
                    ):
                        shutil.copyfileobj(child.stdout, out)
                        if child.wait():
                            raise RuntimeError("docker image save failed")
                    part.flush()
                    os.replace(name, args.output)
                finally:
                    name.unlink(missing_ok=True)
            with args.output.open("rb") as archive:
                checksum = (
                    hashlib.file_digest(archive, "sha256").hexdigest()
                    + "  "
                    + args.output.name
                    + "\n"
                )
            Path(str(args.output) + ".sha256").write_text(checksum)
            print(checksum, end="")


if __name__ == "__main__":
    main()
