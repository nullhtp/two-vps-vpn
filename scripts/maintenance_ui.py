"""Local backup and server-maintenance screens."""

from getpass import getpass
from pathlib import Path


def entered_path(prompt):
    text = input("  " + prompt + " > ").strip()
    if not text:
        return None
    return Path(text.strip('"').strip("'")).expanduser()


def backup(screen, perform):
    choice = screen.choose(
        "Move to another computer",
        ["Create encrypted backup", "Restore encrypted backup", "Back"],
        "Your server logins, owner profiles and issued guest keys travel together. Keep the password separately.",
    )
    if choice not in (0, 1):
        return
    screen.heading("Create encrypted backup" if choice == 0 else "Restore encrypted backup")
    path = entered_path("Backup file path (blank to go back)")
    if path is None:
        return
    extra = None
    if choice == 0:
        extra = entered_path("External owner profiles folder, if any (Enter to skip)")
    password = getpass("  Backup password > ")
    if choice == 0 and password != getpass("  Repeat password > "):
        raise ValueError("Passwords differ. Try again.")
    count = perform(
        "backup-export" if choice == 0 else "backup-restore", device=(path, password, extra)
    )
    screen.choose(
        "Backup saved" if choice == 0 else "Restore complete", ["Back"], f"{count} files · {path}"
    )


def maintenance(screen, perform):
    while True:
        section = screen.choose(
            "Backup and maintenance",
            ["Move to another computer", "Server alerts", "Software updates", "Back"],
            hints=[
                "Save or restore your encrypted backup",
                "Check the IPv6 link and country database",
                "Review versions and rollback",
                "Return home",
            ],
        )
        if section is None or section == 3:
            return
        if section == 0:
            backup(screen, perform)
        elif section == 1:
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
                url = getpass("  HTTPS webhook URL (Enter for server log only) > ").strip()
                screen.choose("Server alerts", ["Back"], perform("alerts", device=("enable", url)))
            elif choice == 1:
                screen.choose("Server alerts", ["Back"], perform("alerts", device=("disable",)))
        elif section == 2:
            updates(screen, perform)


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
            screen.heading("File checksums")
            print(update_text(plan, hashes=True))
            input("  Press Enter to return. ")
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
