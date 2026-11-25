"""Exercise maintenance on the disposable Ubuntu pair already installed by the wizard."""

import json
import secrets
import shutil

from first_run import NET, ROOT, RU, SERVERS, WORLD, run


def check(folder):
    import cli
    from assets import ensure
    from diagnostics import diagnose
    from guests import GuestAccess
    from login_session import LoginSession
    from maintenance import alerts, deployment, update_pair, updates_plan
    from profiles import amnezia, xray

    key = folder / "maintenance-ssh"
    run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key)
    for role in ("a", "b"):
        run(
            "docker",
            "exec",
            "-i",
            NET + "-" + role,
            "sh",
            "-ec",
            "umask 077; mkdir -p /root/.ssh; cat >> /root/.ssh/authorized_keys",
            input=key.with_suffix(".pub").read_bytes(),
        )
    config = folder / "maintenance-ssh-config"
    config.write_text(
        f"Host *\n UserKnownHostsFile {folder}/known\n IdentitiesOnly yes\n IdentityFile {key}\n"
    )
    state = folder / "state"
    with_key = [
        LoginSession(r.upper(), "root@" + SERVERS[r][0], 22, config, folder, True)
        for r in ("a", "b")
    ]
    try:
        a, b = with_key
        ib = b.read("discover.py")
        p = ib["owned"]["plan"]
        ia = a.read("discover.py", p["b6"])
        pair = ib["owned"]["pair"]
        deps = [deployment(h.role, "new", pair, p, ia, ib) for h in with_key]
        bins = ensure(state / "cache")
        owner = state / pair / "profiles"
        targets = b.read("audit.py", "B", "new", "v4", json.dumps(p))[:2]
        results = diagnose(with_key, p, owner, bins, targets)
        assert all(r["ok"] for r in results), results
        for ip, exit in ((RU, "A"), (WORLD, "B")):
            row = b.read("route_node.py", "new", ip)["addresses"][0]
            assert row["exit"] == exit, row
        access = GuestAccess(b, ib, state)
        guest = access.issue("Lab guest", p)
        profiles = folder / "guest"
        profiles.mkdir()
        shutil.copy(guest.path, profiles / "A-AmneziaVPN.conf")
        amnezia(profiles, "A", bins, targets, False)
        assert access.wait_for_handshake("Lab guest", 5) > 0
        row = next(item for item in access.inventory() if item["name"] == "Lab guest")
        assert row["seen"] > 0 and row["local"] and row["public"] == guest.public
        from guests import export_for_sharing

        shared = export_for_sharing(access.issue("Lab guest", p, expected=row["public"]))
        assert shared.name == "Lab guest.conf" and shared.read_bytes() == guest.path.read_bytes()
        assert access.revoke("Lab guest", expected=row["public"])
        assert not shared.exists()
        print(
            "Authenticated guest, matching peer handshake, independent A/B route choices and both owner profiles verified.",
            flush=True,
        )
        alerts(with_key, deps, "enable")
        for r in ("a", "b"):
            run("docker", "exec", NET + "-" + r, "systemctl", "start", "two-vps-alerts.service")
        assert alerts(with_key, deps, "status").count("healthy at") == 2
        alerts(with_key, deps, "disable")
        assert alerts(with_key, deps, "status").count("Off") == 2
        # Only this disposable B is modified. The wrapper leaves real handshakes and HTTPS intact.
        root = "/opt/two-vps-vpn/bin"
        wrapper = f'#!/bin/sh\nif [ "$1" = version ]; then echo "Xray 1.0.0"; exit; fi\nexec {root}/original-xray "$@"\n'
        run(
            "docker",
            "exec",
            "-i",
            NET + "-b",
            "sh",
            "-ec",
            f"cp -p {root}/xray {root}/original-xray; cat > {root}/fixture; chmod 755 {root}/fixture; mv {root}/fixture {root}/xray",
            input=wrapper.encode(),
        )
        plan = updates_plan(with_key, deps, bins)
        assert plan["B"]["files"]["xray"]["change"]

        def verify():
            cli.verify_servers(with_key, p, "new", wait=True)
            xray(owner, "A", bins, targets)
            amnezia(owner, "A", bins, targets, False)

        count = 0

        def mismatched_exit():
            nonlocal count
            count += 1
            if count == 2:
                xray(owner, "A", bins, [dict(targets[0], Expect="192.0.2.199")])
                raise AssertionError("A deliberately wrong HTTPS exit passed")
            verify()

        try:
            update_pair(with_key, deps, plan, bins, mismatched_exit, "apply")
        except RuntimeError as exc:
            assert "Previous software restored and tested" in str(exc), exc
        else:
            raise AssertionError("The failed update was confirmed")
        assert (
            updates_plan(with_key, deps, bins)["B"]["files"]["xray"]["hash"]
            == plan["B"]["files"]["xray"]["hash"]
        )
        update_pair(with_key, deps, plan, bins, verify, "apply")
        newer = updates_plan(with_key, deps, bins)
        assert not newer["B"]["files"]["xray"]["change"]
        update_pair(with_key, deps, newer, bins, verify, "restore")
        assert (
            updates_plan(with_key, deps, bins)["B"]["files"]["xray"]["hash"]
            == plan["B"]["files"]["xray"]["hash"]
        )
        row = plan["B"]["files"]["xray"]
        tx = secrets.token_hex(12)
        remote = ROOT / "scripts/update_node.py"
        b.rpc(
            "update-stage",
            deps[1],
            [remote, bins / "xray"],
            {
                "id": tx,
                "files": {
                    "xray": {
                        "old": row["hash"],
                        "new": row["target_hash"],
                        "version": row["target"],
                    }
                },
            },
        )
        b.rpc("update-activate", deps[1], [remote], {"id": tx})
        run(
            "docker",
            "exec",
            NET + "-b",
            "python3",
            "-c",
            "import json,pathlib;p=pathlib.Path('/var/lib/two-vps-ops/upgrades/pending.json');d=json.loads(p.read_text());d['deadline']=0;p.write_text(json.dumps(d))",
        )
        run("docker", "exec", NET + "-b", "systemctl", "start", "two-vps-update-guard.service")
        final = updates_plan(with_key, deps, bins)["B"]
        assert not final["pending"] and final["files"]["xray"]["hash"] == row["hash"]
        verify()
        print(
            "Alerts, verified upgrade, HTTPS failure rollback, manual restore and independent watchdog passed.",
            flush=True,
        )
    finally:
        for h in with_key:
            h.close()
