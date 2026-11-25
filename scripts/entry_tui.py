"""Use the selected profile group for the existing desktop workflows."""

import hashlib
import json
import time
from pathlib import Path

from assets import ensure
from controller import local_lock, make_private_subdir
from entry_mode import hosts_for, install, pointer, profile_for, rpc, selected, verify
from guest_node import label
from guests import (
    BatchResult,
    ProfileResult,
    device_names,
    export_for_sharing,
    sharing_path,
)
from i18n import tr
from profiles import private
from route_lookup import hostname, route_report

ACTIONS = {
    "this-computer",
    "cached-devices",
    "devices",
    "existing-device",
    "export-device",
    "share",
    "share-batch",
    "revoke-device",
    "handshake",
    "route",
    "entry-check",
}


def keyfile(root, pair, name):
    digest = hashlib.sha256(name.casefold().encode()).hexdigest()
    return root / "entry-keys" / pair / (digest + ".json")


def inventory(host, p, root):
    rows = []
    for item in rpc(host, p["pair"], "list")["devices"]:
        if item["owner"]:
            continue
        file = keyfile(root, p["pair"], item["name"])
        local = json.loads(file.read_text()) if file.is_file() else {}
        seen = item["seen"]
        if local.get("public") == item["public"] and seen > local.get("seen", 0):
            local["seen"] = seen
            private(file, json.dumps(local))
        rows.append(
            dict(
                name=item["name"],
                public=item["public"],
                entry=True,
                local=local.get("public") == item["public"],
                seen=max(seen, local.get("seen", 0))
                if local.get("public") == item["public"]
                else seen,
            )
        )
    cache = root / "direct-device-index" / (p["pair"] + ".json")
    make_private_subdir(cache.parent)
    private(cache, json.dumps(rows))
    return rows


def cleanup_guest(root, p, row):
    key = keyfile(root, p["pair"], row["name"])
    if not key.is_file() or json.loads(key.read_text()).get("public") != row["public"]:
        return
    canonical = Path(p["folder"]) / "guests" / key.stem / "VPN.conf"
    for path in (
        canonical,
        sharing_path(ProfileResult(row["name"], canonical)),
        canonical.parent / "Scan.html",
        canonical.parent / "Access.vpn",
    ):
        path.unlink(missing_ok=True)
    key.unlink()


def perform(root, saved, action, device=None, devices=None, progress=None):
    p = selected(root, saved)
    if action == "entry-state":
        return p
    if action == "entry-select":
        with local_lock(root / ".lock"):
            p = selected(root, saved)
            if not p:
                raise ValueError(tr("Install the direct entry first."))
            p["primary"] = bool(device)
            private(pointer(root, saved), json.dumps(p))
        return
    if action == "entry-install":
        with hosts_for(saved) as hosts, local_lock(root / ".lock"):
            install(hosts, root, saved, None)
        return
    if not p:
        raise ValueError(tr("The direct entry is not configured on this computer."))
    folder = Path(p["folder"])
    if action == "this-computer":
        file = folder / "A-AmneziaVPN.conf"
        if not file.is_file():
            raise ValueError(
                tr("The direct owner profile is missing. Reopen the direct entry setup on its issuing computer.")
            )
        return file
    if action == "cached-devices":
        cache = root / "direct-device-index" / (p["pair"] + ".json")
        return json.loads(cache.read_text()) if cache.exists() else []
    with hosts_for(saved) as hosts, local_lock(root / ".lock"):
        a = hosts[0]
        if action == "route":
            name = hostname(device)
            data = rpc(a, p["pair"], "route", name=name)
            return route_report(name, data, root, direct=True)
        if action == "entry-check":
            try:
                verify(hosts, p, folder, ensure(root / "cache"))
            except Exception:
                p.update(checked=int(time.time()), check_ok=False)
                private(pointer(root, saved), json.dumps(p))
                raise
            p.update(checked=int(time.time()), check_ok=True)
            private(pointer(root, saved), json.dumps(p))
            return
        if action == "devices":
            return inventory(a, p, root)
        if action == "handshake":
            limit = time.monotonic() + 90
            while True:
                rows = inventory(a, p, root)
                row = next((r for r in rows if r["name"] == device), None)
                if not row or not row["local"]:
                    raise ValueError(
                        tr("This profile was revoked or belongs to another issuing computer.")
                    )
                if row["seen"] or time.monotonic() >= limit:
                    return row["seen"]
                time.sleep(2)
        if action == "revoke-device":
            gone = rpc(a, p["pair"], "revoke", name=device["name"], public=device["public"])[
                "revoked"
            ]
            cleanup_guest(root, p, device)
            inventory(a, p, root)
            return gone
        bins = ensure(root / "cache")

        def issue(name, expected=None):
            if label(name).casefold() == "owner":
                raise ValueError(tr("Choose a guest name. Owner is reserved for this computer."))
            return profile_for(a, p, root, bins, folder, name, expected)

        if action == "share-batch":
            names = device_names(devices)
            rows = []
            for i, name in enumerate(names, 1):
                progress(i, len(names), name)
                try:
                    rows.append(issue(name))
                except ValueError as exc:
                    rows.append(ProfileResult(name, error=tr(str(exc))))
                except (OSError, RuntimeError) as exc:
                    rows.append(ProfileResult(name, error=tr(str(exc))))
                    return BatchResult(rows, names[i:])
            inventory(a, p, root)
            return BatchResult(rows, [])
        if action in ("export-device", "existing-device"):
            result = issue(device["name"], device["public"])
            return export_for_sharing(result) if action == "export-device" else result
        if action == "share":
            profile = issue(device)
            inventory(a, p, root)
            return profile
        raise ValueError(tr("Unknown direct entry operation"))


def settings(screen, perform):
    p = perform("entry-state")
    if not p:
        choice = screen.choose(
            tr("Direct Russian exit"),
            [tr("Install separate profiles"), tr("Back")],
            tr(
                "Russian IPs go directly from A to the site. Other destinations go from A through B. This adds two new entry ports and new keys. Existing profiles stay available."
            ),
            section=tr("Routing"),
            initial=1,
        )
        if choice == 0:
            screen.heading(tr("Setting up the direct Russian exit"), tr("Routing"))
            perform("entry-install")
            screen.choose(
                tr("Direct profiles are ready"),
                [tr("Back")],
                tr("Open Connect this computer or Give someone access on Home."),
            )
        return
    direct = p.get("primary", True)
    options = [tr("Use original profiles") if direct else tr("Use direct profiles"), tr("Back")]
    choice = screen.choose(
        tr("Profile group on this computer"),
        options,
        (tr("Selected: Direct Russian exit. ") if direct else tr("Selected: Original via B. "))
        + tr(
            "The choice applies to owner files, guest devices, diagnostics and website routes in this app. Imported devices keep using their own profiles."
        ),
        section=tr("Routing"),
        initial=1,
    )
    if choice == 0:
        perform("entry-select", device=not direct)
