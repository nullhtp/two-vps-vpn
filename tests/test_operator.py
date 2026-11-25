import base64
import gzip
import io
import json
import os
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from controller import prepare_state
from diagnostics import explain
from guest_qr import chunks, create, native_payload
from guests import ProfileResult, guest_profile
from maintenance import update_pair, version_tuple
from portable import allowed, export_backup, restore_backup
from route_lookup import countries, hostname


def sample():
    options = {
        "Jc": "7",
        "S1": "18",
        "H1": "344-541",
        "HeaderProtectionKey": "a" * 64,
        "RandomTrailers": "on",
    }

    def key(c):
        return base64.b64encode(bytes([c]) * 32).decode()

    return guest_profile(
        "192.0.2.2:1234",
        key(1),
        {"ip": "10.91.72.4/32", "server_public": key(2), "psk": key(3), "options": options},
    )


def parse_qt(codes):
    parts = {}
    for text in codes:
        frame = base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))
        magic, count, index, size = struct.unpack(">hBBI", frame[:8])
        assert magic == 1984 and size == len(frame) - 8
        parts[index] = frame[8:]
    assert len(parts) == count
    data = b"".join(parts[i] for i in range(count))
    raw = zlib.decompress(data[4:])
    assert len(raw) == int.from_bytes(data[:4], "big")
    return json.loads(raw)


class OperatorFeatures(unittest.TestCase):
    def test_mac_tls_uses_system_roots_and_respects_custom_trust(self):
        import ssl
        from profiles import client_tls_context

        with (
            patch("profiles.platform.system", return_value="Darwin"),
            patch("profiles.Path.is_file", return_value=True),
            patch("profiles.ssl.create_default_context", spec=ssl.create_default_context) as make,
        ):
            with patch.dict(os.environ, {}, clear=True):
                context = client_tls_context()
                context.load_verify_locations.assert_called_once_with(
                    cafile=str(Path("/etc/ssl/cert.pem"))
                )
            make.return_value.reset_mock()
            with patch.dict(os.environ, {"SSL_CERT_FILE": "/custom/trust.pem"}, clear=True):
                self.assertIs(client_tls_context(), make.return_value)
                make.return_value.load_verify_locations.assert_not_called()

    def test_native_guest_and_chunk_order(self):
        profile = sample()
        data = native_payload("Анна Phone", profile)
        guest = parse_qt(reversed(chunks(data)))
        self.assertEqual(guest["hostName"], "192.0.2.2")
        self.assertEqual(guest["defaultContainer"], "amnezia-awg")
        self.assertNotIn("password", guest)
        config = json.loads(guest["containers"][0]["awg"]["last_config"])
        self.assertEqual(config["config"], profile)
        self.assertEqual(config["client_ip"], "10.91.72.4/32")
        self.assertEqual(config["RandomTrailers"], "on")
        self.assertGreater(len(chunks(os.urandom(1800))), 2)

    def test_qr_decodes_from_actual_image(self):
        try:
            import segno
            import zxingcpp
            from PIL import Image
        except ImportError:
            self.skipTest("Optical QR decoder is installed in the native CI checks.")
        import re

        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            conf = root / "VPN.conf"
            conf.write_text(sample(), encoding="utf-8")
            with patch("guest_qr.library", return_value=segno):
                html = create(root, ProfileResult("Phone", conf)).read_text()
            decoded = []
            for png in re.findall(r'data:image/png;base64,([^"]+)', html):
                img = Image.open(io.BytesIO(base64.b64decode(png)))
                decoded.append(zxingcpp.read_barcode(img).text)
            guest = parse_qt(decoded)
            self.assertEqual(guest["description"], "Phone")
            self.assertTrue((root / "Access.vpn").read_text().startswith("vpn://"))

    def test_route_input_and_database(self):
        for value, expected in [
            ("https://MYIP.ru/test", "myip.ru"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("https://[2001:db8::1]:443/", "2001:db8::1"),
            ("пример.рф", "xn--e1afmkfd.xn--p1ai"),
        ]:
            self.assertEqual(hostname(value), expected)
        for value in ("file:///etc/passwd", "https://user@site.test", "--foo", "foo\nbar.com"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                hostname(value)
        with tempfile.TemporaryDirectory() as t:
            z = Path(t) / "country.gz"
            with gzip.open(z, "wt") as f:
                f.write("1.0.0.0,1.0.0.255,AU\n2001:db8::,2001:db8::ff,GB\n")
            self.assertEqual(
                countries(z, ["1.0.0.255", "2001:db8::1"]), {"1.0.0.255": "AU", "2001:db8::1": "GB"}
            )

    def test_path_and_explanations(self):
        self.assertTrue(allowed("access/" + "f" * 18 + "/profiles/Alex Phone/VPN.conf"))
        for value in (
            "../hosts.json",
            "/hosts.json",
            "access/../../etc/shadow",
            "cache/hosts.json",
            "owner-profiles/../../foo",
            "C:\\etc\\hosts",
            ".ssh/id_ed25519",
            "runtime/password",
        ):
            self.assertFalse(allowed(value))
        self.assertIn("A's inbound", explain({"A": False, "B": False}, False))
        self.assertIn("relay on A", explain({"A": True, "B": False}, False))
        self.assertIn("credentials", explain({"A": True, "B": True}, False))

    def test_restore_previous_aesgcm_format(self):
        try:
            import Cryptodome
        except ImportError:
            self.skipTest("Crypto backend installed in native CI.")
        # PyCA AESGCM + scrypt vector with public test credentials.
        encoded = "VFZQTi1CQUNLVVABAAECAwQFBgcICQoLDA0ODwABAgMEBQYHCAkKCyP6q5fmX5VfBPhUWXAqXNgUhIF6vsz5Pa5ta/mf+gYb9TDiE+y0jQ4F5R81DckkhXgVWhBNgrt6WCz8XtIVJpjTedVqSF/wBnQkN0aaRhnxG7tbR6yC"
        with tempfile.TemporaryDirectory() as t, patch("portable.library", return_value=Cryptodome):
            base = Path(t)
            archive = base / "previous.tvpn"
            archive.write_bytes(base64.b64decode(encoded))
            self.assertEqual(restore_backup(base / "new", archive, "previous format test"), 1)
            self.assertEqual(json.loads((base / "new/hosts.json").read_text())["a"], "root@a.test")

    def test_restore_and_conflicts(self):
        try:
            import Cryptodome
        except ImportError:
            self.skipTest("Crypto backend installed in native CI.")
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("portable.library", return_value=Cryptodome),
        ):
            folder = Path(tmp)
            source, dest = folder / "source", folder / "dest"
            prepare_state(source)
            pair = "a" * 18
            keys = source / "access" / pair / "keys"
            keys.mkdir(parents=True)
            (keys / ("b" * 64 + ".json")).write_text("secret-guest-material")
            profiles = source / pair / "profiles"
            profiles.mkdir(parents=True)
            (profiles / "A-Xray.txt").write_text("private-owner")
            (source / "hosts.json").write_text(
                '{"a":"admin@a","b":"root@b","ssh_config":"/private/ssh","password":"omit"}'
            )
            extra = folder / "original"
            extra.mkdir()
            (extra / "A-AmneziaVPN.conf").write_text(sample())
            archive = folder / "backup.tvpn"
            self.assertEqual(export_backup(source, archive, "long passphrase", extra), 4)
            self.assertNotIn(b"secret-guest-material", archive.read_bytes())
            with self.assertRaisesRegex(ValueError, "Incorrect password"):
                restore_backup(dest, archive, "wrong")
            self.assertFalse((dest / "hosts.json").exists())
            damaged = folder / "damaged"
            data = bytearray(archive.read_bytes())
            data[-1] ^= 1
            damaged.write_bytes(data)
            with self.assertRaisesRegex(ValueError, "damaged"):
                restore_backup(dest, damaged, "long passphrase")
            self.assertEqual(restore_backup(dest, archive, "long passphrase"), 4)
            self.assertEqual(restore_backup(dest, archive, "long passphrase"), 4)
            self.assertEqual(
                json.loads((dest / "hosts.json").read_text()), {"a": "admin@a", "b": "root@b"}
            )
            self.assertEqual((dest / "owner-profiles/A-AmneziaVPN.conf").read_text(), sample())
            self.assertEqual(
                (dest / keys.relative_to(source) / ("b" * 64 + ".json")).read_text(),
                "secret-guest-material",
            )
            (dest / pair / "profiles/A-Xray.txt").write_text("newer-local-key")
            with self.assertRaisesRegex(ValueError, "differs"):
                restore_backup(dest, archive, "long passphrase")
            self.assertEqual((dest / pair / "profiles/A-Xray.txt").read_text(), "newer-local-key")

    @unittest.skipIf(os.name == "nt", "Linux server module")
    def test_incident_delivery_and_recovery(self):
        from alerts_node import tick, write

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clock = iter([1, 61, 121, 181, 241, 301])
            write(
                root / "config.json",
                json.dumps({"role": "A", "pair": "pair", "webhook": "https://example.test"}),
            )
            with (
                patch("alerts_node.BASE", root),
                patch("alerts_node.healthy", side_effect=[False, False, False, False, True, True]),
                patch("alerts_node.send", side_effect=[OSError(), None, None]) as send,
                patch("builtins.print"),
            ):
                for stamp in clock:
                    tick(stamp)
            events = json.loads((root / "state.json").read_text())
            self.assertEqual([e["event"] for e in events["history"]], ["incident", "recovery"])
            self.assertEqual(events["history"][1]["duration_seconds"], 240)
            self.assertEqual(events["pending"], [])
            self.assertEqual(send.call_count, 3)

    def test_restore_after_failed_https_check(self):
        def peer(role):
            h = Mock()
            h.role = role
            return h

        hosts = [peer("A"), peer("B")]
        plan = {
            h.role: {
                "pending": None,
                "files": {
                    "engine": {
                        "change": True,
                        "hash": "old",
                        "target_hash": "new",
                        "target": "v2.0",
                        "name": "amneziawg-go",
                    }
                },
            }
            for h in hosts
        }
        verify = Mock(side_effect=[None, RuntimeError("HTTPS mismatch"), None])
        with self.assertRaisesRegex(RuntimeError, "Previous software restored and tested"):
            update_pair(hosts, [{}, {}], plan, Path("/tmp"), verify, "apply")
        self.assertEqual(verify.call_count, 3)
        for h in hosts:
            self.assertEqual(
                [c.args[0] for c in h.rpc.call_args_list],
                ["update-stage", "update-activate", "update-restore"],
            )
        self.assertGreater(version_tuple("v3.10"), version_tuple("v3.9"))


if __name__ == "__main__":
    unittest.main()
