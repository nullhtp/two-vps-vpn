"""First-run setup through the same entry point that the three desktop launchers use."""

import io
import json
import re
import sys
import tempfile
import unittest
from contextlib import nullcontext, redirect_stdout
from pathlib import Path
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import cli
from login_session import LoginSession
from plan import choose
from server_form import edit_servers, endpoint
from setup_wizard import setup
from terminal_events import Paste
from terminal_ui import Screen
from test_install import host


class SetupTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.state = Path(temp.name) / "state"
        self.info = {r: dict(host(r.lower()), owned=None, complete=False) for r in "AB"}
        self.actions = []
        self.fail_configuration_once = False
        self.server_keys = dict(
            psk="example",
            header="example",
            public="server",
            uuid="example-id",
            sid="example",
            reality_public="example",
            path="/x",
        )

    def session(self, role, name, port, config, sock, batch):
        def read(script, *args, **kw):
            if script == "discover.py":
                return self.info[role]
            if script == "path_check.py":
                return {"path": "open"}
            self.assertEqual(script, "audit.py")
            return {"handshake_age": 1} if args[2] in ("wait", "health") else []

        def rpc(action, deployment, *args):
            self.actions.append((role, action))
            if action == "prepare":
                self.info[role]["owned"] = deployment
                self.info[role]["phase"] = "prepared"
            if action == "setup":
                if role == "A" and self.fail_configuration_once:
                    self.fail_configuration_once = False
                    raise RuntimeError("Interrupted configuration on A")
                self.info[role]["phase"] = "configured"
            if action == "commit":
                self.info[role]["complete"] = True
            return {
                **self.server_keys,
                "site_public": "site",
                "site_psk": "site",
                "site_header": "site",
            }

        return Mock(role=role, read=read, rpc=rpc, observe_ingress=lambda *a: nullcontext())

    def run_setup(self, accept=True, fail_test=False, reaches_review=True, retry=False):
        output = io.StringIO()
        review = "1" if accept else "q"
        answers = ["192.0.2.1:2201", "alice", "192.0.2.2", "bob"]
        if fail_test or not reaches_review:
            answers.append("")
        keys = ["5"]
        resume = (self.state / "setup-draft.json").exists()
        if resume:
            keys.append("1")
            answers = []
        if not resume:
            keys += [
                Paste("IPv4: 192.0.2.1\nLogin: alice\nSSH port: 2201"),
                "\t",
                "\t",
                "\t",
                Paste("ssh bob@192.0.2.2"),
                "\t",
                "\t",
                "\r",
            ]
        if reaches_review and not resume:
            keys.append(review)
        if retry or self.fail_configuration_once:
            keys.append("1")
        if reaches_review and accept and (not fail_test or retry):
            keys.append("\r")
        elif fail_test or not reaches_review:
            keys.append("q")
        keys = iter(keys + ["q"])
        output.isatty = lambda: True
        with (
            patch.object(sys, "argv", ["vpn", "access", "--state-dir", str(self.state)]),
            patch.object(sys.stdin, "isatty", return_value=True),
            patch("access_tui.terminal_display", return_value=nullcontext(True)),
            patch("terminal_ui.read_key", side_effect=lambda: next(keys)),
            patch("builtins.input", side_effect=answers),
            patch("cli.LoginSession", side_effect=self.session),
            patch("cli.Host", side_effect=AssertionError("setup must support password logins")),
            patch("cli.ensure", return_value=self.state) as ensure,
            patch(
                "cli.subprocess.check_output",
                return_value='{"public":"test-pub","private":"test-key"}',
            ) as keygen,
            patch("cli.mac_uplink", return_value=None),
            patch("cli.active_amnezia", return_value=None),
            patch("cli.xray") as xray,
            patch(
                "cli.amnezia",
                side_effect=(
                    [RuntimeError("test connection failed"), None]
                    if retry
                    else RuntimeError("test connection failed")
                )
                if fail_test
                else None,
            ) as awg,
            redirect_stdout(output),
        ):
            cli.main()
        return output.getvalue(), [m.call_count for m in (ensure, keygen, xray, awg)]

    def test_new_pair_then_reopen_after_failed_client_check(self):
        out, counts = self.run_setup(fail_test=True)
        self.assertEqual(counts, [1, 1, 1, 1])
        self.assertIn("repeat the checks", out)
        self.assertNotIn("Both VPN connections passed", out)
        for role in "AB":
            self.assertEqual(
                [a for r, a in self.actions if r == role], ["prepare", "setup", "start", "commit"]
            )
        previous = {p.name: p.read_bytes() for p in self.state.glob("*/profiles/*")}
        self.assertEqual(len(previous), 6)
        self.assertNotIn("test-key", out)
        hosts = json.loads((self.state / "hosts.json").read_text())
        self.assertEqual(
            hosts,
            dict(
                a="alice@192.0.2.1",
                b="bob@192.0.2.2",
                a_port=2201,
                b_port=22,
                ssh_config=None,
                interactive_login=True,
            ),
        )
        self.actions.clear()
        out, counts = self.run_setup()
        self.assertEqual(self.actions, [])
        self.assertEqual(counts, [1, 0, 1, 1])
        self.assertIn("Both VPN connections passed", out)
        self.assertEqual(
            previous, {p.name: p.read_bytes() for p in self.state.glob("*/profiles/*")}
        )

    def test_retry_internet_step_does_not_provision_again(self):
        out, counts = self.run_setup(fail_test=True, retry=True)
        self.assertEqual(counts, [1, 1, 2, 2])
        self.assertIn("Both VPN connections passed", out)
        for role in "AB":
            self.assertEqual(
                [a for r, a in self.actions if r == role], ["prepare", "setup", "start", "commit"]
            )
        self.assertFalse((self.state / "setup-draft.json").exists())

    def test_partial_service_retry_reuses_finished_server_and_keys(self):
        self.fail_configuration_once = True
        out, counts = self.run_setup()
        self.assertEqual(counts, [2, 1, 1, 1])
        self.assertIn("Both VPN connections passed", out)
        self.assertEqual(self.actions.count(("B", "setup")), 1)
        self.assertEqual(self.actions.count(("A", "setup")), 2)
        for role in "AB":
            self.assertEqual(self.actions.count((role, "prepare")), 1)
            self.assertEqual(self.actions.count((role, "commit")), 1)

    def test_cancel_at_review_has_no_install_side_effect(self):
        out, counts = self.run_setup(accept=False)
        self.assertIn("Both servers are ready", out)
        self.assertEqual(counts, [0, 0, 0, 0])
        self.assertFalse((self.state / "hosts.json").exists())
        self.assertFalse(list(self.state.rglob("device.json")))
        self.assertEqual(self.actions, [])

    def test_back_and_edit_at_review_keep_values_and_never_install(self):
        draft = {}
        seen = []

        def inspect(command, connection, review):
            self.assertEqual(command, "setup")
            seen.append(connection)
            self.assertFalse(review({"a4": connection["a_v4"], "b4": "192.0.2.2"}, "new"))

        with (
            patch(
                "terminal_ui.read_key",
                side_effect=[
                    Paste("ssh -p 2200 alice@192.0.2.1"),
                    "\t",
                    "\t",
                    "\t",
                    Paste("ssh bob@192.0.2.2"),
                    "\t",
                    "\t",
                    "\r",
                    "2",
                    Paste("192.0.2.3"),
                    "\t",
                    "\t",
                    Paste("22"),
                    "\t",
                    "\t",
                    "\t",
                    "\r",
                    "q",
                ],
            ),
            redirect_stdout(io.StringIO()),
        ):
            self.assertFalse(setup(Screen(True), inspect, draft))
        self.assertEqual([row["a"] for row in seen], ["alice@192.0.2.1", "alice@192.0.2.3"])
        self.assertEqual([row["a_port"] for row in seen], [2200, 22])
        self.assertEqual(seen[0]["b"], seen[1]["b"])

    def test_blocked_admin_address_uses_other_server_but_changed_identity_stops(self):
        for error, can_jump in (
            (b"Connection timed out", True),
            (b"Host key verification failed", False),
        ):
            entry = Mock(role="A", jump_via=None)
            session = LoginSession("B", "root@192.0.2.2", 22, None, self.state.parent, True)

            def start():
                if session.errors:
                    return True
                session.proc = Mock(returncode=255)
                session.errors.append(error.decode())
                return False

            with (
                patch.object(session, "_start", side_effect=start),
                patch.object(session, "_close_process"),
                redirect_stdout(io.StringIO()),
            ):
                if can_jump:
                    entry.ssh, entry.name, entry.port = ["ssh"], "user@192.0.2.1", 2222
                    session.connect(via=entry)
                    entry.connect.assert_called_once()
                    self.assertIs(session.jump_via, entry)
                else:
                    with self.assertRaisesRegex(RuntimeError, "fingerprint"):
                        session.connect(via=entry)
                    entry.connect.assert_not_called()

    def test_entry_errors_and_missing_provider_ipv6(self):
        with self.assertRaises(ValueError):
            endpoint("203.0.113.2:70000")
        with (
            patch(
                "terminal_ui.read_key",
                side_effect=[
                    Paste("192.0.2.1"),
                    "\t",
                    "\t",
                    "\t",
                    Paste("192.0.2.1"),
                    "\t",
                    "\t",
                    "\r",
                    Paste("192.0.2.2:2222"),
                    "\t",
                    "\t",
                    "\r",
                ],
            ),
            redirect_stdout(io.StringIO()),
        ):
            fields = edit_servers(Screen(True), {})
        self.assertEqual((fields["b"], fields["b_port"]), ("root@192.0.2.2", 2222))
        self.info["B"]["addresses"]["eth0"].pop()
        out, counts = self.run_setup(reaches_review=False)
        plain = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", out)
        self.assertIn("enable IPv6 on server B", " ".join(plain.split()))
        self.assertEqual(counts, [0, 0, 0, 0])
        self.assertEqual(self.actions, [])

    def test_setup_can_select_a_fixed_address_without_command_line_flags(self):
        server = self.info["B"]
        server["addresses"]["eth0"].append({"local": "2001:db8::3", "scope": "global"})
        server["selected"]["6"] = {}
        ask = Mock(side_effect=["9", "2"])
        self.assertEqual(choose(server, 6, None, "B", ask), ("2001:db8::3", "eth0"))
        self.assertIn("2001:db8::2", ask.call_args[0][0])

    def test_incomplete_ssh_reply_closes_session_without_replaying_install(self):
        session = LoginSession("B", "root@192.0.2.2", 22, None, self.state.parent, True)
        process = Mock(stdin=io.BytesIO(), stdout=io.BytesIO(b"["))
        session.proc = process
        with (
            patch.object(session, "connect") as connect,
            patch.object(session, "_close_process") as close,
        ):
            with self.assertRaisesRegex(RuntimeError, "Lost the connection to server B"):
                session.request("deploy", payload=b"bundle")
        connect.assert_called_once()
        close.assert_called_once()
        self.assertEqual(process.stdin.getvalue(), b'["deploy", [], 6]\nbundle')
