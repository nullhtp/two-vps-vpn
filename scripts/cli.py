import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
from contextlib import nullcontext
from pathlib import Path

from app_version import VERSION
from assets import ROOT, ensure, local_binary
from controller import local_lock, make_private_subdir, prepare_state, state_directory
from diagnostics import diagnose, owner_folder, remember_folder, report, verify_endpoint
from guest_node import label
from guests import (
    GuestAccess,
    device_names,
    names_from_file,
    numbered_names,
    print_result,
)
from home import read_check, record_check
from i18n import tr
from issues import CheckIssue, ProviderSettingsError, cause, safe_versions
from login_session import LoginSession
from plan import addresses, choose, fresh, legacy, pair_id
from profiles import (
    active_amnezia,
    active_mac,
    amnezia,
    export,
    mac_uplink,
    private,
    xray,
)
from setup_wizard import SetupResult, StepStopped, firewall_help, read_draft
from transport import Host

GUEST_COMMANDS = ("access", "share", "share-batch", "users", "revoke")


def arguments():
    parser = argparse.ArgumentParser(
        prog="vpn",
        description=tr("Two-VPS VPN. Use 'access' to set up your servers and manage devices."),
    )
    parser.add_argument(
        "--version", action="version", version=VERSION, help=tr("show the running app version")
    )
    parser.add_argument(
        "--rollback-app",
        action="store_true",
        help=tr("restore the previously selected app on this computer"),
    )
    parser.add_argument(
        "command",
        nargs="?",
        default="install",
        choices=[
            "install",
            "plan",
            "status",
            "diagnose",
            "route",
            "versions",
            "alerts-status",
            "check",
            "rollback",
            *GUEST_COMMANDS,
        ],
    )
    parser.add_argument(
        "device",
        nargs="?",
        help=tr("device name for share/revoke, or a UTF-8 file of names for share-batch (- for stdin)"),
    )
    parser.add_argument("--prefix", help=tr("generate numbered device names for share-batch"))
    parser.add_argument(
        "--count", type=int, help=tr("number of profiles to generate with --prefix")
    )
    parser.add_argument(
        "--start", type=int, help=tr("first number to use with --prefix (default 1)")
    )
    parser.add_argument("--a", help=tr("SSH alias or user@host for A"))
    parser.add_argument("--b", help=tr("SSH alias or user@host for B"))
    parser.add_argument("--a-port", type=int)
    parser.add_argument("--b-port", type=int)
    parser.add_argument("--ssh-config", type=Path, help=tr("custom OpenSSH configuration file"))
    for role in ("a", "b"):
        for version in (4, 6):
            parser.add_argument(
                f"--{role}-v{version}", help=tr("select an address when multiple addresses match")
            )
    parser.add_argument("--a-gateway", help=tr("IPv6 gateway from A’s provider"))
    parser.add_argument("--sni", default="www.wikipedia.org", help=tr("TLS 1.3 domain for REALITY"))
    parser.add_argument("--state-dir", type=Path, help=tr("private local state directory"))
    parser.add_argument(
        "--profiles-dir", type=Path, help=tr("read existing profiles for the check command")
    )
    parser.add_argument("--backup", action="store_true", help=tr("also check B’s direct endpoint"))
    parser.add_argument(
        "--ipv6", action="store_true", help=tr("also test the dual-stack profile over IPv6")
    )
    parser.add_argument(
        "--active-interface", help=tr("use an active AmneziaVPN interface on macOS, e.g. utun4")
    )
    parser.add_argument(
        "--skip-client-check",
        action="store_true",
        help=tr("only run server checks during installation"),
    )
    parser.add_argument(
        "--non-interactive", action="store_true", help=tr("return an error if input is required")
    )
    parser.add_argument("--yes", action="store_true", help=tr("confirm a requested rollback"))
    return parser.parse_args()


def describe(p):
    print(
        tr("Entry A    {0}  TCP {1}, UDP {2}\nBackup B   {3}  TCP {4}, UDP {5}\nA to B     {6} → {7}\nRussia     {8}    Other destinations   {9}").format(p['a4'], p['atcp'], p['audp'], p['b4'], p['btcp'], p['budp'], p['a6'], p['b6'], p['a4'], p['b4']),
        flush=True,
    )
    if p.get("site"):
        print(tr("Link UDP"), p["site"], tr("(between A and B over IPv6)"), flush=True)


def verify_servers(hosts, p, layout, wait=False):
    for i, h in enumerate(hosts):
        r = h.read("audit.py", "AB"[i], layout, "wait" if wait else "health", json.dumps(p))
        print(
            h.role,
            tr("is online. The two servers last exchanged VPN data"),
            r["handshake_age"],
            tr("seconds ago."),
            flush=True,
        )


def verify_clients(hosts, p, layout, args, folder, bins, backup=False):
    active = args.active_interface or active_amnezia()
    if active and (args.ipv6 or backup or platform.system() != "Darwin"):
        raise ValueError(
            tr("Disconnect AmneziaVPN on the Mac before testing backup or dual-stack profiles.")
        )
    targets = hosts[1].read("audit.py", "B", layout, "dual" if args.ipv6 else "v4", json.dumps(p))
    uplink = mac_uplink()
    if uplink:
        print(tr("Mac network interface:"), uplink, flush=True)
    failures = []
    codes = []
    for role in ["A", "B"] if backup else ["A"]:
        for name, protocol in (("Xray", "tcp"), ("AmneziaWG", "udp")):
            print(tr("Testing"), name, tr("through"), role, flush=True)
            try:
                with hosts[1].observe_ingress(p, protocol) if role == "A" else nullcontext():
                    if protocol == "tcp":
                        xray(folder, role, bins, targets, uplink)
                    elif active:
                        active_mac(active, targets)
                    else:
                        amnezia(folder, role, bins, targets, args.ipv6, uplink)
            except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
                failures.append(f"{role} / {name}: {exc}")
                codes.append(cause(exc, "client"))
    if failures:
        problem = CheckIssue(codes[0])
        problem.args = ("\n".join(failures),)
        raise problem


def install(hosts, p, deps, artifacts, inventory):
    changed = []
    configured = set()
    try:
        identity = {}
        for host in reversed(hosts):
            info = inventory[host.role]
            if info["complete"] or info.get("phase") in ("prepared", "configured"):
                identity[host.role] = host.rpc("identity", deps[host.role])
                if info["complete"] or info.get("phase") == "configured":
                    configured.add(host.role)
                continue
            files = [
                artifacts / "awg",
                artifacts / "amneziawg-go",
                ROOT / "scripts/network.py",
                ROOT / "scripts/country.py",
            ]
            if host.role == "B":
                files.append(artifacts / "xray")
            changed.append(host)
            print(tr("Installing software on server"), host.role, flush=True)
            identity[host.role] = host.rpc("prepare", deps[host.role], files)
        for host in reversed(hosts):
            if host.role in configured:
                continue
            if host not in changed:
                changed.append(host)
            print(tr("Configuring server"), host.role, flush=True)
            remote = identity["B" if host.role == "A" else "A"]
            peer = {"site_public": remote["site_public"]}
            if host.role == "A":
                peer.update(site_psk=remote["site_psk"], site_header=remote["site_header"])
            files = [ROOT / "templates" / (host.role + ".nft"), ROOT / "templates/nginx.conf.in"]
            host.rpc("setup", deps[host.role], files, peer)
        for host in reversed(hosts):
            if inventory[host.role]["complete"]:
                continue
            if host not in changed:
                changed.append(host)
            print(tr("Starting VPN services on server"), host.role, flush=True)
            host.rpc("start", deps[host.role])
        try:
            verify_servers(hosts, p, "new", wait=True)
        except (OSError, RuntimeError, subprocess.CalledProcessError):
            firewall_help(p)
            raise
        for host in hosts:
            if not inventory[host.role]["complete"]:
                host.rpc("commit", deps[host.role])
        return identity["B"]
    except BaseException:
        for host in changed:
            try:
                host.rpc("pause", deps[host.role])
            except Exception as exc:
                print(tr("{0}: check the server status ({1})").format(host.role, exc), file=sys.stderr)
        raise


def execute(args, ask, root, last, hosts, progress=None):
    a, b = hosts
    guided = args.command == "setup"

    def discover(host, *parameters, via):
        try:
            return host.read("discover.py", *parameters, via=via)
        except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
            if args.command != "diagnose":
                raise
            raise CheckIssue("ssh_" + host.role.lower()) from exc

    if args.command == "route":
        info_b = discover(b, via=a)
        from route_lookup import lookup

        access = GuestAccess(b, info_b, root)
        return lookup(b, access.layout, args.device or ask(tr("Website or IP address")), root)
    if args.command in ("users", "devices", "revoke", "revoke-device", "handshake"):
        info_b = discover(b, via=a)
        access = GuestAccess(b, info_b, root)
        if args.command == "handshake":
            return access.wait_for_handshake(args.device)
        if args.command == "devices":
            return access.inventory()
        if args.command == "revoke-device":
            return access.revoke(args.device["name"], expected=args.device["public"])
        result = access.devices() if args.command == "users" else access.revoke(args.device)
        private(root / "hosts.json", json.dumps(last))
        return result

    requested_b6 = args.b_v6

    def inspect():
        info_b = discover(b, via=a)
        b6 = (info_b["owned"] or {}).get("plan", {}).get("b6") or choose(
            info_b, 6, requested_b6, "B", ask if guided else None
        )[0]
        if guided:
            args.b_v6 = b6
        info_a = discover(a, b6, via=b)
        pair = pair_id(info_a, info_b)
        flags = [info_a["owned"], info_b["owned"]]
        previous = legacy(info_a, info_b, args.b_v4, ask if guided else None)
        if previous and any(flags):
            raise RuntimeError(tr("Two different installations were found on this pair."))
        if previous:
            p = previous
            layout = "legacy"
            known = True
        elif any(flags):
            for i, dep in enumerate(flags):
                if dep and (
                    dep.get("format") != 1 or dep.get("pair") != pair or dep.get("role") != "AB"[i]
                ):
                    raise ValueError(
                        tr("The installations belong to different server pairs or versions.")
                    )
            saved = next(x for x in flags if x)
            p = saved["plan"]
            layout = "new"
            known = True
            if any(
                x and (x["plan"] != p or x["client_public"] != saved["client_public"])
                for x in flags
            ):
                raise ValueError(tr("The servers disagree on their plan or client keys."))
        else:
            known = False
            layout = "new"
            p = (
                fresh(info_a, info_b, args, ask)
                if args.command in ("setup", "plan", "install")
                else None
            )
        return info_a, info_b, p, layout, known, flags, pair

    if guided:
        steps = args.review
        for host, via in ((b, a), (a, b)):
            steps.run(
                1,
                lambda host=host, via=via: host.connect(via=via),
                "ssh_" + host.role.lower(),
                tr("Signing in to server ") + host.role + "…",
            )

        def inspect_link():
            result = inspect()
            plan = result[2]
            ready = all(h["complete"] or h["legacy"] for h in result[:2])
            if ready and plan["a6"] not in dict(addresses(result[0], 6)):
                raise ProviderSettingsError(
                    "A", "address", tr("Server A no longer has its configured public IPv6 address.")
                )
            if not ready and (plan.get("add_v6") or plan.get("add_peer_route")):
                print(
                    tr("A needs the provider settings in the plan. The live link check follows service startup."),
                    flush=True,
                )
            else:
                status = a.read("path_check.py", plan["a6"], plan["b6"], str(plan["btcp"]))["path"]
                if status == "unreachable" or ready and status != "open":
                    raise CheckIssue("network")
                msg = {
                    "open": tr("B accepted A's IPv6 TCP connection."),
                    "refused": tr(
                        "A received a TCP refusal over IPv6. The VPN port will be checked again after installation."
                    ),
                    "timeout": tr(
                        "B did not answer on the selected port yet. The link will be checked after service startup."
                    ),
                }
                print(msg[status], flush=True)
            return result

        info_a, info_b, p, layout, known, flags, pair = steps.run(2, inspect_link, "network")
        args.identified_pair = pair
    else:
        info_a, info_b, p, layout, known, flags, pair = inspect()
    folder = root / pair
    if guided:
        args.computer_plan = p
    args.installed = known
    if not known:
        if args.command in (
            "share",
            "share-batch",
            "existing-device",
            "export-device",
            "this-computer",
            "diagnose",
            "route",
            "alerts",
            "update",
            "versions",
            "alerts-status",
        ):
            if args.command == "diagnose":
                raise CheckIssue("setup")
            raise RuntimeError(tr("Set up the VPN on this server pair first."))
        if args.command in ("status", "check", "rollback"):
            print(tr("No installation found on this pair."))
            if args.command == "check":
                raise RuntimeError(tr("Open VPN Access and choose Set up my VPN on two servers."))
            return
    if args.command == "this-computer":
        profiles = owner_folder(root, pair, args.profiles_dir)
        if not (profiles / "A-AmneziaVPN.conf").is_file():
            selected = ask(tr("Folder containing this pair's A-AmneziaVPN.conf (Enter to go back)"))
            if not selected:
                return None
            profiles = Path(selected.strip('"')).expanduser().resolve()
        verify_endpoint(profiles, p, "udp")
        remember_folder(root, pair, profiles, p)
        remember_computer(root, last, pair, p)
        return profiles / "A-AmneziaVPN.conf"
    if args.command in ("share", "share-batch", "existing-device", "export-device"):
        if layout == "new" and not (info_a["complete"] and info_b["complete"]):
            raise ValueError(tr("Finish installing the VPN on this pair before issuing profiles."))
        access = GuestAccess(b, info_b, root)
        private(root / "hosts.json", json.dumps(last))
        if args.command == "share":
            return access.issue(args.device, p)
        if args.command in ("existing-device", "export-device"):
            row = args.device
            profile = access.issue(row["name"], p, expected=row["public"])
            if args.command == "export-device":
                from guests import export_for_sharing

                return export_for_sharing(profile)
            return profile
        return access.issue_batch(args.devices, p, progress)
    if args.command in ("alerts", "update", "versions", "alerts-status"):
        from maintenance import alerts, deployment

        deps = [deployment(h.role, layout, pair, p, info_a, info_b) for h in hosts]
        if args.command in ("alerts", "alerts-status"):
            return alerts(hosts, deps, *(args.device or ("status",)))
        from maintenance import update_pair, update_text, updates_plan

        bins = ensure(root / "cache")
        current = updates_plan(hosts, deps, bins)
        if args.command == "versions":
            return update_text(current, hashes=True)
        operation, reviewed = args.device
        if operation == "plan":
            return current
        if operation not in ("apply", "restore") or current != reviewed:
            raise ValueError(tr("The installed software changed. Review the update again."))
        profiles = owner_folder(root, pair, args.profiles_dir)
        if not all((profiles / x).is_file() for x in ("A-Xray.txt", "A-AmneziaVPN.conf")):
            selected = ask(tr("Folder containing A-Xray.txt and A-AmneziaVPN.conf"))
            if not selected:
                raise ValueError(tr("Owner profiles are required to test the update."))
            profiles = Path(selected).expanduser().resolve()
            remember_folder(root, pair, profiles, p)
        for protocol in ("tcp", "udp"):
            verify_endpoint(profiles, p, protocol)
        if active_amnezia() or args.active_interface:
            raise ValueError(
                tr("Disconnect AmneziaVPN on this computer before testing a software change.")
            )

        def verify():
            verify_servers(hosts, p, layout, wait=True)
            verify_clients(hosts, p, layout, args, profiles, bins)

        return update_pair(hosts, deps, current, bins, verify, operation)
    if args.command == "diagnose":
        profiles = owner_folder(root, pair, args.profiles_dir)
        if not any((profiles / name).is_file() for name in ("A-Xray.txt", "A-AmneziaVPN.conf")):
            if args.non_interactive:
                raise CheckIssue("profile")
            profiles = owner_folder(root, pair, ask(tr("Folder containing your owner VPN profiles")))
            try:
                remember_folder(root, pair, profiles, p)
            except (OSError, ValueError, KeyError) as exc:
                raise CheckIssue("profile") from exc
        try:
            targets = b.read("audit.py", "B", layout, "v4", json.dumps(p))
        except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
            raise CheckIssue("targets") from exc
        rows = diagnose(hosts, p, profiles, ensure(root / "cache"), targets, args.active_interface)
        import time

        from maintenance import deployment

        try:
            dep = deployment("B", layout, pair, p, info_a, info_b)
            files = b.rpc("update-inspect", dep, [ROOT / "scripts/update_node.py"])["files"]
            versions = safe_versions(
                {
                    "Xray on B": files["xray"]["version"],
                    "AmneziaWG on B": files.get("client-engine", files["site-engine"])["version"],
                }
            )
        except (OSError, ValueError, RuntimeError, KeyError, subprocess.SubprocessError):
            versions = {}
        checked = int(time.time())
        for row in rows:
            row.update(versions=versions, checked=checked)
        if all(row["ok"] for row in rows):
            remember_computer(root, last, pair, p)
        if args.profiles_dir and all(row["ok"] for row in rows):
            remember_folder(root, pair, profiles, p)
        print(report(rows), flush=True)
        return rows

    def check_legacy():
        current = [discover(a, p["b6"], via=b), discover(b, via=a)] if guided else [info_a, info_b]
        left, right = current
        for h, info, need in (
            (a, left, ("personal-vpn-ipv6", "personal-vpn-relay", "personal-vpn-georoute")),
            (
                b,
                right,
                (
                    "personal-awg",
                    "personal-xray",
                    "personal-vpn-georoute",
                    "personal-vpn-geo-refresh.timer",
                ),
            ),
        ):
            inactive = [x for x in need if not info["legacy_active"].get(x)]
            if inactive:
                raise RuntimeError(h.role + tr(": inactive services: ") + ", ".join(inactive))

    if guided:
        complete = all(i["complete"] for i in (info_a, info_b))
        owner_key = (folder / "device.json").is_file()
        if layout == "legacy" or complete and not owner_key:
            state = "existing"
        elif complete:
            state = "ready"
        elif known:
            if not owner_key:
                raise ValueError(
                    tr("Setup began on another computer. Continue there or restore its private VPN folder.")
                )
            state = "resume"
        else:
            state = "new"
        if getattr(args, "resume_internet", None) == pair and state in ("ready", "existing"):
            saved_profiles = owner_folder(root, pair)
            if all(
                (saved_profiles / name).is_file() for name in ("A-Xray.txt", "A-AmneziaVPN.conf")
            ):

                def repeat_internet():
                    for proto in ("tcp", "udp"):
                        verify_endpoint(saved_profiles, p, proto)
                    verify_servers(hosts, p, layout)
                    verify_clients(hosts, p, layout, args, saved_profiles, ensure(root / "cache"))

                steps.run(
                    4,
                    repeat_internet,
                    "client",
                    tr("Resuming the internet check with your saved profiles."),
                )
                return SetupResult(saved_profiles)
        if not args.review(p, state):
            return None
        private(root / "hosts.json", json.dumps(last))
        args.command = "status" if state == "existing" else "install"
    else:
        describe(p)
    if args.command == "plan":
        print(tr("Found an existing installation.") if known else tr("The setup plan is ready."))
        return
    if args.command == "rollback":
        if not args.yes and ask(tr("Type ROLLBACK to remove the VPN from this pair")) not in (
            "ROLLBACK",
            "ОТКАТ",
        ):
            raise ValueError(tr("Rollback cancelled."))
        from maintenance import deployment

        for host in hosts:
            dep = deployment(host.role, layout, pair, p, info_a, info_b)
            if layout == "legacy" or flags["AB".index(host.role)]:
                host.rpc("ops-retire", dep)
        if layout == "legacy":
            paths = {
                "A": "/opt/personal-vpn-relay/rollback.sh",
                "B": "/opt/personal-vpn/rollback.sh",
            }
            for h in hosts:
                h.execute(
                    "test -x /opt/personal-vpn-georoute/rollback.sh && "
                    + paths[h.role]
                    + " --check",
                    b"",
                )
            for h in reversed(hosts):
                print(
                    h.execute("/opt/personal-vpn-georoute/rollback.sh && " + paths[h.role], b"")
                    .decode()
                    .strip()
                )
        else:
            for h, d in reversed(list(zip(hosts, flags))):
                if d:
                    print(h.role, h.rpc("rollback", d)["archive"])
        return
    if args.command == "status" or layout == "legacy" and args.command == "install":

        def check_services():
            if layout == "new":
                current = (
                    [discover(a, p["b6"], via=b), discover(b, via=a)]
                    if guided
                    else [info_a, info_b]
                )
                for h, info in zip(hosts, current):
                    wanted = (
                        {"net", "site", "relay"}
                        if h.role == "A"
                        else {"net", "site", "xray", "awg", "country.timer"}
                    )
                    if not wanted.issubset(info["units"]):
                        raise RuntimeError(
                            h.role
                            + tr(": inactive services: ")
                            + ", ".join(wanted - set(info["units"]))
                        )
            else:
                check_legacy()
            verify_servers(hosts, p, layout)

        if guided:
            steps.run(3, check_services, "services", tr("Checking the installed VPN services…"))
        else:
            check_services()
        if layout == "legacy":
            print(tr("The original installation is running. Use your existing device profiles."))
        private(root / "hosts.json", json.dumps(last))
        if guided:
            folder = owner_folder(root, pair)
            if all((folder / name).is_file() for name in ("A-Xray.txt", "A-AmneziaVPN.conf")):

                def test_existing():
                    for protocol in ("tcp", "udp"):
                        verify_endpoint(folder, p, protocol)
                    verify_clients(hosts, p, layout, args, folder, ensure(root / "cache"))

                steps.run(4, test_existing, "client")
                return SetupResult(folder)
            print(
                tr("4 of 4 · Internet access untested. Select owner profiles in Fix connection."),
                flush=True,
            )
            return SetupResult()
        return
    profiles = (
        owner_folder(root, pair, args.profiles_dir)
        if args.command == "check"
        else folder / "profiles"
    )
    if args.command == "check":
        if layout == "legacy":
            check_legacy()
        if not (profiles / "A-Xray.txt").is_file():
            raise ValueError(
                tr("Set --profiles-dir to the folder containing A-Xray.txt and A-AmneziaVPN.conf.")
            )
        verify_servers(hosts, p, layout)
        verify_clients(hosts, p, layout, args, profiles, ensure(root / "cache"), args.backup)
        return
    if args.profiles_dir:
        raise ValueError(tr("Use --profiles-dir with check. Setup saves keys under --state-dir."))

    def provision():
        # A retry reads fresh ownership and phase receipts before performing any writes.
        fresh_a, fresh_b = (
            (discover(a, p["b6"], via=b), discover(b, via=a)) if guided else (info_a, info_b)
        )
        inventory = {"A": fresh_a, "B": fresh_b}
        if pair_id(fresh_a, fresh_b) != pair:
            raise ValueError(tr("Server identities changed. Review your servers again."))
        flags = [fresh_a["owned"], fresh_b["owned"]]
        if any(
            d and (d.get("pair") != pair or d.get("role") != h.role or d.get("plan") != p)
            for h, d in zip(hosts, flags)
        ):
            raise ValueError(tr("The server plan changed. Review your servers again."))
        complete = all(h["complete"] for h in inventory.values())
        make_private_subdir(folder)
        keyfile = folder / "device.json"
        if any(flags) and not keyfile.exists():
            raise ValueError(tr("Restore {0} from the computer that started this setup.").format(keyfile))
        bins = ensure(root / "cache")
        if not keyfile.is_file():
            private(
                keyfile,
                subprocess.check_output([str(local_binary(bins, "probe")), "keygen"], text=True),
            )
        client = json.loads(keyfile.read_text())
        if any(d and d["client_public"] != client["public"] for d in flags):
            raise ValueError(tr("The device key on this computer differs from the registered key."))
        deps = {
            h.role: {
                "format": 1,
                "role": h.role,
                "pair": pair,
                "plan": p,
                "client_public": client["public"],
            }
            for h in hosts
        }
        server = (
            b.rpc("export", deps["B"]) if complete else install(hosts, p, deps, bins, inventory)
        )
        export(profiles, p, client, server)
        private(root / "hosts.json", json.dumps(last))
        print(tr("Profiles saved in"), profiles, flush=True)
        if complete:
            verify_servers(hosts, p, layout)
        return bins

    bins = (
        steps.run(3, provision, "services", tr("Installing or checking your VPN services…"))
        if guided
        else provision()
    )
    if guided:
        steps.run(
            4,
            lambda: verify_clients(hosts, p, layout, args, profiles, bins, args.backup),
            "client",
            tr("Profiles are saved. You can repeat the checks from this step."),
        )
    elif not args.skip_client_check:
        verify_clients(hosts, p, layout, args, profiles, bins, args.backup)
    if guided:
        return SetupResult(profiles)
    print(tr("To connect with AmneziaVPN, import"), profiles / "A-AmneziaVPN.conf", flush=True)


def remember_computer(root, hosts, pair, plan):
    from home import pair_file

    folder = root / "this-computer"
    make_private_subdir(folder)
    private(
        folder / pair_file(root, hosts).name,
        json.dumps({"pair": pair, "a4": plan["a4"], "audp": plan["audp"]}),
    )


def cached_computer(root, hosts):
    import re

    from home import pair_file

    try:
        record = json.loads(
            (root / "this-computer" / pair_file(root, hosts).name).read_text(encoding="utf8")
        )
        if not re.fullmatch(r"[0-9a-f]{18}", record["pair"]):
            return None
        folder = owner_folder(root, record["pair"])
        verify_endpoint(folder, record, "udp")
        return folder / "A-AmneziaVPN.conf"
    except (OSError, ValueError, TypeError, KeyError, CheckIssue):
        return None


def device_index(root, hosts):
    from home import pair_file

    return root / "device-index" / pair_file(root, hosts).name


def cached_devices(root, hosts):
    try:
        data = json.loads(device_index(root, hosts).read_text(encoding="utf8"))
        return [
            r
            for r in data
            if isinstance(r, dict)
            and label(r["name"]) == r["name"]
            and isinstance(r["public"], str)
            and type(r["local"]) is bool
        ]
    except (OSError, ValueError, KeyError, TypeError):
        return []


def update_device_index(root, hosts, operation, device, result):
    path = device_index(root, hosts)
    if operation == "devices":
        rows = result
    else:
        rows = {r["name"].casefold(): r for r in cached_devices(root, hosts)}
        if operation in ("revoke", "revoke-device"):
            name = device if operation == "revoke" else device["name"]
            rows.pop(name.casefold(), None)
        else:
            for profile in result.rows if operation == "share-batch" else [result]:
                if profile.path and profile.public:
                    key = profile.name.casefold()
                    old = rows.get(key, {})
                    rows[key] = dict(
                        name=profile.name,
                        public=profile.public,
                        local=True,
                        seen=old.get("seen") if old.get("public") == profile.public else None,
                    )
        rows = list(rows.values())
    make_private_subdir(path.parent)
    private(path, json.dumps(rows))


def main():
    args = arguments()
    os.umask(0o077)
    root = (args.state_dir or state_directory()).expanduser().resolve()
    if root == ROOT or ROOT in root.parents:
        raise ValueError(tr("Choose a state folder outside the repository."))
    batch = args.non_interactive or not sys.stdin.isatty()

    screen_for_prompts = None

    def bind_screen(screen):
        nonlocal screen_for_prompts
        screen_for_prompts = screen

    def ask(question):
        if screen_for_prompts is not None:
            from terminal_ui import Navigate

            value = screen_for_prompts.ask(question)
            if value is None:
                raise Navigate("home")
            return value.strip()
        if batch:
            raise ValueError(
                question + tr(". Supply the command options or run in an interactive terminal.")
            )
        return input(question + " > ").strip()

    numbered = any(value is not None for value in (args.prefix, args.count, args.start))
    if numbered and args.command != "share-batch":
        raise ValueError(tr("--prefix, --count and --start are used with share-batch."))
    if args.device and args.command not in ("share", "share-batch", "revoke", "route"):
        raise ValueError(tr("Supply a device name with share/revoke or a names file with share-batch."))
    if args.command == "access":
        if batch or not sys.stdout.isatty():
            raise ValueError(
                tr("Open access in an interactive terminal, or use share, share-batch, users and revoke.")
            )
        from access_tui import run

        def selected_hosts():
            selected = saved_hosts(root)
            for role in ("a", "b"):
                name = getattr(args, role)
                port = role + "_port"
                if name and name != selected.get(role):
                    selected[role] = name
                    selected.pop(port, None)
                if getattr(args, port):
                    selected[port] = getattr(args, port)
            return selected

        saved = selected_hosts()
        from entry_mode import selected as direct_record
        from entry_tui import ACTIONS as direct_actions
        from entry_tui import perform as direct_perform

        def routing_context():
            record = direct_record(root, saved)
            saved["_direct_active"] = bool(record and record.get("primary", True))
            return record

        def home_checks():
            record = routing_context()
            if saved["_direct_active"]:
                return (
                    {"connection": {"ok": record.get("check_ok", True), "time": record["checked"]}}
                    if record.get("checked")
                    else {}
                )
            return read_check(root, saved)

        routing_context()

        def perform(
            command, device=None, devices=None, progress=None, connection=None, review=None
        ):
            if command.startswith("entry-") or (
                saved.get("_direct_active") and command in direct_actions
            ):
                try:
                    return direct_perform(
                        root, selected_hosts(), command, device, devices, progress
                    )
                finally:
                    routing_context()
            if command == "cached-devices":
                return cached_devices(root, selected_hosts())
            if command == "this-computer" and not args.profiles_dir:
                local = cached_computer(root, selected_hosts())
                if local:
                    return local
            if command == "app-state":
                return root
            if command in ("backup-export", "backup-restore"):
                from portable import export_backup, restore_backup

                path, password, extra = device
                if command == "backup-export":
                    return export_backup(root, path, password, extra)
                result = restore_backup(root, path, password)
                saved.update(selected_hosts())
                return result
            if command == "qr":
                from guest_qr import create

                return create(root, device)
            action = argparse.Namespace(**vars(args))
            action.command, action.device, action.devices = command, device, devices
            if command == "setup":
                for key, value in connection.items():
                    setattr(action, key, value)
                action.review = review
                action.profiles_dir = None
            try:
                return run_command(action, root, batch, ask, progress)
            finally:
                saved.update(selected_hosts())

        return run(
            perform,
            saved,
            last_check=home_checks,
            draft=lambda: read_draft(root),
            on_screen=bind_screen,
        )
    if args.command in ("share", "revoke"):
        args.device = label(args.device or ask(tr("Device name (e.g. Alex Phone)")))
    if args.command == "share-batch":
        if numbered:
            if args.device or args.prefix is None or args.count is None:
                raise ValueError(tr("Use a names file or both --prefix and --count."))
            args.devices = numbered_names(
                args.prefix, args.count, 1 if args.start is None else args.start
            )
        elif args.device == "-":
            args.devices = device_names(sys.stdin)
        elif args.device:
            args.devices = names_from_file(args.device)
        else:
            raise ValueError(tr("Supply a UTF-8 names file, '-' for stdin, or --prefix and --count."))
    result = run_command(args, root, batch, ask, batch_progress)
    if args.command in ("route", "versions", "alerts-status"):
        print(result)
    if args.command == "diagnose" and not all(row["ok"] for row in result):
        raise SystemExit(1)
    if args.command in GUEST_COMMANDS:
        print_result(args.command, result, args.device)
        if args.command == "share-batch" and any(row.error for row in result.rows):
            raise SystemExit(1)


def batch_progress(index, total, name):
    print(f"[{index}/{total}] {name}", flush=True)


def saved_hosts(root):
    return (
        json.loads((root / "hosts.json").read_text(encoding="utf-8"))
        if (root / "hosts.json").is_file()
        else {}
    )


def run_command(args, root, batch, ask, progress):
    if args.command == "setup" and not shutil.which("curl"):
        raise ValueError(
            tr("Install curl on this computer and reopen setup. It downloads the VPN software and checks HTTPS.")
        )
    prepare_state(root)
    from portable import finish_restore

    with local_lock(root / ".lock"):
        finish_restore(root)
    last = saved_hosts(root)
    names = {
        k: getattr(args, k) or last.get(k) or ask(tr("SSH for ") + k.upper() + tr(" (alias or user@host)"))
        for k in ("a", "b")
    }
    for k in ("a", "b"):
        value = getattr(args, k + "_port") or (
            last.get(k + "_port") if last.get(k) == names[k] else None
        )
        if value is not None and not 1 <= value <= 65535:
            raise ValueError(tr("SSH ports must be between 1 and 65535."))
        names[k + "_port"] = value
    config = args.ssh_config or (
        last.get("ssh_config") if all(last.get(k) == names[k] for k in ("a", "b")) else None
    )
    names["ssh_config"] = str(Path(config).expanduser().resolve()) if config else None
    use_session = (
        args.command == "setup"
        or os.name == "nt"
        and args.command in ("install", "check", "diagnose", "update")
        or last.get("interactive_login")
        and all(names[k] == last.get(k) for k in ("a", "b", "a_port", "b_port"))
    )
    host_type = LoginSession if use_session else Host
    if use_session:
        names["interactive_login"] = True
    with (
        tempfile.TemporaryDirectory(
            prefix="tvpn-", dir=None if os.name == "nt" else "/tmp"
        ) as sockets,
        local_lock(root / ".lock"),
    ):
        hosts = [
            host_type(k.upper(), names[k], names[k + "_port"], names["ssh_config"], sockets, batch)
            for k in ("a", "b")
        ]
        operation = args.command
        draft_path = root / "setup-draft.json"
        if operation == "setup":
            endpoints = {k: names[k] for k in ("a", "b", "a_port", "b_port")}
            old = read_draft(root)
            if old.get("endpoints") == endpoints:
                if old.get("step") == 4 and args.review.resuming:
                    args.resume_internet = old.get("pair")
                for key in ("a_v6", "a_gateway"):
                    if not getattr(args, key) and old.get(key):
                        setattr(args, key, old[key])

            def checkpoint(number):
                data = {"endpoints": endpoints, "step": number}
                if getattr(args, "identified_pair", None):
                    data["pair"] = args.identified_pair
                for key in ("a_v6", "a_gateway"):
                    if getattr(args, key):
                        data[key] = getattr(args, key)
                private(draft_path, json.dumps(data))

            args.review.checkpoint = checkpoint
        try:
            result = execute(args, ask, root, names, hosts, progress)
            if operation in (
                "devices",
                "share",
                "share-batch",
                "revoke",
                "revoke-device",
            ):
                update_device_index(root, names, operation, args.device, result)
            if operation == "setup":
                draft_path.unlink(missing_ok=True)
            if operation == "diagnose":
                if all(row["ok"] for row in result):
                    record_check(root, names, "servers", True)
                    record_check(root, names, "setup", True)
                record_check(root, names, "connection", all(row["ok"] for row in result))
            elif operation == "setup" and result is not None:
                record_check(root, names, "setup", True)
                record_check(root, names, "servers", True)
                if result.profiles:
                    record_check(root, names, "connection", True)
                    remember_computer(root, names, args.identified_pair, args.computer_plan)
            elif (
                operation == "rollback"
                or operation == "status"
                and not getattr(args, "installed", False)
            ):
                from home import pair_file

                status_file = pair_file(root, names)
                status_file.unlink(missing_ok=True)
                (root / "this-computer" / status_file.name).unlink(missing_ok=True)
                device_index(root, names).unlink(missing_ok=True)
                record_check(root, names, "setup", False)
            elif operation in ("check", "status") and getattr(args, "installed", False):
                record_check(root, names, "servers", True)
                if operation == "check":
                    record_check(root, names, "connection", True)
            return result
        except StepStopped as stop:
            checkpoint(stop.number)
            record_check(root, names, "connection" if stop.number == 4 else "setup", False)
            if stop.number == 4:
                record_check(root, names, "setup", True)
                record_check(root, names, "servers", True)
            raise
        except (OSError, RuntimeError, ValueError, subprocess.SubprocessError):
            if operation in ("check", "diagnose", "status", "setup"):
                kind = {"status": "servers", "setup": "setup"}.get(operation, "connection")
                record_check(root, names, kind, False)
            raise
        finally:
            for h in hosts:
                h.close()


def entry():
    try:
        if sys.argv[1:2] == ["direct"]:
            from entry_mode import command

            return command(sys.argv[2:])
        main()
    except (KeyboardInterrupt, EOFError):
        print(tr("\nCancelled."), file=sys.stderr)
        sys.exit(130)
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        print(tr("Error:"), tr(str(exc)), file=sys.stderr)
        sys.exit(1)
