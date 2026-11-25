"""Local backup and server-maintenance screens."""

from pathlib import Path

from i18n import tr
from terminal_ui import read_report


def backup(screen, perform, choice=None):
    from forms import FieldError, form

    if choice is None:
        choice = screen.choose(
            tr("Move to another computer"),
            [tr("Create encrypted backup"), tr("Restore encrypted backup"), tr("Back")],
            tr("Keep the password separately from your encrypted backup."),
        )
    if choice not in (0, 1):
        return
    title = tr("Create encrypted backup") if choice == 0 else tr("Restore encrypted backup")
    fields = {"path": tr("Backup file path")}
    if choice == 0:
        fields["extra"] = tr("External profiles folder (optional)")
    fields["password"] = tr("Backup password")
    if choice == 0:
        fields["repeat"] = tr("Repeat password")
    data = dict(screen.drafts.get(title, {}))

    def validate():
        if not data.get("path", "").strip():
            raise FieldError("path", tr("Enter the backup file path."))
        if not data.get("password"):
            raise FieldError("password", tr("Enter the backup password."))
        if choice == 0 and data.get("repeat") != data["password"]:
            raise FieldError("repeat", tr("The two passwords differ."))

    try:
        if not form(
            screen,
            title,
            fields,
            data,
            validate=validate,
            secret={"password", "repeat"},
            submit=title,
        ):
            return
        path = Path(data["path"].strip().strip('"').strip("'")).expanduser()
        extra = data.get("extra", "").strip().strip('"').strip("'")
        count = perform(
            "backup-export" if choice == 0 else "backup-restore",
            device=(path, data["password"], Path(extra).expanduser() if extra else None),
        )
    finally:
        screen.drafts[title] = {k: v for k, v in data.items() if k in ("path", "extra")}
    screen.drafts.pop(title, None)
    screen.choose(
        tr("Backup saved") if choice == 0 else tr("Restore complete"), [tr("Back")], tr("{0} files · {1}").format(count, path)
    )


def maintenance(screen, perform):
    while True:
        section = screen.choose(
            tr("Backup and maintenance"),
            [
                tr("Move to another computer"),
                tr("Server alerts"),
                tr("Software updates"),
                tr("Routing profiles"),
                tr("Back"),
            ],
            hints=[
                tr("Save or restore your encrypted backup"),
                tr("Check the IPv6 link and country database"),
                tr("Review versions and rollback"),
                tr("Direct Russian exit or original profiles"),
                tr("Return home"),
            ],
        )
        if section is None or section == 4:
            return
        if section == 0:
            backup(screen, perform)
        elif section == 1:
            server_alerts(screen, perform)
        elif section == 2:
            updates(screen, perform)
        elif section == 3:
            from entry_tui import settings

            settings(screen,perform)


def server_alerts(screen, perform):
    info = perform("alerts", device=("status",))
    choice = screen.choose(
        tr("Server alerts"),
        [tr("Enable or change alerts"), tr("Disable alerts"), tr("Back")],
        info,
        initial=2,
    )
    if choice == 0:
        screen.heading(tr("Enable server alerts"))
        screen.note(
            tr("After three failed checks, record an incident. Record recovery when healthy again. Checks run every minute on the servers.")
        )
        url = screen.ask(
            tr("HTTPS webhook URL"), secret=True, description=tr("Leave blank for the server log only.")
        )
        if url is None:
            return
        url = url.strip()
        screen.choose(tr("Server alerts"), [tr("Back")], perform("alerts", device=("enable", url)))
    elif choice == 1:
        screen.choose(tr("Server alerts"), [tr("Back")], perform("alerts", device=("disable",)))


def updates(screen, perform):
    from maintenance import update_text

    screen.heading(tr("Review software updates"))
    screen.note(tr("Reading installed versions and verifying the pinned release files…"))
    plan = perform("update", device=("plan", None))
    actions = [tr("View SHA-256 checksums")]
    if any(row["change"] for info in plan.values() for row in info["files"].values()) and not any(
        info["pending"] for info in plan.values()
    ):
        actions.append(tr("Install reviewed update"))
    if any(info["pending"] or info["last"] for info in plan.values()):
        actions.append(tr("Restore previous software"))
    actions.append(tr("Back"))
    while True:
        choice = screen.choose(
            tr("Installed and candidate versions"), actions, update_text(plan), initial=len(actions) - 1
        )
        if choice is None or choice == len(actions) - 1:
            return
        if choice == 0:
            read_report(screen, tr("File checksums"), update_text(plan, hashes=True))
            continue
        operation = "apply" if actions[choice] == tr("Install reviewed update") else "restore"
        confirm = screen.choose(
            tr("Allow a brief VPN interruption?"),
            [tr("Keep current software"), actions[choice]],
            tr(
                "Affected VPN connections may disconnect. Keep this terminal open for the HTTPS checks."
            ),
        )
        if confirm == 1:
            screen.heading(actions[choice])
            message = perform("update", device=(operation, plan))
            screen.choose(tr("Software maintenance"), [tr("Back")], message)
        return
