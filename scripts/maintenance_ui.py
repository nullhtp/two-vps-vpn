"""Local backup and server-maintenance screens."""

from pathlib import Path

from terminal_ui import read_report


def backup(screen, perform, choice=None):
    from forms import FieldError, form

    if choice is None:
        choice = screen.choose(
            "Move to another computer",
            ["Create encrypted backup", "Restore encrypted backup", "Back"],
            "Keep the password separately from your encrypted backup.",
        )
    if choice not in (0, 1):
        return
    title = "Create encrypted backup" if choice == 0 else "Restore encrypted backup"
    fields = {"path": "Backup file path"}
    if choice == 0:
        fields["extra"] = "External profiles folder (optional)"
    fields["password"] = "Backup password"
    if choice == 0:
        fields["repeat"] = "Repeat password"
    data = dict(screen.drafts.get(title, {}))

    def validate():
        if not data.get("path", "").strip():
            raise FieldError("path", "Enter the backup file path.")
        if not data.get("password"):
            raise FieldError("password", "Enter the backup password.")
        if choice == 0 and data.get("repeat") != data["password"]:
            raise FieldError("repeat", "The two passwords differ.")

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
        "Backup saved" if choice == 0 else "Restore complete", ["Back"], f"{count} files · {path}"
    )


def maintenance(screen, perform):
    while True:
        section = screen.choose(
            "Backup and maintenance",
            ["Move to another computer", "Server alerts", "Software updates", "Routing profiles", "Back"],
            hints=[
                "Save or restore your encrypted backup",
                "Check the IPv6 link and country database",
                "Review versions and rollback",
                "Direct Russian exit or original profiles",
                "Return home",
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
        "Server alerts",
        ["Enable or change alerts", "Disable alerts", "Back"],
        info,
        initial=2,
    )
    if choice == 0:
        screen.heading("Enable server alerts")
        screen.note(
            "After three failed checks, record an incident. Record recovery when healthy again. Checks run every minute on the servers."
        )
        url = screen.ask(
            "HTTPS webhook URL", secret=True, description="Leave blank for the server log only."
        )
        if url is None:
            return
        url = url.strip()
        screen.choose("Server alerts", ["Back"], perform("alerts", device=("enable", url)))
    elif choice == 1:
        screen.choose("Server alerts", ["Back"], perform("alerts", device=("disable",)))


def updates(screen, perform):
    from maintenance import update_text

    screen.heading("Review software updates")
    screen.note("Reading installed versions and verifying the pinned release files…")
    plan = perform("update", device=("plan", None))
    actions = ["View SHA-256 checksums"]
    if any(row["change"] for info in plan.values() for row in info["files"].values()) and not any(
        info["pending"] for info in plan.values()
    ):
        actions.append("Install reviewed update")
    if any(info["pending"] or info["last"] for info in plan.values()):
        actions.append("Restore previous software")
    actions.append("Back")
    while True:
        choice = screen.choose(
            "Installed and candidate versions", actions, update_text(plan), initial=len(actions) - 1
        )
        if choice is None or choice == len(actions) - 1:
            return
        if choice == 0:
            read_report(screen, "File checksums", update_text(plan, hashes=True))
            continue
        operation = "apply" if actions[choice].startswith("Install") else "restore"
        confirm = screen.choose(
            "Allow a brief VPN interruption?",
            ["Keep current software", actions[choice]],
            "Affected VPN connections may disconnect. Keep this terminal open for the HTTPS checks.",
        )
        if confirm == 1:
            screen.heading(actions[choice])
            message = perform("update", device=(operation, plan))
            screen.choose("Software maintenance", ["Back"], message)
        return
