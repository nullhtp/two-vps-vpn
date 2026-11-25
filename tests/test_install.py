import configparser
from contextlib import nullcontext, redirect_stdout
import ipaddress
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, MagicMock, patch
from types import SimpleNamespace
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from configs import render, units
from cli import verify_clients
from plan import fresh, legacy, pair_id
from profiles import active_amnezia, export, has_address, mac_uplink
from transport import network_failure


def host(role):
    number = 1 if role == "a" else 2
    v4 = f"192.0.2.{number}"
    v6 = f"2001:db8::{number}"
    return dict(
        machine=role * 32,
        systemd=True,
        tun=True,
        arch="x86_64",
        os={"ID": "ubuntu", "VERSION_ID": '"24.04"'},
        foreign_dir=False,
        foreign_units=False,
        table=False,
        occupied={},
        addresses={"eth0": [{"local": addr, "scope": "global"} for addr in (v4, v6)]},
        selected={"4": {"dev": "eth0", "prefsrc": v4}, "6": {"dev": "eth0", "prefsrc": v6}},
        ports={"tcp": [], "udp": []},
        routes={"4": [], "6": [{"dst": "default", "dev": "eth0", "gateway": "2001:db8::ff"}]},
        legacy_present=False,
        legacy=None,
    )


class InstallerTest(unittest.TestCase):
    def test_only_network_failures_trigger_the_ssh_jump(self):
        self.assertTrue(network_failure(b"Connection timed out during banner exchange"))
        self.assertFalse(network_failure(b"Host key verification failed"))
        self.assertFalse(network_failure(b"Permission denied (publickey)"))

    def test_mac_uses_physical_network_and_recognizes_the_gui(self):
        network = SimpleNamespace(stdout="Network interfaces: utun8 en1\n")
        interfaces = SimpleNamespace(
            stdout="utun4: flags=123\n    inet 10.91.73.2 --> 10.91.73.2\n"
        )
        with (
            patch("profiles.platform.system", return_value="Darwin"),
            patch("profiles.subprocess.run", side_effect=[network, interfaces]),
        ):
            self.assertEqual(mac_uplink(), "en1")
            self.assertEqual(active_amnezia(), "utun4")

    def test_unavailable_tcp_does_not_skip_udp_check(self):
        server = MagicMock()
        server.read.return_value = []
        server.observe_ingress.side_effect = lambda *args: nullcontext()
        flags = SimpleNamespace(active_interface=None, ipv6=False)
        with (
            patch("cli.active_amnezia", return_value=None),
            patch("cli.mac_uplink", return_value=None),
            patch("cli.xray", side_effect=RuntimeError("timeout")),
            patch("cli.amnezia") as udp,
        ):
            with self.assertRaisesRegex(RuntimeError, "A / Xray"), redirect_stdout(io.StringIO()):
                verify_clients([None, server], {}, "new", flags, None, None)
        udp.assert_called_once()

    def test_ip_check_uses_whole_addresses(self):
        self.assertFalse(has_address(b"192.0.2.111", "192.0.2.11"))
        self.assertTrue(has_address(b"<p>192.0.2.11</p>", "192.0.2.11"))
        self.assertTrue(has_address(b"<b>2001:db8:0::1</b>", "2001:db8::1"))

    def setUp(self):
        self.a, self.b = host("a"), host("b")
        self.args = SimpleNamespace(
            a_v4=None, a_v6=None, b_v4=None, b_v6=None, a_gateway=None, sni="example.org"
        )

    def plan(self):
        return fresh(self.a, self.b, self.args, self.fail)

    def test_ports_preserve_an_existing_listener(self):
        self.a["ports"]["tcp"] = [443, 8443]
        self.b["ports"]["udp"] = [1234, 51873]
        p = self.plan()
        self.assertEqual((p["atcp"], p["btcp"]), (9443, 443))
        self.assertEqual((p["audp"], p["budp"], p["site"]), (1234, 51234, 51874))

    def test_provider_address_is_only_added_to_a(self):
        self.a["addresses"]["eth0"].pop()
        self.a["selected"]["6"] = {}
        self.args.a_v6 = "2001:db8:42::7/48"
        self.args.a_gateway = "2001:db8:42::1"
        p = self.plan()
        self.assertTrue(p["add_v6"] and p["add_peer_route"])
        self.assertEqual(
            (p["a6"], p["a_prefix"], p["gateway"]), ("2001:db8:42::7", 48, "2001:db8:42::1")
        )

    def test_provider_retry_only_requests_the_missing_value(self):
        from issues import ProviderSettingsError

        self.args.command = "setup"
        self.a["addresses"]["eth0"].pop()
        self.a["selected"]["6"] = {}
        self.a["routes"]["6"] = []
        for answers, missing in ((["2001:db8:42::7", ""], "prefix"), (["48", ""], "gateway")):
            ask = Mock(side_effect=answers)
            with self.assertRaises(ProviderSettingsError) as failure:
                fresh(self.a, self.b, self.args, ask)
            self.assertEqual((failure.exception.role, failure.exception.field), ("A", missing))
            self.assertEqual(ask.call_count, 2)
        last = Mock(return_value="2001:db8:42::1")
        plan = fresh(self.a, self.b, self.args, last)
        self.assertEqual(last.call_count, 1)
        self.assertEqual(
            (plan["a6"], plan["a_prefix"], plan["gateway"]),
            ("2001:db8:42::7", 48, "2001:db8:42::1"),
        )

    def test_same_machine_or_overlapping_route_is_rejected(self):
        with self.assertRaises(ValueError):
            pair_id(self.a, self.a)
        self.b["routes"]["4"].append({"dst": "10.91.73.2/32"})
        with self.assertRaisesRegex(ValueError, "overlaps"):
            self.plan()

    def test_original_installation_is_recognized_only_as_a_pair(self):
        p = self.plan()
        self.a.update(
            legacy_present=True,
            legacy=dict(
                role="A", **{k: p[k] for k in ("a4", "a6", "b6", "atcp", "btcp", "audp", "budp")}
            ),
        )
        with self.assertRaises(ValueError):
            legacy(self.a, self.b)
        self.b.update(legacy_present=True, legacy={"role": "B"})
        self.assertEqual(legacy(self.a, self.b)["b4"], p["b4"])

    def test_templates_have_no_missing_parameters(self):
        p = self.plan()
        values = {key.upper(): value for key, value in p.items()}
        values.update(
            IF4="eth0", IF6="eth0", WANS='"eth0"', CLIENT_EXITS='"eth0", "tvsite0"', LOAD_STREAM=""
        )
        values.update(WAN="eth0", USERUDP=1235)
        for path in (ROOT / "templates").iterdir():
            self.assertNotRegex(render(path.read_text(), values), r"@[A-Z0-9_]+@")
        self.assertIn("RuntimeDirectory=two-vps-relay", units("A")["two-vps-relay.service"])
        self.assertIn("two-vps-country.timer", units("B"))

    def test_export_separates_the_gui_profile_and_keeps_files_private(self):
        p = self.plan()
        server = {
            key: "unit-test-placeholder"
            for key in ("header", "public", "psk", "uuid", "reality_public", "sid", "path")
        }
        with tempfile.TemporaryDirectory() as temp:
            dest = Path(temp) / "profiles"
            export(dest, p, {"private": "unit-test-placeholder"}, server)
            self.assertEqual(dest.stat().st_mode & 0o777, 0o700)
            self.assertEqual(len(list(dest.iterdir())), 6)
            for path in dest.iterdir():
                self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            for role in ("A", "B"):
                for suffix, expected in (("AmneziaVPN", [4]), ("AWG31", [4, 6])):
                    cfg = configparser.ConfigParser()
                    cfg.read(dest / f"{role}-{suffix}.conf")
                    assigned = cfg["Interface"]["Address"].split(", ")
                    self.assertEqual(
                        [ipaddress.ip_interface(x).version for x in assigned], expected
                    )
                    self.assertEqual(cfg["Peer"]["Endpoint"], f"{p[role.lower() + '4']}:1234")
                uri = urlsplit((dest / f"{role}-Xray.txt").read_text().strip())
                self.assertEqual((uri.hostname, uri.port), (p[role.lower() + "4"], 443))


if __name__ == "__main__":
    unittest.main()
