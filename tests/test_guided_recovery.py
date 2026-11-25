"""Regression checks for Home, targeted retries, privacy and the application updater."""

import hashlib
import io
import json
import ssl
import sys
import tarfile
import tempfile
import unittest
from contextlib import contextmanager, redirect_stdout
from pathlib import Path
from unittest.mock import Mock, patch
from urllib.request import Request

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import app_release
import app_update
from diagnostics import diagnose
from home import home_view, read_check, record_check
from issues import ProviderSettingsError, support_text
from recovery_ui import preview_copy
from setup_wizard import SetupSteps, StepStopped
from terminal_ui import read_report


class GuidedRecovery(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.hosts = dict(a="user@entry", b="user@exit", a_port=22, b_port=22)

    def test_home_keeps_checks_per_pair_and_records_where_and_when(self):
        self.assertEqual(home_view({}, {}, "Darwin")[:2], (4, "Set up my VPN"))
        self.assertIn("No checks", home_view(self.hosts, {})[2])
        with patch("home.time.time", return_value=1700000000):
            record_check(self.root, self.hosts, "servers", True)
            record_check(self.root, self.hosts, "connection", False)
        checks = read_check(self.root, self.hosts)
        primary, _, text = home_view(self.hosts, checks, "Darwin")
        self.assertEqual(primary, 5)
        for phrase in (
            "Servers · Passed",
            "VPN connection · Needs attention",
            "Checked from this Mac",
            "2023",
        ):
            self.assertIn(phrase, text)
        self.assertEqual(read_check(self.root, dict(self.hosts, b_port=2222)), {})
        record_check(self.root, self.hosts, "connection", True)
        self.assertEqual(home_view(self.hosts, read_check(self.root, self.hosts))[0], 0)

    def test_tls_keeps_ingress_evidence_and_only_safe_fields_are_shareable(self):
        @contextmanager
        def observe(role, seen):
            try:
                yield
            finally:
                seen[role] = True

        hosts = [
            Mock(observe_ingress=lambda p, proto, seen, role=r: observe(role, seen)) for r in "AB"
        ]
        for name in ("A-Xray.txt", "A-AmneziaVPN.conf"):
            (self.root / name).touch()
        error = ssl.SSLCertVerificationError("private-operator-token")
        with (
            patch("diagnostics.verify_endpoint"),
            patch("diagnostics.mac_uplink"),
            patch("diagnostics.active_amnezia", return_value=None),
            patch("diagnostics.xray", side_effect=error),
            patch("diagnostics.amnezia", side_effect=error),
            redirect_stdout(io.StringIO()),
        ):
            rows = diagnose(hosts, {}, self.root, self.root, [])
        for row in rows:
            self.assertEqual(row["code"], "certificate")
            self.assertEqual(row["seen"], dict(A=True, B=True))
            self.assertFalse(row["https"])
            row["detail"] = "PRIVATEKEY=hidden"
            row["file"] = "vless://secret"
        output = support_text(
            rows,
            versions={
                "Xray on B": "v1.2.3",
                "AmneziaWG on B": "private-key",
                "login": "private-user",
            },
        )
        for wanted in (
            "Xray on B · v1.2.3",
            "Entry A · observed",
            "IPv6 at B · observed",
            "certificate",
            "HTTPS and exits · failed",
        ):
            self.assertIn(wanted, output)
        for hidden in ("private", "PRIVATEKEY", "vless:", str(self.root)):
            self.assertNotIn(hidden, output)

    def test_clipboard_requires_preview_to_the_end_and_explicit_choice(self):
        screen = Mock()
        screen.dimensions.return_value = (40, 16)
        viewed = []

        def page(title, actions, description, **kwargs):
            viewed.append(description)
            return actions.index("Copy this text" if "Copy this text" in actions else "Next page")

        screen.choose.side_effect = page
        text = "\n".join("line " + str(i) for i in range(12))
        self.assertTrue(read_report(screen, "Preview", text, "Copy this text"))
        self.assertEqual("\n".join(viewed), text)
        with patch("recovery_ui.copy_text") as clipboard:
            screen.choose.side_effect = lambda title, actions, *args, **kwargs: actions.index(
                "Back"
            )
            preview_copy(screen, "Preview", text)
            clipboard.assert_not_called()

    def test_provider_can_copy_correct_role_and_retry_only_this_step(self):
        screen = Mock()
        screen.choose.side_effect = [1, 0]
        steps = SetupSteps(screen, self.hosts)
        job = Mock(
            side_effect=[ProviderSettingsError("B", "address", "Missing IPv6 on B"), "working"]
        )
        with patch("setup_wizard.preview_copy") as preview:
            self.assertEqual(steps.run(2, job, "network"), "working")
        self.assertEqual(job.call_count, 2)
        msg = preview.call_args.args[-1]
        self.assertIn("server B, exit", msg)
        self.assertNotIn("user@", msg)
        screen.choose.side_effect = [None]
        with self.assertRaises(StepStopped):
            steps.run(
                2, Mock(side_effect=ProviderSettingsError("A", "gateway", "missing")), "network"
            )


def release_info(label, tag, archive):
    name = app_release.archive_name(label)
    digest = hashlib.sha256(archive).hexdigest()
    sums = (digest + "  " + name + "\n").encode()
    blobs = {11: archive, 12: sums}
    files = [
        {
            "name": n,
            "state": "uploaded",
            "id": i,
            "size": len(blobs[i]),
            "digest": "sha256:" + hashlib.sha256(blobs[i]).hexdigest(),
        }
        for n, i in ((name, 11), ("SHA256SUMS", 12))
    ]
    data = dict(
        tag_name=tag,
        draft=False,
        prerelease=False,
        body="Updates\n\x1b]52;unsafe\x07",
        assets=files,
    )
    return data, blobs


class LocalGitHub(app_release.GitHub):
    def __init__(self, label, tag, archive):
        self.metadata, self.blobs = release_info(label, tag, archive)

    def open(self, path, accept):
        return io.BytesIO(
            json.dumps(self.metadata).encode()
            if path == "latest"
            else self.blobs[int(path.split("/")[-1])]
        )


class AppMaintenance(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.label = "Linux-x64"
        patcher = patch("app_update.platform_label", return_value=self.label)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.manager = app_update.AppUpdates(self.root, "v1.0.0")

    def archive(self, malicious=None):
        output = io.BytesIO()
        with tarfile.open(fileobj=output, mode="w:gz") as bundle:
            for name in ["VPN-Access-Linux-x64/VPNAccess"] + ([malicious] if malicious else []):
                item = tarfile.TarInfo(name)
                item.size = 3
                bundle.addfile(item, io.BytesIO(b"exe"))
        return output.getvalue()

    def test_checksum_activation_and_offline_rollback(self):
        github = LocalGitHub(self.label, "v1.1.0", self.archive())
        release = github.latest(self.label)
        self.assertNotIn("\x1b", release.notes)
        with patch(
            "app_update.subprocess.run", return_value=Mock(returncode=0, stdout=b"v1.1.0\n")
        ) as runner:
            self.manager.apply(github, release, "v1.0.0")
            self.assertEqual(runner.call_count, 2)
            with self.assertRaisesRegex(ValueError, "already selected"):
                self.manager.apply(github, release, "v1.0.0")
        self.assertEqual(self.manager.checked(self.manager.state()["active"]).read_bytes(), b"exe")
        self.assertEqual(self.manager.rollback(), "v1.0.0")
        self.assertEqual(self.manager.state(), {"active": None})

    def test_damage_and_replaced_release_are_rejected_before_execution(self):
        github = LocalGitHub(self.label, "v1.1.0", self.archive())
        release = github.latest(self.label)
        with patch("app_update.subprocess.run") as runner:
            github.blobs[11] = b"bad"
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                self.manager.apply(github, release, "v1.0.0")
            github.metadata["tag_name"] = "v1.2.0"
            with self.assertRaisesRegex(ValueError, "release changed"):
                self.manager.apply(github, release, "v1.0.0")
            runner.assert_not_called()
        self.assertFalse(self.manager.pointer.exists())
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            app_release.verify_manifest(b"", release)

    def test_unsafe_archive_and_failed_selftest_leave_selection_untouched(self):
        malicious = LocalGitHub(self.label, "v1.1.0", self.archive("../../bad"))
        with self.assertRaisesRegex(ValueError, "unexpected files"):
            self.manager.apply(malicious, malicious.latest(self.label), "v1.0.0")
        github = LocalGitHub(self.label, "v1.1.0", self.archive())
        with patch("app_update.subprocess.run", return_value=Mock(returncode=1)):
            with self.assertRaisesRegex(ValueError, "startup"):
                self.manager.apply(github, github.latest(self.label), "v1.0.0")
        self.assertFalse(self.manager.pointer.exists())

    def test_token_stays_on_github_api_and_unstable_versions_are_refused(self):
        redirect = app_release.AssetRedirect()
        req = Request(app_release.API + "assets/11", headers={"Authorization": "Bearer example"})
        next_req = redirect.redirect_request(
            req, None, 302, "Found", {}, "https://release-assets.githubusercontent.com/example"
        )
        self.assertFalse(next_req.has_header("Authorization"))
        with self.assertRaises(ValueError):
            redirect.redirect_request(req, None, 302, "Found", {}, "https://unrelated.example/file")
        data, _ = release_info(self.label, "v1.1.0", self.archive())
        for kind in ("prerelease", "draft"):
            with self.assertRaises(ValueError):
                app_release.from_metadata(dict(data, **{kind: True}), self.label)
