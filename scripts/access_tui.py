"""Interactive setup and device management, using the same operations as the CLI."""

import subprocess

from controller import open_folder
from guest_node import label
from guests import (
    MAX_DEVICES,
    BatchResult,
    device_names,
    names_from_file,
    numbered_names,
)
from setup_wizard import STEPS, setup
from terminal_ui import ListCursor, Screen, read_report, terminal_display


def show_profile(screen, result, perform):
    status = "Reopened" if result.reopened else "Created"
    description = (
        f"{status} profile for {result.name}\n{result.path}\n"
        "In AmneziaVPN, use + → Import from file and select VPN.conf."
    )
    while True:
        choice = screen.choose(
            "Profile ready",
            ["Open folder [O]", "Back", "Show phone QR code", "Check first connection"],
            description,
            initial=1,
            shortcuts={"o": 0},
        )
        if choice is None or choice == 1:
            return
        if choice == 0:
            open_folder(result.path.parent)
        elif choice == 2:
            open_folder(perform("qr", device=result))
            description = (
                "Scan the code in AmneziaVPN, tap Connect, then choose Check first connection."
            )
        else:
            from datetime import datetime

            screen.heading("Waiting for this device")
            screen.note("Tap Connect in AmneziaVPN. Checking B for up to 90 seconds…")
            stamp = perform("handshake", device=result.name)
            description = (
                "B confirmed this device. First observed handshake: "
                + str(datetime.fromtimestamp(stamp).astimezone())
                if stamp
                else "No handshake from this key yet. Check the imported profile and try again."
            )


def create_one(screen, perform):
    screen.heading("Create or reopen a profile")
    screen.note("Give this device a name, such as Alex Phone. An existing name reopens its file.")
    while True:
        entered = input("\n  Device name (blank to go back) > ").strip()
        if not entered:
            return
        try:
            name = label(entered)
            break
        except ValueError as exc:
            screen.note(str(exc), "33")
    screen.note("Connecting to the servers…")
    show_profile(screen, perform("share", device=name), perform)


def browse_devices(screen, perform, revoke):
    screen.heading("Active devices")
    screen.note("Loading devices from server B…")
    devices = list(perform("users"))
    if not devices:
        if revoke:
            screen.choose("No guest devices to revoke", ["Back"])
        elif (
            screen.choose(
                "No guest devices yet",
                ["Create a profile", "Back"],
                "Create a profile for the first phone or computer.",
            )
            == 0
        ):
            create_one(screen, perform)
        return
    cursor = ListCursor()
    while devices:
        title = "Choose a device to revoke" if revoke else "Browse active devices"
        selected = screen.choose(title, devices, searchable=True, cursor=cursor)
        if selected is None:
            return
        name = devices[selected]
        if not revoke:
            screen.heading(name)
            screen.note("Opening this device’s profile…")
            show_profile(screen, perform("share", device=name), perform)
            continue
        choice = screen.choose(
            "Revoke access?",
            ["Keep access", "Revoke access"],
            f"{name}\nAll copies of this profile will stop working.",
        )
        if choice == 1:
            screen.heading("Revoking access")
            revoked = perform("revoke", device=name)
            message = (
                f"Access revoked for {name}." if revoked else f"{name} already has no guest access."
            )
            screen.note(message, "32")
            input("  Press Enter to return. ")
            devices.pop(selected)
            cursor.item = min(selected, len(devices) - 1)


def number_field(screen, prompt, maximum=None, default=None):
    while True:
        raw = input(f"  {prompt} > ").strip() or default
        if not raw or raw.lower() == "q":
            return None
        if raw.isascii() and raw.isdecimal() and len(raw) <= 48:
            value = int(raw)
            if value >= 1 and (maximum is None or value <= maximum):
                return value
        screen.note(
            f"Enter a number from 1 to {maximum}." if maximum else "Enter a positive whole number.",
            "33",
        )


def batch_input(screen):
    mode = screen.choose(
        "Create profiles in bulk",
        ["Numbered names", "Paste a list of names", "Read a names file"],
        section="Bulk profiles",
        hints=["Generate Team-01, Team-02, …", "One device per line", "Import a UTF-8 text file"],
    )
    if mode is None:
        return []
    if mode == 0:
        screen.heading("Numbered names", "Bulk profiles")
        screen.note("Example: Team-01, Team-02, Team-03. Type Q in a number field to go back.")
        while True:
            prefix = input("\n  Name prefix (blank to go back) > ").strip()
            if not prefix:
                return []
            try:
                label(prefix)
            except ValueError as exc:
                screen.note(str(exc), "33")
                continue
            count = number_field(
                screen, f"Number of devices (1–{MAX_DEVICES})", maximum=MAX_DEVICES
            )
            if count is None:
                return []
            start = number_field(screen, "First number [1]", default="1")
            if start is None:
                return []
            try:
                return numbered_names(prefix, count, start)
            except ValueError as exc:
                screen.note(str(exc), "33")
    if mode == 1:
        screen.heading("Paste device names", "Bulk profiles")
        screen.note("One name per line. Finish with a single dot on its own line.")
        while True:
            lines = []
            while True:
                line = input()
                if line.strip() == ".":
                    break
                lines.append(line)
            if not any(s.strip() for s in lines):
                return []
            try:
                return device_names(lines)
            except ValueError as exc:
                screen.note(f"{exc}\nPaste your corrected list, then enter a single dot.", "33")
    screen.heading("Read a names file", "Bulk profiles")
    screen.note("Use a UTF-8 text file with one device name per line.")
    while True:
        path = input("\n  File path (blank to go back) > ").strip()
        if not path:
            return []
        if len(path) >= 2 and path[0] == path[-1] and path[0] in "\"'":
            path = path[1:-1]
        try:
            return names_from_file(path)
        except (OSError, ValueError) as exc:
            screen.note(str(exc), "33")


def confirm_batch(screen, names):
    preview = ", ".join(names[:3])
    if len(names) > 3:
        preview += f"  (+{len(names) - 3} more)"
    while True:
        count = len(names)
        noun = "device name" if count == 1 else "device names"
        choice = screen.choose(
            f"Review {count} {noun}",
            ["Create profiles [Y]", "View all names", "Cancel [N]"],
            preview + "\nExisting device names reopen their profiles on this computer.",
            section="Bulk profiles",
            initial=2,
            shortcuts={"y": 0, "n": 2},
        )
        if choice != 1:
            return choice == 0
        cursor = ListCursor()
        while True:
            view = screen.choose(
                "Names in this batch",
                names,
                searchable=True,
                section="Bulk profiles",
                cursor=cursor,
            )
            if view is None:
                break
            screen.choose("Device name", ["Back"], names[view], section="Bulk profiles")


def inspect_results(screen, names, completed):
    statuses = []
    for name in names:
        row = completed.get(name)
        if row is None:
            statuses.append("Not attempted")
        elif not row.path:
            statuses.append("Failed")
        else:
            statuses.append("Reopened" if row.reopened else "Created")
    cursor = ListCursor()
    while True:
        index = screen.choose(
            "Device results",
            names,
            searchable=True,
            section="Bulk profiles",
            hints=statuses,
            cursor=cursor,
        )
        if index is None:
            return
        name = names[index]
        row = completed.get(name)
        detail = (
            (row.error or str(row.path)) if row else "You can retry this device from Batch results."
        )
        screen.choose(name, ["Back"], statuses[index] + "\n" + detail, section="Bulk profiles")


def batch_results(screen, perform, names):
    completed = {}
    requested = {name.casefold(): name for name in names}
    remaining = names
    while True:
        screen.heading("Creating profiles", "Bulk profiles")
        screen.note("Connecting to the servers…")
        try:
            result = perform("share-batch", devices=remaining, progress=screen.progress)
        finally:
            if screen.ansi:
                print()
        completed.update((requested[row.name.casefold()], row) for row in result.rows)
        pending = [name for name in names if name not in completed]
        rows = [completed[name] for name in names if name in completed]
        remaining = [name for name in names if name not in completed or not completed[name].path]
        ready = [row.path for row in rows if row.path]
        folder = None
        if ready:
            folder = ready[0].parent if len(names) == 1 else ready[0].parent.parent
        description = BatchResult(rows, pending).summary(" · ")
        if folder:
            description += "\n" + str(folder)
        actions = ["View device results"]
        if folder:
            actions.append("Open profiles folder [O]")
        if remaining:
            actions.append(f"Retry unfinished devices ({len(remaining)})")
        actions.append("Back")
        while True:
            choice = screen.choose(
                "Batch results",
                actions,
                description,
                section="Bulk profiles",
                initial=0 if remaining else len(actions) - 1,
                shortcuts={"o": 1} if folder else None,
            )
            if choice is None or choice == len(actions) - 1:
                return
            if choice == 0:
                inspect_results(screen, names, completed)
            elif folder and choice == 1:
                open_folder(folder)
            else:
                break


def run(perform, saved=None, last_check=None, draft=None):
    from home import home_view

    saved = {} if saved is None else saved
    setup_defaults = dict(saved)
    focus, previous_primary = None, None
    with terminal_display() as ansi:
        screen = Screen(ansi)
        while True:
            primary, title, context = home_view(saved, last_check() if last_check else {})
            pending = draft() if draft else {}
            if pending:
                endpoints = pending["endpoints"]
                if any(
                    saved.get(k) != endpoints[k]
                    or (saved.get(k + "_port") or 22) != endpoints[k + "_port"]
                    for k in ("a", "b")
                ):
                    context = (
                        "Unfinished setup · A "
                        + endpoints["a"].rsplit("@", 1)[-1]
                        + " · B "
                        + endpoints["b"].rsplit("@", 1)[-1]
                    )
                context += "\nContinue setup · " + STEPS[pending["step"] - 1]
                if pending["step"] < 4 or not saved.get("a"):
                    primary, title = 4, "Set up my VPN"
            if focus is None or primary != previous_primary:
                focus = primary
            previous_primary = primary
            action = screen.choose(
                title,
                [
                    "Connect a device",
                    "Browse active devices",
                    "Revoke access",
                    "Create profiles in bulk",
                    "Set up my VPN on two servers",
                    "Fix connection",
                    "Which exit does a website use?",
                    "Backup and maintenance",
                    "Update VPN Access",
                ],
                context,
                back="Quit",
                initial=focus,
                section="Your VPN  /  Next step",
                groups={0: "Device access", 4: "Servers"},
                hints=[
                    "One phone or computer",
                    "Find a device by name",
                    "Disconnect a device",
                    "Issue a profile per device",
                    "Install or check your VPN",
                    "Test both profiles from this computer",
                    "Look up a domain, URL or IP",
                    "Move to a new computer and manage servers",
                    "Update or restore the app on this computer",
                ],
            )
            if action is None:
                return
            focus = action
            try:
                if action == 8:
                    from app_update_ui import app_updates

                    app_updates(screen, perform("app-state"))
                elif action == 7:
                    from maintenance_ui import maintenance

                    maintenance(screen, perform)
                elif action == 6:
                    screen.heading("Look up a website")
                    destination = input("  Website or IP (blank to go back) > ").strip()
                    if destination:
                        read_report(screen, "Website route", perform("route", device=destination))
                elif action == 5:
                    from recovery_ui import diagnostic_flow

                    diagnostic_flow(screen, perform)
                elif action == 4:
                    if setup(screen, perform, setup_defaults, pending):
                        focus = 0
                elif action == 3:
                    names = batch_input(screen)
                    if names and confirm_batch(screen, names):
                        batch_results(screen, perform, names)
                elif action == 0:
                    create_one(screen, perform)
                else:
                    browse_devices(screen, perform, revoke=action == 2)
            except KeyboardInterrupt:
                if action == 4:
                    message = "Setup interrupted. Choose Set up my VPN on two servers to continue."
                elif action == 3:
                    message = "Interrupted. You can rerun a batch to reopen completed profiles."
                else:
                    message = "Cancelled."
                screen.note("\n" + message, "33")
                input("  Press Enter to return. ")
            except (ValueError, OSError, RuntimeError, subprocess.CalledProcessError) as exc:
                screen.note(f"\nError: {exc}", "31;1")
                input("  Press Enter to return. ")
