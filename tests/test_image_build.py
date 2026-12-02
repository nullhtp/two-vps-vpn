"""Verify the server-image build contract with fixed Docker and Cargo outputs."""

import gzip
import hashlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import nullcontext, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "containers"))
import build_image


class ImageBuildTest(unittest.TestCase):
    def save(self, target, payload, status=0):
        child = SimpleNamespace(stdout=io.BytesIO(payload), wait=lambda: status)
        with (
            patch.object(build_image.subprocess, "Popen", return_value=nullcontext(child)) as docker,
            redirect_stdout(io.StringIO()),
        ):
            build_image.save_image("vpn-access-node:test", target)
        docker.assert_called_once_with(
            ["docker", "image", "save", "--platform", "linux/amd64", "vpn-access-node:test"],
            stdout=subprocess.PIPE,
        )

    def test_identical_docker_stream_has_reproducible_archive_and_checksum(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            first = root / "a" / "VPN-Node-linux-x64.tar.gz"
            second = root / "b" / first.name
            payload = b"docker image stream"
            self.save(first, payload)
            self.save(second, payload)
            archive = first.read_bytes()
            self.assertEqual(archive, second.read_bytes())
            self.assertEqual(gzip.decompress(archive), payload)
            self.assertFalse(archive[3] & 0x08, "gzip includes a source filename")
            checksum = f"{hashlib.sha256(archive).hexdigest()}  {first.name}\n".encode()
            for target in [first, second]:
                self.assertEqual(target.with_name(target.name + ".sha256").read_bytes(), checksum)
            with self.assertRaisesRegex(RuntimeError, "docker image save failed"):
                self.save(first, b"truncated stream", status=1)
            self.assertEqual(first.read_bytes(), archive)
            self.assertEqual(first.with_name(first.name + ".sha256").read_bytes(), checksum)

    def test_copies_the_node_executable_reported_by_cargo(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            artifact = root / "custom cargo target" / "vpn-node"
            artifact.parent.mkdir()
            artifact.write_bytes(b"fresh node binary")
            events = [
                {"reason": "compiler-artifact", "target": {"name": "dependency"}, "executable": None},
                {
                    "reason": "compiler-artifact",
                    "target": {"name": "vpn-node"},
                    "executable": str(artifact),
                },
                {"reason": "build-finished", "success": True},
            ]
            result = SimpleNamespace(stdout="\n".join(map(json.dumps, events)))
            with patch.object(build_image.subprocess, "run", return_value=result) as cargo:
                build_image.build_node(root / "output")
            self.assertIn("--message-format=json-render-diagnostics", cargo.call_args.args[0])
            self.assertEqual((root / "output").read_bytes(), artifact.read_bytes())
