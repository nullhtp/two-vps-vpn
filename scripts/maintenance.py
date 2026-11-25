"""Coordinate authenticated maintenance operations across the two known servers."""

import secrets
from datetime import datetime

from assets import ROOT
from i18n import tr


def deployment(role, layout, pair, plan, info_a, info_b):
    return {
        "role": role,
        "layout": layout,
        "pair": pair,
        "plan": dict(plan, a_machine=info_a["machine"], b_machine=info_b["machine"]),
    }


def alerts(hosts, deps, operation, webhook=""):
    script = ROOT / "scripts/alerts_node.py"
    if operation == "status":
        lines = []
        for host, dep in zip(hosts, deps):
            r = host.rpc("alerts-status", dep, [script])
            check = (
                (
                    (tr("healthy") if r["healthy"] else tr("needs attention"))
                    + tr(" at ")
                    + str(datetime.fromtimestamp(r["checked"]).astimezone())
                )
                if r["checked"]
                else tr("awaiting first check")
            )
            lines.append(
                f"{host.role} · {tr('Enabled' if r['enabled'] else 'Off')} · {check}"
                + (tr(" · webhook") if r["webhook"] else tr(" · server log"))
            )
            if r["pending"]:
                lines.append(tr("  {0} notifications awaiting delivery").format(r['pending']))
            for event in r["history"][-5:]:
                lines.append(
                    tr("  {0:%m-%d %H:%M}  {1} · {2}").format(
                        datetime.fromtimestamp(event["at"]).astimezone(),
                        event["event"],
                        event["check"],
                    )
                    + (
                        tr(" · {0}s").format(event["duration_seconds"])
                        if event["event"] == "recovery"
                        else ""
                    )
                )
        return "\n".join(lines)
    if operation not in ("enable", "disable"):
        raise ValueError(tr("Unknown alert operation."))
    options = {"id": secrets.token_hex(12), "webhook": webhook}
    touched = []
    try:
        for h, dep in zip(hosts, deps):
            touched.append((h, dep))
            h.rpc("alerts-" + operation, dep, [script], options)
    except BaseException:
        for h, dep in reversed(touched):
            try:
                h.rpc("alerts-undo", dep, [script], {"id": options["id"]})
            except Exception:
                print(tr("Check Alerts on {0}; its settings could not be confirmed.").format(h.role), flush=True)
        raise
    return tr("Alerts ") + tr("enabled" if operation == "enable" else "disabled") + tr(" on A and B.")


def version_tuple(value):
    from re import fullmatch

    if not fullmatch(r"v[0-9]+(?:\.[0-9]+)+", value):
        return None
    return tuple(int(n) for n in value[1:].split("."))


def updates_plan(hosts, deps, bins):
    from assets import VERSIONS, digest

    pins = {
        "xray": VERSIONS["xray_version"],
        "amneziawg-go": VERSIONS["awg_go"],
        "awg": VERSIONS["awg_tools"]["version"],
    }
    hashes = {k: digest(bins / k) for k in pins}
    plan = {}
    for host, dep in zip(hosts, deps):
        data = host.rpc("update-inspect", dep, [ROOT / "scripts/update_node.py"])
        for row in data["files"].values():
            target = pins[row["name"]]
            current = version_tuple(row["version"])
            row.update(target=target, target_hash=hashes[row["name"]])
            row["change"] = current is not None and current < version_tuple(target)
        plan[host.role] = data
    return plan


def update_text(plan, hashes=False):
    lines = []
    for role, info in plan.items():
        lines.append(tr("Server {0}").format(role))
        units = set()
        for key, row in info["files"].items():
            suffix = (
                tr(" · update")
                if row["change"]
                else (tr(" · identify manually") if row["version"] == "unknown" else tr(" · keep"))
            )
            lines.append(f"  {key}   {row['version']} → {row['target']}{suffix}")
            if hashes:
                lines += [
                    tr("  Installed SHA-256: ") + row["hash"],
                    tr("  Candidate SHA-256: ") + row["target_hash"],
                ]
            if row["change"]:
                units.update(row["services"])
        lines.append(tr("  Restart: ") + (", ".join(sorted(units)) or tr("none")))
        if info["pending"]:
            lines.append(tr("  Unconfirmed update. Restore it before starting another."))
    return "\n".join(lines)


def update_pair(hosts, deps, plan, bins, verify, operation):
    script = ROOT / "scripts/update_node.py"
    if operation == "restore":
        pending = {data["pending"] for data in plan.values() if data["pending"]}
        previous = {data["last"] for data in plan.values() if data["last"]}
        ids = pending or previous
        if len(ids) != 1:
            raise ValueError(tr("No single common update is available to restore."))
        txid = next(iter(ids))
        for h, dep in zip(hosts, deps):
            h.rpc("update-restore", dep, [script], {"id": txid})
        verify()
        return tr("Previous executables restored. Both profiles passed the HTTPS exit checks.")
    if any(v["pending"] for v in plan.values()):
        raise ValueError(tr("Restore the pending update first."))
    if not any(r["change"] for v in plan.values() for r in v["files"].values()):
        return tr("No newer pinned versions are available.")
    verify()
    txid = secrets.token_hex(12)
    touched = []
    try:
        for host, dep in zip(hosts, deps):
            changes = {k: r for k, r in plan[host.role]["files"].items() if r["change"]}
            files = {
                k: {"old": r["hash"], "new": r["target_hash"], "version": r["target"]}
                for k, r in changes.items()
            }
            programs = sorted({bins / r["name"] for r in changes.values()})
            touched.append((host, dep))
            host.rpc("update-stage", dep, [script, *programs], {"files": files, "id": txid})
        for host, dep in reversed(touched):
            host.rpc("update-activate", dep, [script], {"id": txid})
        verify()
        for host, dep in touched:
            host.rpc("update-commit", dep, [script], {"id": txid})
    except BaseException as exc:
        failures = []
        for host, dep in touched:
            try:
                host.rpc("update-restore", dep, [script], {"id": txid})
            except (OSError, RuntimeError) as err:
                failures.append(f"{host.role}: {err}")
        if failures:
            raise RuntimeError(
                tr("Rollback needs attention. An armed server retries at its deadline. ")
                + " ".join(failures)
            ) from exc
        try:
            verify()
        except (OSError, RuntimeError, ValueError) as after:
            raise RuntimeError(
                tr("Previous software restored. Its connection check failed: {0}").format(after)
            ) from exc
        raise RuntimeError(
            tr("Update failed. Previous software restored and tested. {0}").format(exc)
        ) from exc
    return tr("Update installed. Both profiles passed HTTPS through A and B; the previous software is available to restore.")
