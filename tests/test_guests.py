import base64
import copy
from contextlib import redirect_stdout
import ipaddress
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from guest_node import (
    Guests,
    config,
    label,
    peer_networks,
    render_config,
    select_pool,
    split_config,
)
from guests import guest_profile, manage


def test_key(n):
    return base64.b64encode(bytes([n]) * 32).decode()


class GuestTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.owner = test_key(1)
        self.server = test_key(2)
        self.original = (
            "[Interface]\nPrivateKey = "
            + test_key(3)
            + "\nListenPort = 1234\nJc = 5\nHeaderProtectionKey = "
            + test_key(4)
            + "\n\n# admin peer\n[Peer]\nPublicKey = "
            + self.owner
            + "\nAllowedIPs = 10.91.73.2/32, fd6c:9a87:735e::2/128\n"
        )
        self.file = self.folder / "awg.conf"
        self.file.write_text(self.original)
        self.live = peer_networks(self.original)
        self.psk = 70

    def run_node(self, action, name="Ира Телефон", public=None):
        node = Guests.__new__(Guests)
        node.path = self.file
        node.backups = self.folder / "backups"
        node.awg, node.iface = Path("/example/awg"), "pvawg0"
        node.original = self.file.read_text()
        node.before, node.records, node.after = split_config(node.original)
        node.unmanaged = peer_networks(node.before + node.after)
        node.live = lambda: copy.deepcopy(self.live)
        node.firewall_pool = lambda live, exit_ip: ipaddress.ip_network("10.91.73.128/25")

        def call(awg, action, *args, data=None):
            if action == "show":
                return {"listen-port": "1234", "public-key": self.server}[args[1]]
            if action == "pubkey":
                return self.server
            if action == "genpsk":
                self.psk += 1
                return test_key(self.psk)
            if action == "set":
                self.assertEqual(args[:2], ("pvawg0", "peer"))
                if args[3] == "remove":
                    self.live.pop(args[2], None)
                else:
                    self.assertEqual(args[3:6], ("preshared-key", "/dev/stdin", "allowed-ips"))
                    self.assertEqual(len(base64.b64decode(data.strip())), 32)
                    self.live[args[2]] = [ipaddress.ip_network(args[6])]
                return ""
            self.fail(f"Unexpected call {action}")

        with patch("guest_node.capture", side_effect=call):
            return node.process(
                dict(action=action, name=name, public=public, port=1234, exit="192.0.2.2")
            )

    def test_two_devices_and_individual_revocation(self):
        first, second = test_key(11), test_key(12)
        one = self.run_node("share", public=first)
        self.assertEqual(self.run_node("share", name="ира телефон", public=first), one)
        two = self.run_node("share", name="Ира ноутбук", public=second)
        self.assertNotEqual(one["ip"], two["ip"])
        self.assertNotEqual(one["psk"], two["psk"])
        original_second = self.live[second]
        self.run_node("revoke", public=first)
        self.assertNotIn(first, self.live)
        self.assertEqual(self.live[second], original_second)
        self.assertEqual(self.run_node("list")["names"], ["Ира ноутбук"])
        self.assertFalse(self.run_node("revoke", public=None)["revoked"])
        self.assertEqual(self.live[self.owner], peer_networks(self.original)[self.owner])
        self.assertTrue(self.file.read_text().startswith(self.original))
        with self.assertRaises(ValueError):
            self.run_node("share", public=first)
        replacement = self.run_node("share", public=test_key(13))
        self.assertNotEqual(replacement["psk"], one["psk"])
        with self.assertRaises(ValueError):
            self.run_node("revoke", public=first)

    def test_resume_after_lost_ssh_response(self):
        pub = test_key(18)
        expected = self.run_node("share", public=pub)
        self.live.pop(pub)
        self.assertEqual(self.run_node("share", public=pub), expected)
        old_live = self.live[pub]
        self.run_node("revoke", public=pub)
        self.live[pub] = old_live  # The persistent change finished before the runtime removal.
        self.run_node("revoke", public=None)
        self.assertNotIn(pub, self.live)

    def test_foreign_keys_and_names(self):
        self.run_node("share", public=test_key(20))
        saved = self.file.read_bytes()
        for candidate in (self.owner, test_key(21)):
            with self.assertRaises(ValueError):
                self.run_node("share", public=candidate)
        self.assertEqual(self.file.read_bytes(), saved)
        for invalid in ("", "../ключ", "Анна/Телефон", "-a", "я" * 49):
            with self.assertRaises(ValueError):
                label(invalid)
        self.assertEqual(label("  Анна   iPhone  "), "Анна iPhone")

    def test_keep_unrelated_peers_and_pick_free_subnet(self):
        target = select_pool(None, [ipaddress.ip_network("10.91.73.200/32")])
        self.assertEqual(str(target), "10.91.73.64/26")
        with self.assertRaises(ValueError):
            select_pool(target, [ipaddress.ip_network("10.91.73.65/32")])
        entry = dict(name="Alice", public=test_key(5), ip="10.91.73.129/32", psk=test_key(6))
        text = render_config(self.original, {"alice": entry}, "# after\n")
        self.assertEqual(split_config(text), (self.original, {"alice": entry}, "# after\n"))
        with self.assertRaises(ValueError):
            split_config(text.replace("AllowedIPs = 10.91.73.129/32", "AllowedIPs = 10.91.73.0/24"))

    def test_file_contains_one_device_and_no_admin_identity(self):
        device_key = test_key(99)
        guest = self.run_node("share", public=test_key(23))
        text = guest_profile("192.0.2.1:1234", device_key, guest)
        profile = config(text)
        self.assertEqual(profile["Peer"]["Endpoint"], "192.0.2.1:1234")
        self.assertEqual(profile["Interface"]["Address"], "10.91.73.129/32")
        self.assertEqual(profile["Interface"]["PrivateKey"], device_key)
        self.assertEqual(profile["Peer"]["PresharedKey"], guest["psk"])
        self.assertNotIn(self.owner, text)
        self.assertNotIn(test_key(3), text)

    def test_owner_can_list_and_revoke_without_the_issuing_mac(self):
        device = "Ann Work"
        public, private = test_key(41), test_key(42)
        state = self.folder / "state"
        state.mkdir(mode=0o700)
        second_mac = self.folder / "second"
        second_mac.mkdir(mode=0o700)
        info = {"machine": "server-b", "owned": None, "legacy": {"role": "B"}}

        def request(script, payload, *, retry):
            req = json.loads(payload)
            if req["action"] == "keygen":
                return {"private": private, "public": public}
            return self.run_node(req["action"], req["name"] or device, req.get("public"))

        remote = Mock()
        remote.read.side_effect = request
        args = SimpleNamespace(command="share", device=device, finder=False)
        output = io.StringIO()
        with redirect_stdout(output):
            manage(
                remote,
                info,
                args,
                state,
                {},
                self.fail,
                {"a4": "192.0.2.1", "b4": "192.0.2.2", "audp": 1234, "budp": 1234},
            )
            file = next(state.glob("access/*/profiles/*/VPN.conf"))
            self.assertEqual(file.stat().st_mode & 0o777, 0o600)
            args.command = "users"
            manage(remote, info, args, second_mac, {}, self.fail)
            args.command = "revoke"
            manage(remote, info, args, second_mac, {}, self.fail)
        self.assertNotIn(public, self.live)
        self.assertIn(self.owner, self.live)
        self.assertIn(device, output.getvalue())
        self.assertNotIn(private, output.getvalue())
