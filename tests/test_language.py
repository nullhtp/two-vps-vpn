"""Cross-platform regressions for switching languages without contacting the servers."""

import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import nullcontext, redirect_stdout
from pathlib import Path
from string import Formatter
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import access_tui
import finder
import i18n
from device_ui import device_action, device_info
from issues import issue_text, safe_versions, support_text
from ru import MESSAGES
from terminal_ui import Navigate, Screen


class LanguageTests(unittest.TestCase):
    def setUp(self):
        self.addCleanup(setattr, i18n, "_language", i18n.current())
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "app"

    def test_system_default_persistence_and_invalid_settings(self):
        with patch.dict(os.environ, {"LC_ALL": "ru_RU.UTF-8", "LANG": "en_US.UTF-8"}):
            i18n.configure(self.root)
            self.assertEqual(i18n.current(), "ru")
            self.assertFalse(self.root.exists())
            i18n.save_language(self.root, "en")
            i18n.configure(self.root)
            self.assertEqual(i18n.current(), "en")
            setting = self.root / "language.json"
            if os.name != "nt":
                self.assertEqual(setting.stat().st_mode & 0o777, 0o600)
            for value in ('"unknown"', "{}", "[", '["ru"]'):
                setting.write_text(value, encoding="utf8")
                i18n.configure(self.root)
                self.assertEqual(i18n.current(), "ru")
            with self.assertRaises(ValueError):
                i18n.save_language(self.root, "xx")
        with patch.dict(os.environ, {"LC_ALL": "de-DE"}):
            i18n.configure(self.root)
            self.assertEqual(i18n.current(), "en")

    def test_home_switches_in_place_before_setup_and_cancel_preserves_choice(self):
        i18n._language = "en"
        operations = []

        def perform(action):
            operations.append(action)
            self.assertEqual(action, "app-state")
            return self.root

        with patch("access_tui.terminal_display", return_value=nullcontext(False)):
            with patch("builtins.input", side_effect=["l", "1", "10", "q", "q"]):
                with redirect_stdout(io.StringIO()) as view:
                    access_tui.run(perform)
        self.assertEqual(operations, ["app-state"])
        self.assertIn("Set up my VPN", view.getvalue())
        self.assertIn("Настроить мой VPN", view.getvalue())
        self.assertIn("Выберите язык", view.getvalue())
        self.assertEqual(json.loads((self.root / "language.json").read_text()), "ru")

    def test_finder_matches_both_languages_and_keeps_device_name_and_action(self):
        row = {"name": "Back", "local": True}
        for language in i18n.LANGUAGES:
            i18n._language = language
            for query, action in (
                ("резервная копия создать", "backup-create"),
                ("give access", "give"),
                ("back qr", "device-action"),
            ):
                screen = Screen(False)
                with redirect_stdout(io.StringIO()), patch("builtins.input", return_value=""):
                    with self.assertRaises(Navigate) as result:
                        finder.find(screen, Mock(), query=query, rows=[row])
                self.assertEqual(result.exception.action, action)
                if action == "device-action":
                    self.assertEqual(result.exception.device, (row, "Show QR"))

    def test_russian_device_dialog_and_report_keep_machine_identifiers(self):
        i18n._language = "ru"
        row = {"name": "Back", "local": True, "seen": 0, "entry": True}
        self.assertIn("Сервер A", device_info(row))
        screen = Mock()
        screen.choose.return_value = 0
        perform = Mock()
        device_action(screen, perform, row, "Revoke access")
        title, options, message = screen.choose.call_args.args
        self.assertEqual(title, "Отозвать доступ?")
        self.assertEqual(options, ["Сохранить доступ", "Отозвать доступ"])
        self.assertTrue(message.startswith("Back\n"))
        perform.assert_not_called()
        self.assertIn("IPv6", issue_text("ipv6_b")[0])
        versions = {"Xray on B": "v1.2.3"}
        self.assertEqual(safe_versions(versions), versions)
        self.assertIn("Xray на B · v1.2.3", support_text([], "ipv6_b", versions))

    def test_translation_templates_keep_all_substitutions(self):
        parse = Formatter().parse
        for english, russian in MESSAGES.items():
            with self.subTest(english=english):
                self.assertTrue(russian.strip())
                self.assertCountEqual(
                    [field for _, field, _, _ in parse(english) if field is not None],
                    [field for _, field, _, _ in parse(russian) if field is not None],
                )
