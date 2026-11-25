"""Exercise the same access commands and TUI flows on each controller OS."""

import base64
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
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
from controller import local_lock, prepare_state
from guest_node import config
from guests import (
    BatchResult,
    ProfileResult,
    device_names,
    names_from_file,
    numbered_names,
)
from plan import pair_id
from terminal_ui import ListCursor, Screen, width
from transport import Host


class ServerPair:
    """Simulate SSH replies only. The real controller writes and reopens the profiles."""

    def __init__(self):
        self.plan = dict(a4="192.0.2.1", b4="192.0.2.2", b6="2001:db8::2", audp=1234, budp=1234)
        self.peers = {}
        self.keys = 0
        self.discoveries = []
        self.disconnect_once = None
        self.pair = pair_id({"machine": "A"}, {"machine": "B"})

    def host(self, role, *_):
        def read(script, *args, **_):
            if script == "discover.py":
                self.discoveries.append(role)
                return dict(
                    machine=role,
                    legacy_present=False,
                    legacy=None,
                    complete=True,
                    owned={
                        "role": role,
                        "format": 1,
                        "pair": self.pair,
                        "plan": self.plan,
                        "client_public": "owner",
                    },
                )
            req = json.loads(args[0])
            action = req["action"]
            if action == "list":
                return {"names": [p["name"] for p in self.peers.values()]}
            name = req["name"]
            folded = name.casefold()
            if action == "get":
                return {"public": self.peers.get(folded, {}).get("public")}
            if action == "keygen":
                self.keys += 1
                return {"private": f"test-private-{self.keys}", "public": f"public-{self.keys}"}
            if action == "revoke":
                return {"revoked": self.peers.pop(folded, None) is not None}
            if action == "share":
                peer = self.peers.setdefault(
                    folded,
                    dict(
                        name=name,
                        public=req["public"],
                        ip=f"10.91.73.{129 + len(self.peers)}/32",
                        psk=base64.b64encode(hashlib.sha256(name.encode()).digest()).decode(),
                        options={"Jc": 5},
                        server_public="test-server",
                    ),
                )
                if name == self.disconnect_once:
                    self.disconnect_once = None
                    raise RuntimeError("SSH connection lost after registration")
                return peer
            raise AssertionError(action)

        return Mock(read=read)


class AccessTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.state = self.folder / "state"
        self.remote = ServerPair()

    def command(self, *args):
        argv = ["vpn", *args, "--a", "entry", "--b", "exit", "--state-dir", str(self.state)]
        output = io.StringIO()
        with (
            patch.object(sys, "argv", argv),
            patch("cli.Host", self.remote.host),
            redirect_stdout(output),
        ):
            try:
                cli.main()
            except SystemExit as exc:
                return exc.code, output.getvalue()
        return 0, output.getvalue()

    def test_names_validate_before_ssh(self):
        self.assertEqual(numbered_names("Team", 3, 9), ["Team-09", "Team-10", "Team-11"])
        for amount in (0, -1, 127):
            with self.assertRaises(ValueError):
                numbered_names("Team", amount)
        source = self.folder / "devices.txt"
        source.write_bytes("\ufeff  Анна  Phone\r\n\r\nАННА Phone\r\nLaptop\r\n".encode())
        self.assertEqual(names_from_file(source), ["Анна Phone", "Laptop"])
        source.write_text("First\n../invalid\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Line 2"):
            self.command("share-batch", str(source))
        self.assertEqual(self.remote.discoveries, [])
        self.assertEqual(self.remote.peers, {})
        self.assertEqual(device_names(["a", "Ａ", "b"]), ["a", "b"])

    def test_create_resume_after_disconnect_and_revoke(self):
        names = self.folder / "names.txt"
        names.write_text("Ира Phone\nTeam-01\nCON\n", encoding="utf-8")
        self.remote.disconnect_once = "Team-01"
        code, out = self.command("share-batch", str(names))
        self.assertEqual(code, 1)
        self.assertIn("Created 1   Reopened 0   Failed 1   Not attempted 1", out)
        self.assertIn("Not attempted: CON", out)
        self.assertEqual(self.remote.discoveries, ["B", "A"])
        first = next(self.state.glob("access/*/profiles/*/VPN.conf"))
        saved = first.read_bytes()
        code, out = self.command("share-batch", str(names))
        self.assertEqual(code, 0)
        self.assertIn("Created 1   Reopened 2   Failed 0", out)
        self.assertNotIn("test-private", out)
        self.assertEqual(first.read_bytes(), saved)
        paths = list(self.state.glob("access/*/profiles/*/VPN.conf"))
        profiles = [config(p.read_text(encoding="utf-8")) for p in paths]
        self.assertEqual({p["Peer"]["Endpoint"] for p in profiles}, {"192.0.2.1:1234"})
        for section, field in (
            ("Interface", "Address"),
            ("Interface", "PrivateKey"),
            ("Peer", "PresharedKey"),
        ):
            self.assertEqual(len({p[section][field] for p in profiles}), 3)
        if os.name != "nt":
            self.assertTrue(all(p.stat().st_mode & 0o777 == 0o600 for p in paths))
        else:
            self.assertTrue(any(p.parent.name == "_CON" for p in paths))
            # Inspect a real profile ACL, including inherited read rights.
            check = (
                "$ErrorActionPreference = 'Stop'; "
                "$acl = [IO.File]::GetAccessControl($env:TVPN_TEST_FILE); "
                "$ids = $acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier]); "
                "$me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value; "
                "if ($ids.Count -eq 0) { exit 1 }; "
                "foreach ($ace in $ids) { if ($ace.IdentityReference.Value -ne $me) { exit 1 } }"
            )
            subprocess.run(
                ["powershell.exe", "-NoProfile", "-Command", check],
                env={**os.environ, "TVPN_TEST_FILE": str(first)},
                check=True,
            )
        code, out = self.command("users")
        self.assertEqual((code, set(out.splitlines())), (0, {"Ира Phone", "Team-01", "CON"}))
        self.assertEqual(self.command("revoke", "team-01")[0], 0)
        self.assertEqual(set(self.remote.peers), {"ира phone", "con"})
        self.assertEqual(len(list(self.state.glob("access/*/profiles/*/VPN.conf"))), 2)

    def test_foreign_profile_does_not_block_other_devices(self):
        self.remote.peers["team-01"] = {"name": "Team-01", "public": "another-issuer"}
        code, out = self.command("share-batch", "--prefix", "Team", "--count", "2")
        self.assertEqual(code, 1)
        self.assertIn("issuing computer", out)
        self.assertIn("Created 1   Reopened 0   Failed 1", out)
        self.assertEqual(self.remote.peers["team-01"]["public"], "another-issuer")

    def test_tui_paste_preview_cancel_and_confirm(self):
        from terminal_events import Paste

        keys = iter(
            [
                "4",
                "2",
                Paste("alpha\nbeta"),
                "\x04",
                "n",
                "4",
                "2",
                Paste("alpha\nbeta\nALPHA"),
                "\x04",
                "y",
                "\r",
                "q",
            ]
        )
        lines = iter(["alpha", "beta", ".", "alpha", "beta", "ALPHA", "."])
        output = io.StringIO()
        with (
            patch("terminal_ui.read_key", side_effect=lambda: next(keys)),
            patch("builtins.input", side_effect=lambda *a: next(lines)),
            patch("access_tui.terminal_display", return_value=nullcontext(True)),
            patch.object(sys.stdin, "isatty", return_value=True),
            patch.object(sys.stdout, "isatty", return_value=True),
        ):
            # command() captures stdout, so make its output stream behave like a real terminal.
            output.isatty = lambda: True
            args = ["vpn", "access", "--a", "entry", "--b", "exit", "--state-dir", str(self.state)]
            with (
                patch.object(sys, "argv", args),
                patch("cli.Host", self.remote.host),
                redirect_stdout(output),
            ):
                cli.main()
        self.assertEqual(self.remote.discoveries, ["B", "A"])
        self.assertEqual(set(self.remote.peers), {"alpha", "beta"})
        self.assertIn("Review 2 device names", output.getvalue())
        self.assertIn("Created 2", output.getvalue())
        self.assertNotIn("test-private", output.getvalue())

    def test_search_and_default_revoke_confirmation(self):
        with (
            patch("terminal_ui.read_key", side_effect=["/", "T", "W", "O", "\r"]),
            redirect_stdout(io.StringIO()),
        ):
            self.assertEqual(
                access_tui.Screen(True).choose("Devices", ["One", "Two"], searchable=True), 1
            )
        api = Mock(return_value=[dict(name="Two", local=False, public="peer", seen=0)])
        with (
            patch("access_tui.terminal_display", return_value=nullcontext(True)),
            patch("terminal_ui.read_key", side_effect=["3", "\r", "\r", "\r", "q", "q"]),
            patch.object(Screen, "dimensions", return_value=(100, 30)),
            redirect_stdout(io.StringIO()),
        ):
            access_tui.run(api, dict(a="entry", b="exit"))
        api.assert_called_once_with("devices")

    def test_search_retains_unicode_query_and_plain_terminal_accepts_numbers(self):
        devices = ["Bob", "Ира Phone", "Ира Tablet", "Queen"]
        cursor = ListCursor()
        with (
            patch(
                "terminal_ui.read_key",
                side_effect=["/", "и", "р", "ы", "\b", "а", "down", "\r", "\x1b", "/", "q", "\r"],
            ),
            redirect_stdout(io.StringIO()),
        ):
            self.assertEqual(
                Screen(True).choose("Devices", devices, searchable=True, cursor=cursor), 2
            )
            self.assertEqual((cursor.item, cursor.query), (2, "ира"))
            self.assertEqual(
                Screen(True).choose("Devices", devices, searchable=True, cursor=cursor), 3
            )
        out = io.StringIO()
        with patch("builtins.input", side_effect=["/tablet", "1"]), redirect_stdout(out):
            self.assertEqual(Screen(False).choose("Devices", devices, searchable=True), 2)
        self.assertNotIn("\x1b", out.getvalue())

    def test_resized_menu_fits_display_cells_and_keeps_selection_visible_without_color(self):
        # 48 full-width characters can legally be a single device name.
        devices = ["Device " + str(i) for i in range(19)] + ["東" * 48]
        for cols, rows in ((82, 24), (35, 12), (24, 8), (19, 5)):
            out = io.StringIO()
            with (
                self.subTest(cols=cols, rows=rows),
                patch.dict(os.environ, {"NO_COLOR": "1"}),
                patch(
                    "terminal_ui.shutil.get_terminal_size",
                    return_value=os.terminal_size((cols, rows)),
                ),
                patch("terminal_ui.read_key", side_effect=["end", "resize", "\r"]),
                redirect_stdout(out),
            ):
                self.assertEqual(Screen(True).choose("Devices", devices, searchable=True), 19)
                for frame in out.getvalue().split("\x1b[H")[1:]:
                    lines = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", frame).splitlines()
                    self.assertLessEqual(len(lines), rows)
                    self.assertLess(max(map(width, lines)), cols)
                    self.assertTrue(any("›" in line for line in lines))
                    self.assertNotIn("\x1b[1;7m", frame)
                self.assertIn("東", out.getvalue())

    def test_retry_only_unfinished_devices_even_if_server_capitalizes_a_name(self):
        names = ["phone", "Tablet", "Laptop"]
        requests = []
        place = self.folder / "profiles"

        def perform(command, devices, progress):
            self.assertEqual(command, "share-batch")
            requests.append(devices)
            if len(requests) == 1:
                return BatchResult(
                    [
                        ProfileResult("Phone", place / "Phone/VPN.conf", True),
                        ProfileResult("Tablet", error="Connection lost"),
                    ],
                    ["Laptop"],
                )
            return BatchResult(
                [ProfileResult(name, place / name / "VPN.conf") for name in devices], []
            )

        out = io.StringIO()
        with patch("terminal_ui.read_key", side_effect=["3", "\r"]), redirect_stdout(out):
            access_tui.batch_results(Screen(True), perform, names)
        self.assertEqual(requests, [names, ["Tablet", "Laptop"]])
        self.assertIn("Retry unfinished devices (2)", out.getvalue())
        self.assertIn("Created 2 · Reopened 1 · Failed 0 · Not attempted 0", out.getvalue())

    def test_bulk_form_reprompts_only_the_invalid_number(self):
        with (
            patch(
                "terminal_ui.read_key",
                side_effect=[
                    "1",
                    *"Team",
                    "\t",
                    "0",
                    "\t",
                    "\r",
                    *"two",
                    "\t",
                    "\r",
                    "2",
                    "\t",
                    "\r",
                ],
            ),
            redirect_stdout(io.StringIO()),
        ):
            self.assertEqual(access_tui.batch_input(Screen(True)), ["Team-01", "Team-02"])

    def test_portable_lock_and_ssh_options(self):
        prepare_state(self.state)
        lock = self.state / ".lock"
        code = (
            "import sys; from pathlib import Path; sys.path.insert(0,sys.argv[1]); "
            "from controller import local_lock; print('waiting',flush=True); "
            "\nwith local_lock(Path(sys.argv[2])): print('acquired',flush=True)"
        )
        with local_lock(lock):
            with subprocess.Popen(
                [sys.executable, "-c", code, str(ROOT / "scripts"), str(lock)],
                stdout=subprocess.PIPE,
                text=True,
            ) as child:
                self.assertEqual(child.stdout.readline().strip(), "waiting")
                try:
                    with self.assertRaises(subprocess.TimeoutExpired):
                        child.wait(timeout=0.25)
                finally:
                    child.terminate()
        with local_lock(lock):
            pass
        h = Host("B", "exit", 2222, None, self.folder, True)
        self.assertEqual("-S" in h.ssh, os.name != "nt")
        self.assertIn("BatchMode=yes", h.ssh)
        if shutil.which("ssh"):
            options = subprocess.check_output([*h.ssh, "-G", "example.invalid"], text=True)
            self.assertIn("port 2222", options)

    def test_open_and_quit_in_a_native_terminal(self):
        if os.name == "nt":
            # A CI step has redirected stdio. Give the program its own native Windows console.
            result = subprocess.run(
                [sys.executable, "-B", str(ROOT / "tests/windows_console.py"), str(self.state)],
                cwd=ROOT,
                timeout=12,
                creationflags=subprocess.CREATE_NEW_CONSOLE,
                stderr=subprocess.PIPE,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            return
        import pty
        import select
        import time

        master, slave = pty.openpty()
        self.addCleanup(os.close, master)
        self.addCleanup(os.close, slave)
        child = subprocess.Popen(
            [sys.executable, "vpn", "access", "--state-dir", str(self.state)],
            cwd=ROOT,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            env={**os.environ, "TERM": "xterm"},
        )
        try:

            def wait_for(marker):
                deadline = time.monotonic() + 5
                data = b""
                while marker not in data:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0 or not select.select([master], [], [], remaining)[0]:
                        self.fail(f"Terminal did not display {marker!r}: {data[-200:]!r}")
                    data += os.read(master, 8192)

            wait_for(b"Esc/Q Quit")
            os.write(master, b"\r")
            wait_for(b"Your two servers")
            os.write(master, b"\x1b")
            wait_for(b"Esc/Q Quit")
            os.write(master, b"\x1b[H")
            wait_for(b"Esc/Q Quit")
            for _ in range(3):
                os.write(master, b"\x1b[B")
                wait_for(b"Esc/Q Quit")
            os.write(master, b"\r")
            wait_for(b"Esc/Q Back")
            os.write(master, b"2")
            wait_for(b"Paste device names")
            os.write(master, b"\x1b[200~One\nTwo\x1b[201~\x04")
            wait_for(b"Create profiles [Y]")
            os.write(master, b"n")
            wait_for(b"Esc/Q Quit")
            os.write(master, b"q")
            self.assertEqual(child.wait(timeout=5), 0)
        finally:
            if child.poll() is None:
                child.kill()
            child.wait()
