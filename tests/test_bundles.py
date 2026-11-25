"""Test the archives produced on Linux for all native desktops."""

import hashlib
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
from build import IMAGE, PLATFORMS, archive_name, bundle


class BundlesTest(unittest.TestCase):
    def test_archive_contents_permissions_and_checksums(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp)
            out = source / "artifacts"
            image = b"test server image"
            checksum = f"{hashlib.sha256(image).hexdigest()}  {IMAGE}\n".encode()
            (source / IMAGE).write_bytes(image)
            (source / (IMAGE + ".sha256")).write_bytes(checksum)
            for binary in ("VPNAccess", "VPNAccess.exe"):
                (source / binary).write_bytes(binary.encode())
            for platform in PLATFORMS:
                with self.subTest(platform=platform):
                    exe = "VPNAccess.exe" if platform.startswith("Windows") else "VPNAccess"
                    prefix = f"VPNAccess-{platform}/"
                    expected = {
                        prefix + exe: exe.encode(),
                        prefix + IMAGE: image,
                        prefix + IMAGE + ".sha256": checksum,
                    }
                    bundle(platform, source, out)
                    archive = out / archive_name(platform)
                    self.assertEqual(
                        archive.with_name(archive.name + ".sha256").read_text().split(),
                        [hashlib.sha256(archive.read_bytes()).hexdigest(), archive.name],
                    )
                    if platform.startswith("Windows"):
                        with zipfile.ZipFile(archive) as packed:
                            self.assertEqual({n: packed.read(n) for n in packed.namelist()}, expected)
                    else:
                        if platform.startswith("macOS"):
                            launcher = Path(__file__).resolve().parents[1] / "vpn"
                            expected[prefix + "Open VPN Access.command"] = launcher.read_bytes()
                        with tarfile.open(archive) as packed:
                            contents = {n: packed.extractfile(n).read() for n in packed.getnames()}
                            self.assertEqual(contents, expected)
                            for member in packed:
                                self.assertTrue(member.isfile())
                                executable = member.name in (prefix + exe, prefix + "Open VPN Access.command")
                                self.assertEqual(member.mode, 0o755 if executable else 0o644)
            (source / IMAGE).write_bytes(b"damaged")
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                bundle("Linux-x64", source, out)


if __name__ == "__main__":
    unittest.main()
