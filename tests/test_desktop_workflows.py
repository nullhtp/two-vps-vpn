"""Exercise the seven desktop TUI workflows through their actual event loop and data paths."""

import io
import json
import os
import plistlib
import sys
import tempfile
import unittest
from contextlib import nullcontext, redirect_stdout
from pathlib import Path
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import access_tui
import cli
from desktop import mac_handles
from device_ui import connect_computer, devices
from finder import find
from forms import form
from guests import ProfileResult, export_for_sharing
from route_lookup import lookup
from server_form import edit_servers, parse_details
from terminal_events import Mouse, Paste, escape_event
from terminal_ui import Navigate, Screen


class DesktopWorkflows(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.output = io.StringIO()
        self.screen = Screen(True)
        self.rows = [
            dict(name=n, public=str(i), local=True, seen=0)
            for i, n in enumerate(("Anna-iPhone", "Bob", "Ира", "Zoë"))
        ]

    def test_bilingual_paste_discards_secrets_and_rejects_ambiguous_addresses(self):
        data = "Пароль:\ncanary-secret\nАдрес сервера: 192.0.2.14\nПорт SSH: 2222\nИмя пользователя: ubuntu"
        expect = dict(ip="192.0.2.14", login="ubuntu", port="2222")
        self.assertEqual(parse_details(data), expect)
        for line in (
            "SSH: ssh -p 2222 ubuntu@192.0.2.14",
            "ssh ubuntu@192.0.2.14 -p2222",
            "ssh://ubuntu@192.0.2.14:2222",
            "IPv4\n192.0.2.14\nUser\nubuntu\nSSH port\n2222",
        ):
            self.assertEqual(parse_details(line), expect)
        with self.assertRaisesRegex(ValueError, "multiple"):
            parse_details("IPv4: 192.0.2.1\nIPv4: 192.0.2.2")
        with self.assertRaises(ValueError):
            parse_details("SSH port: 70000")
        with self.assertRaisesRegex(ValueError, r"^Check the address and port"):
            parse_details("ssh://ubuntu@192.0.2.14:canary-secret")
        saved = {}
        keys = [
            Paste("SSH password: canary-secret"),
            Paste(data),
            "\t",
            "\t",
            "\t",
            Paste("ssh root@192.0.2.15"),
            "\t",
            "\t",
            Paste("2200"),
            "\x1b",
        ]
        with (
            patch("terminal_ui.read_key", side_effect=keys),
            redirect_stdout(self.output),
        ):
            self.assertIsNone(edit_servers(self.screen, saved))
        self.assertNotIn("canary-secret", self.output.getvalue() + json.dumps(saved))
        with (
            patch("terminal_ui.read_key", side_effect=["\t"] * 5 + ["\r"]),
            redirect_stdout(self.output),
        ):
            picked = edit_servers(self.screen, saved)
        self.assertEqual(
            (picked["a"], picked["a_port"], picked["b_port"]),
            ("ubuntu@192.0.2.14", 2222, 2200),
        )

    def test_clipboard_button_applies_to_only_the_selected_role(self):
        saved = {}
        keys = [Paste("ssh alice@192.0.2.1"), *(["\t"] * 7), "\r", "\t", "\r"]
        with (
            patch("server_form.read_clipboard", return_value="ssh -p 2223 bob@192.0.2.2"),
            patch("terminal_ui.read_key", side_effect=keys),
            redirect_stdout(self.output),
        ):
            result = edit_servers(self.screen, saved)
        self.assertEqual(
            result,
            dict(
                a="alice@192.0.2.1",
                a_v4="192.0.2.1",
                a_port=22,
                b="bob@192.0.2.2",
                b_port=2223,
            ),
        )

    def test_guest_export_preserves_bytes_names_and_old_canonical_profiles(self):
        for name, expected in (
            ("Anna-iPhone", "Anna-iPhone.conf"),
            ("Anna iPhone", "Anna iPhone.conf"),
            ("Ира", "Ира.conf"),
            ("CON", "_CON.conf"),
            ("VPN", "VPN.conf"),
        ):
            folder = self.root / ("store-" + name)
            folder.mkdir()
            path = folder / "VPN.conf"
            path.write_bytes(b"old-profile\n")
            item = ProfileResult(name, path, True)
            dest = export_for_sharing(item)
            self.assertNotEqual(dest, path)
            self.assertEqual(dest.name, expected)
            self.assertEqual(dest.read_bytes(), path.read_bytes())
            self.assertEqual(export_for_sharing(item), dest)
            if os.name != "nt":
                self.assertEqual(dest.stat().st_mode & 0o077, 0)

    def test_owner_handoff_and_manual_fallback_only_use_owner_file(self):
        profile = self.root / "A-AmneziaVPN.conf"
        profile.touch()
        for direct in (True, False):
            api = Mock(return_value=profile)
            with (
                patch("device_ui.open_in_amnezia", return_value=direct) as opened,
                patch("device_ui.reveal_file") as reveal,
                patch("terminal_ui.read_key", side_effect=["\x1b"]),
                redirect_stdout(self.output),
            ):
                connect_computer(self.screen, api)
            api.assert_called_once_with("this-computer")
            opened.assert_called_once_with(profile)
            self.assertEqual(reveal.call_count, int(not direct))
            self.assertNotIn("Connected successfully", self.output.getvalue())
        app = self.root / "client.app" / "Contents"
        app.mkdir(parents=True)
        (app / "Info.plist").write_bytes(
            plistlib.dumps(
                {
                    "CFBundleDocumentTypes": [{"LSItemContentTypes": ["vpn.conf"]}],
                    "UTImportedTypeDeclarations": [
                        {
                            "UTTypeIdentifier": "vpn.conf",
                            "UTTypeTagSpecification": {"public.filename-extension": ["conf"]},
                        }
                    ],
                }
            )
        )
        self.assertTrue(mac_handles(app.parent, "conf"))
        self.assertFalse(mac_handles(app.parent, "txt"))

    def test_cached_owner_is_scoped_and_endpoint_is_rechecked(self):
        hosts = dict(a="root@192.0.2.1", b="root@192.0.2.2")
        pair = "123456789abcdefabc"
        folder = self.root / pair / "profiles"
        folder.mkdir(parents=True)
        file = folder / "A-AmneziaVPN.conf"
        file.write_text("[Peer]\nEndpoint = 192.0.2.1:1234\n")
        cli.remember_computer(self.root, hosts, pair, {"a4": "192.0.2.1", "audp": 1234})
        self.assertEqual(cli.cached_computer(self.root, hosts), file)
        self.assertIsNone(cli.cached_computer(self.root, dict(hosts, b="other")))
        file.write_text("[Peer]\nEndpoint = 192.0.2.5:1234\n")
        self.assertIsNone(cli.cached_computer(self.root, hosts))

    def test_click_selects_and_wheel_changes_selection_in_split_view(self):
        api = Mock(return_value=self.rows)

        def click_second():
            return Mouse(3, next(y for y, idx in self.screen.hits.items() if idx == 1), "click")

        keys = iter([click_second, Mouse(3, 8, "wheeldown"), "\t", "\r", "\x1b"])

        def event():
            k = next(keys)
            return k() if callable(k) else k

        with (
            patch.object(self.screen, "dimensions", return_value=(95, 26)),
            patch("terminal_ui.read_key", side_effect=event),
            patch("device_ui.device_action", return_value=False) as acted,
            redirect_stdout(self.output),
        ):
            devices(self.screen, api)
        self.assertEqual(acted.call_args.args[2:], (self.rows[3], "Show QR"))
        self.assertIn("│", self.output.getvalue())

    def test_narrow_browser_keeps_filter_when_returning_from_details(self):
        with (
            patch.object(self.screen, "dimensions", return_value=(45, 19)),
            patch(
                "terminal_ui.read_key",
                side_effect=["/", "и", "р", "\r", "\x1b", "\x1b", "q"],
            ),
            redirect_stdout(self.output),
        ):
            devices(self.screen, Mock(return_value=self.rows))
        self.assertGreaterEqual(self.output.getvalue().count("Search  ир"), 2)

    def test_palette_finds_device_by_unordered_words_and_restores_draft_on_escape(self):
        with (
            patch("terminal_ui.read_key", side_effect=[*"qr anna", "\r"]),
            redirect_stdout(self.output),
            self.assertRaises(Navigate) as nav,
        ):
            find(self.screen, Mock(), rows=self.rows)
        self.assertEqual(nav.exception.action, "device-action")
        self.assertEqual(nav.exception.device, (self.rows[0], "Show QR"))
        self.screen.finder = lambda: find(self.screen, Mock(), rows=self.rows)
        values = {"ip": ""}
        with (
            patch(
                "terminal_ui.read_key",
                side_effect=["1", "\x0b", *"backup", "\x1b", "2", "\r"],
            ),
            redirect_stdout(self.output),
        ):
            self.assertTrue(form(self.screen, "Address", {"ip": "IPv4"}, values))
        self.assertEqual(values["ip"], "12")

    def test_first_palette_lookup_releases_previous_screen_before_querying_B(self):
        api = Mock(side_effect=lambda cmd, **kwargs: [] if cmd == "cached-devices" else self.rows)
        # Find -> look up uncached names on B -> enter the matching QR action.
        with (
            patch("access_tui.terminal_display", return_value=nullcontext(True)),
            patch(
                "terminal_ui.read_key",
                side_effect=["\x0b", *"anna qr", "\r", "\r", "q"],
            ),
            patch("access_tui.device_action") as acted,
            redirect_stdout(self.output),
        ):
            access_tui.run(api, dict(a="entry", b="exit"))
        self.assertEqual([c.args[0] for c in api.call_args_list], ["cached-devices", "devices"])
        self.assertEqual(acted.call_args.args[2:], (self.rows[0], "Show QR"))

    def test_routes_explain_each_exit_from_live_rules_including_mixed_dns(self):
        import gzip

        cache = self.root / "cache/countries"
        cache.mkdir(parents=True)
        with gzip.open(cache / "2026-11.csv.gz", "wt") as f:
            f.write("1.1.1.1,1.1.1.1,AU\n8.8.8.8,8.8.8.8,US\n")
        server = Mock()
        server.read.return_value = {
            "month": "2026-11",
            "addresses": [
                {"ip": "1.1.1.1", "exit": "A"},
                {"ip": "8.8.8.8", "exit": "B"},
                {"ip": "127.0.0.1", "exit": "Special address"},
            ],
        }
        report = lookup(server, "new", "example.org", self.root)
        for text in (
            "Device → A → B → A → Site",
            "Site sees A",
            "Device → A → B → Site",
            "Site sees B",
            "Special address",
        ):
            self.assertIn(text, report)
        self.assertEqual(report.count("VPN ends at B"), 2)

    def test_sgr_mouse_and_backtab(self):
        self.assertEqual(escape_event(b"[<0;81;6M"), Mouse(81, 6, "click"))
        self.assertEqual(escape_event(b"[<65;6;123M"), Mouse(6, 123, "wheeldown"))
        self.assertEqual(escape_event(b"[<0;81;6m"), "")
        self.assertEqual(escape_event(b"[Z"), "backtab")

    def test_unconfigured_owner_and_guest_actions_offer_the_setup_wizard(self):
        with (
            patch("access_tui.terminal_display", return_value=nullcontext(True)),
            patch("terminal_ui.read_key", side_effect=["1", "\x1b", "2", "\r", "q"]),
            patch("access_tui.setup") as setup,
            redirect_stdout(self.output),
        ):
            api = Mock()
            access_tui.run(api, {})
        setup.assert_called_once()
        api.assert_not_called()
