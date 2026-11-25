"""Publish one complete set of native builds. Reconcile GitHub state after an interrupted write."""

import hashlib
import json
import os
import re
import sys
import time
from http.client import IncompleteRead
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

ARCHIVES = sorted(
    f"VPN-Access-{system}-{arch}{ext}"
    for system, ext in (("Linux", ".tar.gz"), ("macOS", ".tar.gz"), ("Windows", ".zip"))
    for arch in ("arm64", "x64")
)
MANIFEST = "SHA256SUMS"


class Pending(RuntimeError):
    """GitHub has not yet confirmed a change."""


def retry(operation):
    for delay in (0, 3, 8, 16, 30, 45):
        if delay:
            time.sleep(delay)
        try:
            return operation()
        except HTTPError as exc:
            if exc.code not in (408, 409, 422, 429) and not 500 <= exc.code < 600:
                raise
            reason = f"HTTP {exc.code}"
        except (
            Pending,
            URLError,
            TimeoutError,
            ConnectionError,
            IncompleteRead,
            json.JSONDecodeError,
        ) as exc:
            reason = str(exc)
        if delay == 45:
            raise RuntimeError(
                f"GitHub did not confirm the operation ({reason}). Re-run the failed job."
            )
        print(f"Checking GitHub again after {reason}", flush=True)


class GitHub:
    def __init__(self):
        self.repo = os.environ["GITHUB_REPOSITORY"]
        self.token = os.environ["GH_TOKEN"]

    def request(
        self, path, *, method="GET", body=None, file=None, accept="application/vnd.github+json"
    ):
        host = "uploads.github.com" if file is not None else "api.github.com"
        url = f"https://{host}/repos/{self.repo}/{path}"
        data = file.read_bytes() if file is not None else None
        if body is not None:
            data = json.dumps(body).encode()
        req = Request(
            url,
            data=data,
            method=method,
            headers={
                "Accept": accept,
                "User-Agent": "VPN-Access-release",
                "X-GitHub-Api-Version": "2026-03-10",
                "Content-Type": "application/octet-stream"
                if file is not None
                else "application/json",
            },
        )
        # Binary downloads may redirect to signed storage URLs on a different host.
        req.add_unredirected_header("Authorization", "Bearer " + self.token)
        with urlopen(req, timeout=90) as response:
            return response.read()

    def json(self, path, **kwargs):
        raw = self.request(path, **kwargs)
        if not raw:
            raise Pending("GitHub returned an empty response")
        return json.loads(raw)

    def find(self, tag):
        try:
            direct = self.json("releases/tags/" + tag)
        except HTTPError as exc:
            if exc.code != 404:
                raise
            direct = None
        if direct and not direct["draft"]:
            return direct
        # A draft can be absent from the tag endpoint yet visible to the publisher in the list.
        matches = {direct["id"]: direct} if direct else {}
        page = 1
        while True:
            rows = self.json(f"releases?per_page=100&page={page}")
            matches.update((row["id"], row) for row in rows if row["tag_name"] == tag)
            if len(rows) < 100:
                break
            page += 1
        if len(matches) > 1:
            raise ValueError(
                f"Multiple releases already use {tag}. Review release IDs {sorted(matches)}."
            )
        return next(iter(matches.values()), None)


def tag_commit(api, tag):
    return api.json("commits/" + quote("refs/tags/" + tag, safe=""))["sha"]


def source(api, run_id, ref, default_branch):
    if run_id:
        if ref != f"refs/heads/{default_branch}" or not re.fullmatch(r"[1-9][0-9]*", run_id):
            raise ValueError("Resume a numeric Native release run ID from the default branch.")
        run = api.json(f"actions/runs/{run_id}")
        if (
            run["path"] != ".github/workflows/release.yml"
            or run["status"] != "completed"
            or run["event"] not in ("push", "workflow_dispatch")
            or (run.get("head_repository") or {}).get("full_name") != api.repo
        ):
            raise ValueError(
                "The source must be a completed tag build from this repository's Native release workflow."
            )
        tag, sha = run["head_branch"], run["head_sha"]
    else:
        if not ref.startswith("refs/tags/"):
            raise ValueError("Publication needs a release tag.")
        tag, sha = ref.removeprefix("refs/tags/"), os.environ["GITHUB_SHA"]
    if not re.fullmatch(r"v(?:0|[1-9][0-9]{0,5})(?:\.(?:0|[1-9][0-9]{0,5})){2}", tag or ""):
        raise ValueError("Expected a release tag such as v1.3.0.")
    commit = tag_commit(api, tag)
    if commit != sha:
        raise ValueError("The release tag and the build point to different commits.")
    return tag, commit


def check_builds(folder):
    expected = set(ARCHIVES) | {name + ".sha256" for name in ARCHIVES}
    paths = list(folder.iterdir())
    if any(p.is_symlink() or not p.is_file() for p in paths):
        raise ValueError("Expected regular files in the build artifacts.")
    if {p.name for p in paths} - {MANIFEST} != expected:
        raise ValueError("Expected exactly six platform archives and their six checksum files.")
    digests = {}
    lines = []
    for name in ARCHIVES:
        path = folder / name
        if not path.stat().st_size:
            raise ValueError(f"The build archive {name} is empty.")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        if (folder / (name + ".sha256")).read_text("ascii").split() != [digest, name]:
            raise ValueError(f"The build checksum disagrees with {name}.")
        digests[name] = "sha256:" + digest
        lines.append(f"{digest}  {name}\n")
    manifest = "".join(lines).encode("ascii")
    (folder / MANIFEST).write_bytes(manifest)
    digests[MANIFEST] = "sha256:" + hashlib.sha256(manifest).hexdigest()
    return digests


def publish(api, tag, sha, folder):
    digests = check_builds(folder)
    retry_creation_after = 0

    def acquire():
        nonlocal retry_creation_after
        release = api.find(tag)
        if release:
            return release
        if time.monotonic() < retry_creation_after:
            raise Pending("waiting for the draft to appear")
        if tag_commit(api, tag) != sha:
            raise ValueError("The tag moved after the build.")
        notes = api.request(
            f"contents/packaging/release-notes.md?ref={sha}",
            accept="application/vnd.github.raw+json",
        )
        # A POST can succeed even when its response is lost. Give the draft time to appear.
        retry_creation_after = time.monotonic() + 25
        return api.json(
            "releases",
            method="POST",
            body={
                "tag_name": tag,
                "target_commitish": sha,
                "name": "VPN Access " + tag,
                "draft": True,
                "body": notes.decode("utf-8"),
            },
        )

    release = retry(acquire)
    path = f"releases/{release['id']}"

    def missing(current):
        if current["tag_name"] != tag or current["prerelease"]:
            raise ValueError(f"The release metadata disagrees with {tag}.")
        found, starters = set(), {}
        for row in current["assets"]:
            name = row["name"]
            if name not in digests or name in found or name in starters:
                raise ValueError(f"Unexpected release asset {name}.")
            if current["draft"] and row["state"] == "starter" and row["size"] == 0:
                starters[name] = row["id"]
                continue
            if row["state"] != "uploaded" or not row.get("digest"):
                raise Pending(f"{name} is still being processed")
            if row["digest"] != digests[name] or row["size"] != (folder / name).stat().st_size:
                # Older builds combined checksum files with native Windows line endings.
                if name != MANIFEST or row["size"] > 65536:
                    raise ValueError(f"Existing {name} differs from the verified build.")
                raw = api.request(f"releases/assets/{row['id']}", accept="application/octet-stream")
                if (
                    "sha256:" + hashlib.sha256(raw).hexdigest() != row["digest"]
                    or len(raw) != row["size"]
                    or sorted(line.split() for line in raw.splitlines())
                    != sorted(line.split() for line in (folder / name).read_bytes().splitlines())
                ):
                    raise ValueError("The existing SHA256SUMS describes different builds.")
            found.add(name)
        absent = digests.keys() - found
        if absent and not current["draft"]:
            raise ValueError("Published release is incomplete. Review it before making changes.")
        return absent, starters

    def fill(name):
        current = api.json(path)
        absent, starters = missing(current)
        if name not in absent:
            return
        if name in starters:
            try:
                api.request(f"releases/assets/{starters[name]}", method="DELETE")
            except HTTPError as exc:
                if exc.code != 404:
                    raise
            raise Pending(f"retrying the empty draft upload for {name}")
        api.json(f"{path}/assets?name={name}", method="POST", file=folder / name)
        if name in missing(api.json(path))[0]:
            raise Pending(f"waiting for the upload of {name}")

    absent, _ = retry(lambda: missing(api.json(path)))
    for name in sorted(absent):
        retry(lambda: fill(name))

    def finish():
        current = api.json(path)
        if missing(current)[0]:
            raise Pending("waiting for the complete set of archives")
        if current["draft"]:
            if tag_commit(api, tag) != sha:
                raise ValueError(
                    "The tag moved after the build. Check the release before publishing."
                )
            api.json(path, method="PATCH", body={"draft": False, "make_latest": "legacy"})
            current = api.json(path)
            if current["draft"] or missing(current)[0]:
                raise Pending("waiting for release publication")
        return current["html_url"]

    print(f"Verified six native archives and {MANIFEST} for {tag}. {retry(finish)}", flush=True)


if __name__ == "__main__":
    api = GitHub()
    if sys.argv[1:] == ["source"]:
        env = os.environ
        run_id = env.get("SOURCE_RUN_ID", "")
        tag, sha = retry(lambda: source(api, run_id, env["GITHUB_REF"], env["DEFAULT_BRANCH"]))
        with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"tag={tag}\nsha={sha}\nrun_id={run_id or env['GITHUB_RUN_ID']}", file=output)
        print(f"Using native builds for {tag} at {sha}.")
    elif sys.argv[1:] == ["publish"]:
        publish(api, os.environ["RELEASE_TAG"], os.environ["BUILD_SHA"], Path("dist"))
    else:
        raise SystemExit("Usage: publish_release.py source | publish")
