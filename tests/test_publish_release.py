"""Regression tests for partial releases and writes accepted before a gateway error."""

import copy
import hashlib
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch
from urllib.error import HTTPError

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import publish_release as publisher

TAG, SHA = "v1.3.0", "c" * 40


class ReleaseAPI:
    repo = "owner/repo"

    def __init__(self):
        self.release = None
        self.payloads = {}
        self.writes = []
        self.lose_response = set()
        self.hidden_reads = 0
        self.tag_sha = SHA
        self.run = dict(
            path=".github/workflows/release.yml",
            event="workflow_dispatch",
            status="completed",
            head_repository={"full_name": self.repo},
            head_sha=SHA,
            head_branch=TAG,
        )

    def find(self, tag):
        if self.release and self.hidden_reads:
            self.hidden_reads -= 1
            return None
        return copy.deepcopy(self.release)

    def asset(self, name, data):
        number = max(self.payloads, default=100) + 1
        self.payloads[number] = data
        return dict(
            id=number,
            name=name,
            state="uploaded",
            size=len(data),
            digest="sha256:" + hashlib.sha256(data).hexdigest(),
        )

    def request(self, path, *, method="GET", accept=None):
        if path.startswith("contents/"):
            assert path.endswith("?ref=" + SHA)
            return b"Tagged release notes"
        number = int(path.removeprefix("releases/assets/"))
        if method == "DELETE":
            self.writes.append(("delete", number))
            self.release["assets"] = [r for r in self.release["assets"] if r["id"] != number]
            return b""
        return self.payloads[number]

    def json(self, path, *, method="GET", body=None, file=None):
        if method == "GET":
            if path.startswith("commits/refs%2Ftags%2F"):
                return {"sha": self.tag_sha}
            if path == "actions/runs/123":
                return self.run
            assert path == "releases/17"
            return copy.deepcopy(self.release)
        if path == "releases":
            assert not self.release, "Duplicate draft creation"
            self.release = dict(
                id=17, prerelease=False, html_url="github:release", assets=[], **body
            )
            operation = "create"
        elif file is not None:
            assert path == "releases/17/assets?name=" + file.name and self.release["draft"]
            assert all(r["name"] != file.name for r in self.release["assets"]), "Duplicate upload"
            self.release["assets"].append(self.asset(file.name, file.read_bytes()))
            operation = file.name
        else:
            assert method == "PATCH" and path == "releases/17" and self.release["draft"]
            assert len(self.release["assets"]) == 7
            self.release.update(body)
            operation = "publish"
        self.writes.append(operation)
        if operation in self.lose_response:
            self.lose_response.remove(operation)
            raise HTTPError("https://api.github.com", 502, "gateway", {}, None)
        return copy.deepcopy(self.release)


class PublicationTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        for name in publisher.ARCHIVES:
            data = name.encode()
            (self.folder / name).write_bytes(data)
            (self.folder / (name + ".sha256")).write_bytes(
                f"{hashlib.sha256(data).hexdigest()}  {name}\r\n".encode()
            )
        self.api = ReleaseAPI()
        sleep = patch.object(publisher.time, "sleep")
        self.addCleanup(sleep.stop)
        sleep.start()

    def publish(self):
        publisher.publish(self.api, TAG, SHA, self.folder)

    def test_lost_create_upload_and_publish_responses_do_not_duplicate_writes(self):
        self.api.hidden_reads = 1
        self.api.lose_response = {"create", publisher.ARCHIVES[1], "publish"}
        self.publish()
        self.assertEqual(
            sorted(self.api.writes),
            sorted(["create", "publish", publisher.MANIFEST, *publisher.ARCHIVES]),
        )
        self.api.writes.clear()
        self.publish()
        self.assertEqual(self.api.writes, [])

    def test_failed_create_without_a_draft_is_retried_after_reconciliation(self):
        original = self.api.json
        attempts = []

        def intermittent(path, **kwargs):
            if path == "releases":
                attempts.append(path)
                if len(attempts) == 1:
                    raise HTTPError("https://api.github.com", 500, "gateway", {}, None)
            return original(path, **kwargs)

        clock = iter(range(100, 1000, 30))
        with (
            patch.object(self.api, "json", intermittent),
            patch.object(publisher.time, "monotonic", side_effect=lambda: next(clock)),
        ):
            self.publish()
        self.assertEqual(len(attempts), 2)
        self.assertFalse(self.api.release["draft"])

    def test_partial_draft_recovers_only_missing_or_empty_starter_assets(self):
        self.publish()
        release = self.api.release
        release["draft"] = True
        kept, starter = release["assets"][:2]
        release["assets"] = [kept, dict(starter, state="starter", size=0, digest=None)]
        self.api.writes.clear()
        self.publish()
        self.assertIn(("delete", starter["id"]), self.api.writes)
        self.assertNotIn(kept["name"], self.api.writes)
        self.assertNotIn("create", self.api.writes)
        self.assertIn(kept, self.api.release["assets"])

    def test_existing_manifest_with_windows_line_endings_and_a_different_order(self):
        self.publish()
        rows = self.api.release["assets"]
        i = next(i for i, r in enumerate(rows) if r["name"] == publisher.MANIFEST)
        raw = (self.folder / publisher.MANIFEST).read_bytes()
        legacy = b"\r\n".join(reversed(raw.splitlines())) + b"\r\n"
        rows[i] = self.api.asset(publisher.MANIFEST, legacy)
        self.api.writes.clear()
        self.publish()
        self.assertFalse(self.api.writes)
        rows[i] = self.api.asset(publisher.MANIFEST, legacy.replace(b"VPN-Access-", b"Bad-", 1))
        with self.assertRaisesRegex(ValueError, "different builds"):
            self.publish()
        self.assertFalse(self.api.writes)

    def test_published_or_conflicting_assets_are_never_mutated(self):
        self.publish()
        complete = copy.deepcopy(self.api.release["assets"])
        self.api.writes.clear()
        for draft, rows in (
            (False, complete[:-1]),
            (False, [self.api.asset(publisher.ARCHIVES[0], b"other")]),
            (True, [self.api.asset(publisher.ARCHIVES[0], b"other")]),
            (True, [self.api.asset("unexpected.txt", b"extra")]),
        ):
            with self.subTest(draft=draft, rows=len(rows)):
                self.api.release.update(draft=draft, assets=rows)
                with self.assertRaises(ValueError):
                    self.publish()
                self.assertFalse(self.api.writes)

    def test_incomplete_or_corrupt_builds_fail_before_any_remote_writes(self):
        first = self.folder / publisher.ARCHIVES[0]
        first.write_bytes(b"bad")
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.publish()
        first.unlink()
        with self.assertRaisesRegex(ValueError, "six platform archives"):
            self.publish()
        self.assertFalse(self.api.writes)

    def test_source_must_be_the_matching_tag_build_from_this_repository(self):
        self.assertEqual(publisher.source(self.api, "123", "refs/heads/main", "main"), (TAG, SHA))
        with patch.dict(os.environ, GITHUB_SHA=SHA):
            self.assertEqual(publisher.source(self.api, "", "refs/tags/" + TAG, "main"), (TAG, SHA))
        for changed in (
            {"event": "pull_request"},
            {"head_repository": {"full_name": "fork/repo"}},
            {"head_sha": "a" * 40},
            {"path": ".github/workflows/other.yml"},
            {"status": "in_progress"},
            {"head_branch": "main"},
        ):
            with (
                self.subTest(changed=changed),
                patch.dict(self.api.run, changed),
                self.assertRaises(ValueError),
            ):
                publisher.source(self.api, "123", "refs/heads/main", "main")
        with self.assertRaises(ValueError):
            publisher.source(self.api, "123", "refs/heads/some-branch", "main")

    def test_draft_lookup_checks_all_pages_and_surfaces_duplicates(self):
        client = publisher.GitHub.__new__(publisher.GitHub)
        target = {"tag_name": TAG, "draft": True, "id": 1}
        missing = HTTPError("https://api.github.com", 404, "missing", {}, None)
        page = [{"tag_name": "older"}] * 99 + [target]
        client.json = Mock(side_effect=[missing, page, []])
        self.assertEqual(client.find(TAG), target)
        client.json = Mock(side_effect=[missing, page, [dict(target, id=2)]])
        with self.assertRaisesRegex(ValueError, "Multiple releases"):
            client.find(TAG)
