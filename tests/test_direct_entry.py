"""Regression checks for independent routing, profile groups and device identities."""

import base64
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from controller import prepare_state
from entry_mode import pointer, profile_for, selected
from entry_tui import cleanup_guest, perform
from portable import backup_data, gather
from profiles import private
from route_lookup import route_report

PAIR = "123456789abcdefabc"
HOSTS = {"a": "entry", "b": "exit"}
P = dict(
    pair=PAIR,
    a4="192.0.2.1",
    b4="198.51.100.2",
    a6="2001:db8::1",
    b6="2001:db8::2",
    usertcp=9443,
    userudp=1235,
    site=51874,
    sni="example.com",
)
SECRET = base64.b64encode(bytes(range(32))).decode()


class DirectEntryTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "state"
        prepare_state(self.root)
        self.folder = self.root / "owner"
        p = pointer(self.root, HOSTS)
        p.parent.mkdir()
        prepare_state(self.folder)
        private(p, json.dumps(dict(P, folder=str(self.folder))))

    def test_selected_group_and_local_owner_do_not_need_B(self):
        path = self.folder / "A-AmneziaVPN.conf"
        private(path, "fixture")
        with patch("entry_tui.hosts_for", side_effect=AssertionError("unexpected SSH")):
            self.assertEqual(perform(self.root, HOSTS, "this-computer"), path)
            perform(self.root, HOSTS, "entry-select", False)
            self.assertFalse(selected(self.root, HOSTS)["primary"])
            perform(self.root, HOSTS, "entry-select", True)
            self.assertTrue(selected(self.root, HOSTS)["primary"])
        self.assertIsNone(selected(self.root, dict(HOSTS, b="unrelated")))

    def test_guest_key_and_export_survive_reopen_and_refuse_a_stale_selection(self):
        from guests import export_for_sharing

        replies = dict(
            name="Anna Phone",
            address="10.203.71.3/32",
            public=SECRET,
            psk=SECRET,
            header=SECRET,
            reopened=False,
        )
        with (
            patch("entry_mode.rpc", return_value=replies) as remote,
            patch(
                "entry_mode.subprocess.check_output",
                return_value=json.dumps({"private": SECRET, "public": SECRET}).encode(),
            ) as gen,
        ):
            guest = profile_for(Mock(), P, self.root, self.root, self.folder, "Anna Phone")
            path = export_for_sharing(guest)
            self.assertEqual(path.name, "Anna Phone.conf")
            self.assertIn("192.0.2.1:1235", path.read_text())
            same = profile_for(
                Mock(), P, self.root, self.root, self.folder, "Anna Phone", expected=SECRET
            )
            self.assertTrue(remote.call_args.kwargs["existing"])
            self.assertEqual(same.path.read_bytes(), path.read_bytes())
            self.assertEqual(gen.call_count, 1)
            with self.assertRaises(ValueError):
                profile_for(
                    Mock(), P, self.root, self.root, self.folder, "Anna Phone", expected="wrong"
                )
            cleanup_guest(
                self.root,
                dict(P, folder=str(self.folder)),
                {"name": "Anna Phone", "public": SECRET},
            )
            self.assertFalse(path.exists())
            self.assertFalse(same.path.exists())
            with self.assertRaises(ValueError):
                profile_for(
                    Mock(), P, self.root, self.root, self.folder, "Anna Phone", expected=SECRET
                )
            self.assertEqual(gen.call_count, 1)

    def test_backup_includes_keys_and_owner_files_without_reusing_an_external_path(self):
        marker = self.folder / ".vpn-entry-pair"
        marker.write_text(PAIR)
        (self.folder / "A-AmneziaVPN.conf").write_text("owner")
        key = self.root / "entry-keys" / PAIR / ("a" * 64 + ".json")
        key.parent.mkdir(parents=True)
        key.write_text("key")
        files = gather(self.root, None)
        self.assertIn(key.relative_to(self.root).as_posix(), files)
        self.assertIn(PAIR + "/direct-profiles/A-AmneziaVPN.conf", files)
        name = pointer(self.root, HOSTS).relative_to(self.root).as_posix()
        portable = base64.b64decode(files[name])
        self.assertNotIn("folder", json.loads(portable))
        self.assertEqual(json.loads(backup_data(name, portable))["pair"], PAIR)

    def test_routing_report_keeps_the_two_topologies_distinct(self):
        import gzip

        cache = self.root / "cache/countries"
        cache.mkdir(parents=True)
        with gzip.open(cache / "2026-11.csv.gz", "wt") as f:
            f.write("1.1.1.1,1.1.1.1,RU\n8.8.8.8,8.8.8.8,US\n")
        data = {
            "month": "2026-11",
            "addresses": [dict(ip="1.1.1.1", exit="A"), dict(ip="8.8.8.8", exit="B")],
        }
        direct = route_report("example.com", data, self.root, True)
        self.assertIn("Device → A → Site", direct)
        self.assertIn("Device → A → B → Site", direct)
        self.assertIn("VPN ends at A", direct)
        self.assertNotIn("A → B → A", direct)
        self.assertIn("Device → A → B → A → Site", route_report("example.com", data, self.root))

    def test_ssh_uses_a_read_only_fallback_before_a_mutation(self):
        from entry_mode import rpc

        host = Mock(entry_ready=False, jump_via=None)
        host.execute.side_effect = [b"", OSError("connection lost")]
        with self.assertRaises(OSError):
            rpc(host, PAIR, "revoke", name="Anna Phone", public=SECRET)
        self.assertEqual(host.execute.call_count, 2)
        first, action = host.execute.call_args_list
        self.assertEqual(first.args, ("true", b""))
        self.assertTrue(first.kwargs["retry_read"])
        self.assertIs(first.kwargs["via"], host.entry_via)
        self.assertFalse(action.kwargs.get("retry_read", False))

    @unittest.skipIf(os.name == "nt", "Linux server code runs on Ubuntu")
    def test_failed_live_revoke_keeps_the_device_available_for_retry(self):
        import entry_node as node

        row = {"name": "Anna Phone", "public": SECRET, "owner": False, "slot": 3}
        peers = {"anna phone": row}
        req = {"action": "revoke", "name": row["name"], "public": SECRET}
        with (
            patch.object(node, "cfg", return_value=peers),
            patch.object(Path, "exists", return_value=True),
            patch.object(node, "save_peers") as save,
            patch.object(node, "call", side_effect=[OSError("temporary failure"), None]),
        ):
            with self.assertRaises(OSError):
                node.peer_action(dict(P, role="A"), req)
            save.assert_not_called()
            self.assertIn("anna phone", peers)
            self.assertTrue(node.peer_action(dict(P, role="A"), req)["revoked"])
            save.assert_called_once()
            self.assertNotIn("anna phone", peers)

    @unittest.skipIf(os.name == "nt", "Linux server code runs on Ubuntu")
    def test_foreign_policy_has_an_unreachable_default_even_without_a_peer(self):
        import entry_net as net
        from contextlib import nullcontext

        fake_p = {"role": "A", "gw4": "192.0.2.254", "gw6": "2001:db8::ff", "wan": "eth0", **P}

        def reply(*argv, **kwargs):
            return Mock(returncode=0, stdout="[]" if "-j" in argv else "")

        with (
            patch.object(net, "NET", self.root / "runtime"),
            patch.object(net, "nft_table", return_value=False),
            patch.object(net, "firewall", return_value=""),
            patch.object(net, "country_lock", return_value=nullcontext()),
            patch.object(net, "compat"),
            patch.object(net, "call", side_effect=reply) as run,
        ):
            net.net_up(fake_p)
        for family in ("-4", "-6"):
            run.assert_any_call(
                "ip",
                family,
                "route",
                "add",
                "unreachable",
                "default",
                "metric",
                "32000",
                "table",
                net.FOREIGN,
            )
        self.assertNotIn("flush ruleset", (ROOT / "templates/entry-A.nft").read_text())
