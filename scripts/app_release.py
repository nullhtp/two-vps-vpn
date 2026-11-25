"""Authenticated, bounded access to the stable VPN Access release on private GitHub."""

import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
from dataclasses import dataclass
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, HTTPSHandler, Request, build_opener

from i18n import tr
from profiles import client_tls_context

REPO = "nullhtp/two-vps-vpn"
API = "https://api.github.com/repos/" + REPO + "/releases/"
ARCHIVE_LIMIT = 160 * 1024 * 1024
MANIFEST_LIMIT = 64 * 1024


def version_number(tag):
    if not isinstance(tag, str) or not re.fullmatch(
        r"v(?:0|[1-9][0-9]{0,5})(?:\.(?:0|[1-9][0-9]{0,5})){2}", tag
    ):
        raise ValueError(tr("The release has an unsupported version number."))
    return tuple(map(int, tag[1:].split(".")))


def platform_label():
    system = {"Darwin": "macOS", "Windows": "Windows", "Linux": "Linux"}.get(platform.system())
    arch = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "x64", "amd64": "x64"}.get(
        platform.machine().lower()
    )
    if not system or not arch:
        raise ValueError(tr("This operating system or processor has no native release."))
    return system + "-" + arch


def archive_name(label):
    return "VPN-Access-" + label + (".zip" if label.startswith("Windows-") else ".tar.gz")


class AccessRequired(ValueError):
    pass


def credential():
    for key in ("GH_TOKEN", "GITHUB_TOKEN"):
        if os.environ.get(key):
            return os.environ[key]
    gh = shutil.which("gh")
    if gh:
        result = subprocess.run(
            [gh, "auth", "token", "--hostname", "github.com"],
            capture_output=True,
            timeout=12,
            check=False,
        )
        if result.returncode == 0:
            return result.stdout.decode().strip()
    return None


class AssetRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        dest = urlsplit(newurl)
        if (
            dest.scheme != "https"
            or dest.username is not None
            or dest.password is not None
            or dest.port not in (None, 443)
            or not (
                dest.hostname == "api.github.com"
                or (dest.hostname or "").endswith(".githubusercontent.com")
            )
        ):
            raise ValueError(tr("GitHub returned an unexpected download location."))
        redirect = super().redirect_request(req, fp, code, msg, headers, newurl)
        if redirect and dest.hostname != "api.github.com":
            redirect.remove_header("Authorization")
        return redirect


@dataclass(frozen=True)
class Asset:
    number: int
    digest: str
    size: int


@dataclass(frozen=True)
class Release:
    version: str
    label: str
    filename: str
    archive: Asset
    sums: Asset
    notes: str


def asset(data, filename, maximum):
    rows = [r for r in data if isinstance(r, dict) and r.get("name") == filename]
    if len(rows) != 1:
        raise ValueError(tr("The stable release does not have exactly one copy of ") + filename + ".")
    row = rows[0]
    number, size, digest = row.get("id"), row.get("size"), row.get("digest")
    if (
        type(number) is not int
        or number <= 0
        or type(size) is not int
        or not 0 < size <= maximum
        or row.get("state") != "uploaded"
        or not isinstance(digest, str)
        or not re.fullmatch("sha256:[0-9a-f]{64}", digest)
    ):
        raise ValueError(tr("GitHub did not supply a valid digest and size for ") + filename + ".")
    return Asset(number, digest[7:], size)


def from_metadata(data, label):
    if (
        not isinstance(data, dict)
        or data.get("draft") is not False
        or data.get("prerelease") is not False
    ):
        raise ValueError(tr("A stable published release is required."))
    version = data.get("tag_name")
    version_number(version)
    filename = archive_name(label)
    rows = data.get("assets")
    if not isinstance(rows, list):
        raise ValueError(tr("The release asset list is missing."))
    raw = data.get("body") or tr("No release notes supplied.")
    notes = "".join(ch for ch in str(raw) if ch == "\n" or ch.isprintable())
    return Release(
        version,
        label,
        filename,
        asset(rows, filename, ARCHIVE_LIMIT),
        asset(rows, "SHA256SUMS", MANIFEST_LIMIT),
        notes,
    )


class GitHub:
    def __init__(self, token):
        if not token:
            raise AccessRequired(
                tr("Sign in with a GitHub account that can read the private VPN Access repository.")
            )
        self._token = token
        self._opener = build_opener(AssetRedirect(), HTTPSHandler(context=client_tls_context()))

    def open(self, path, accept):
        request = Request(
            API + path, headers={"Accept": accept, "User-Agent": "VPN-Access-Updater"}
        )
        request.add_unredirected_header("Authorization", "Bearer " + self._token)
        try:
            return self._opener.open(request, timeout=30)
        except HTTPError as exc:
            if exc.code in (401, 403, 404):
                raise AccessRequired(
                    tr("Check that your GitHub account or token has read access to ") + REPO + "."
                ) from None
            raise ValueError(tr("GitHub returned HTTP {0}. Retry the update check.").format(exc.code)) from None
        except URLError:
            raise ValueError(
                tr("Could not reach GitHub securely. Check the network and retry.")
            ) from None

    def latest(self, label):
        with self.open("latest", "application/vnd.github+json") as source:
            raw = source.read(1024 * 1024 + 1)
        if len(raw) > 1024 * 1024:
            raise ValueError(tr("The release description is too large."))
        return from_metadata(json.loads(raw), label)

    def download(self, item, output):
        total, digest = 0, hashlib.sha256()
        with self.open("assets/" + str(item.number), "application/octet-stream") as src:
            while True:
                chunk = src.read(min(1024 * 1024, item.size - total + 1))
                if not chunk:
                    break
                total += len(chunk)
                if total > item.size:
                    raise ValueError(tr("The download exceeded the size published by GitHub."))
                digest.update(chunk)
                output.write(chunk)
        if total != item.size or digest.hexdigest() != item.digest:
            raise ValueError(tr("The downloaded file did not match GitHub's SHA-256 and size."))


def verify_manifest(raw, release):
    matches = []
    for line in raw.decode("ascii").splitlines():
        fields = line.split()
        if len(fields) == 2 and fields[1].lstrip("*") == release.filename:
            matches.append(fields[0])
    if matches != [release.archive.digest]:
        raise ValueError(
            tr("SHA256SUMS disagrees with the archive digest. Your installed version is still selected.")
        )
