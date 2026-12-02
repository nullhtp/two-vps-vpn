"""Test the archives produced on Linux for all native desktops."""

import hashlib
import sys
import tarfile
import tempfile
import unittest
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
from archive_output import staged_archive
from build import IMAGE, PLATFORMS, archive_name, bundle


class BundlesTest(unittest.TestCase):
    def test_interrupted_rebuild_preserves_the_previous_release(self):
        def partial_write(archive, prefix, files):
            archive.write_bytes(b"partial archive")
            raise OSError("interrupted write")

        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp)
            output = source / "dist"
            image = b"image"
            (source / IMAGE).write_bytes(image)
            (source / (IMAGE + ".sha256")).write_text(f"{hashlib.sha256(image).hexdigest()}  {IMAGE}\n")
            for platform, binary, writer in [
                ("Linux-x64", "VPNAccess", "write_tar"),
                ("Windows-x64", "VPNAccess.exe", "write_zip"),
            ]:
                with self.subTest(platform=platform):
                    exe = source / binary
                    exe.write_bytes(b"first build")
                    bundle(platform, source, output)
                    archive = output / archive_name(platform)
                    checksum = archive.with_name(archive.name + ".sha256")
                    original = (archive.read_bytes(), checksum.read_bytes())
                    exe.unlink()
                    with self.assertRaises(FileNotFoundError):
                        bundle(platform, source, output)
                    exe.write_bytes(b"second build")
                    with patch("build." + writer, partial_write):
                        with self.assertRaisesRegex(OSError, "interrupted"):
                            bundle(platform, source, output)
                    self.assertEqual((archive.read_bytes(), checksum.read_bytes()), original)
                    self.assertFalse(any(path.is_dir() for path in output.iterdir()))
                    bundle(platform, source, output)
                    self.assertNotEqual(archive.read_bytes(), original[0])
                    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                    self.assertEqual(checksum.read_text().split(), [digest, archive.name])

    def test_checksum_is_restored_if_archive_replacement_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "archive"
            target.mkdir()
            checksum = target.with_name("archive.sha256")
            for previous in [None, b"previous checksum\n"]:
                with self.subTest(previous=previous):
                    if previous is not None:
                        checksum.write_bytes(previous)
                    with self.assertRaises(OSError):
                        with staged_archive(target) as staged:
                            staged.write_bytes(b"new archive")
                    self.assertTrue(target.is_dir())
                    self.assertEqual(checksum.read_bytes() if checksum.exists() else None, previous)

    def test_concurrent_builds_publish_a_matching_pair(self):
        payloads = [b"first build", b"second build"]
        ready = Barrier(len(payloads))
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "archive"
            checksum = target.with_name("archive.sha256")

            def write(payload):
                with staged_archive(target) as staged:
                    staged.write_bytes(payload)
                    ready.wait(timeout=10)

            with ThreadPoolExecutor(max_workers=len(payloads)) as workers:
                list(workers.map(write, payloads))
            result = target.read_bytes()
            self.assertIn(result, payloads)
            digest = hashlib.sha256(result).hexdigest()
            self.assertEqual(checksum.read_text().split(), [digest, target.name])
            self.assertEqual(set(target.parent.iterdir()), {target, checksum})

    def test_archive_is_restored_if_checksum_replacement_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "archive"
            target.write_bytes(b"previous archive")
            checksum = target.with_name("archive.sha256")
            checksum.mkdir()
            with self.assertRaises(OSError):
                with staged_archive(target) as staged:
                    staged.write_bytes(b"new archive")
            self.assertEqual(target.read_bytes(), b"previous archive")
            self.assertTrue(checksum.is_dir())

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
