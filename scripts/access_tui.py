"""Interactive setup and device management, using the same operations as the CLI."""

import subprocess

from controller import open_folder
from device_ui import connect_computer, device_action, devices, give_access
from finder import HOME, find
from guest_node import label
from guests import (
    MAX_DEVICES,
    BatchResult,
    device_names,
    names_from_file,
    numbered_names,
)
from setup_wizard import STEPS, setup
from terminal_ui import ListCursor, Navigate, Screen, read_report, terminal_display


def batch_input(screen):
    from forms import FieldError, form

    mode = screen.choose(
        "Create profiles in bulk",
        ["Numbered names", "Paste a list of names", "Read a names file"],
        section="Bulk profiles",
        hints=["Generate Team-01, Team-02, …", "One device per line", "Import a UTF-8 text file"],
    )
    if mode is None:
        return []
    if mode == 0:
        data = screen.drafts.setdefault(
            "numbered-devices", {"prefix": "", "count": "", "start": "1"}
        )

        def validate():
            try:
                label(data["prefix"])
            except ValueError as exc:
                raise FieldError("prefix", str(exc)) from None
            for field in ("count", "start"):
                raw = data[field]
                if (
                    not raw.isascii()
                    or not raw.isdecimal()
                    or len(raw) > 12
                    or not 1 <= int(raw)
                    or field == "count"
                    and int(raw) > MAX_DEVICES
                ):
                    message = (
                        f"Enter a count between 1 and {MAX_DEVICES}."
                        if field == "count"
                        else "Enter a positive starting number."
                    )
                    raise FieldError(field, message)

        if form(
            screen,
            "Numbered names",
            {"prefix": "Name prefix", "count": "Device count", "start": "First number"},
            data,
            validate=validate,
            section="Bulk profiles",
            submit="Review names",
        ):
            names = numbered_names(data["prefix"], int(data["count"]), int(data["start"]))
            screen.drafts.pop("numbered-devices", None)
            return names
        return []
    title = "Paste device names" if mode == 1 else "Read a names file"
    value = ""
    message = "One device name per line." if mode == 1 else "Enter the path to a UTF-8 file."
    while True:
        value = screen.ask(title, default=value, multiline=mode == 1, description=message)
        if not value:
            return []
        try:
            return (
                device_names(value.splitlines())
                if mode == 1
                else names_from_file(value.strip().strip('"').strip("'"))
            )
        except (OSError, ValueError) as exc:
            message = str(exc)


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


def run(perform, saved=None, last_check=None, draft=None, on_screen=None):
    from app_update_ui import app_updates
    from home import home_view
    from maintenance_ui import backup, maintenance, updates
    from recovery_ui import diagnostic_flow

    saved = {} if saved is None else saved
    setup_defaults = dict(saved)
    focus, previous_primary = None, None
    action, value = "home", None
    with terminal_display() as ansi:
        screen = Screen(ansi)
        if on_screen:
            on_screen(screen)
        screen.finder = lambda: find(
            screen, perform, configured=bool(saved.get("a") and saved.get("b"))
        )
        while True:
            try:
                screen.device_server = "A" if saved.get("_direct_active") else "B"
                if action == "home":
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
                    choice = screen.choose(
                        title,
                        [r[1] for r in HOME],
                        context,
                        back="Quit",
                        initial=focus,
                        section="Your VPN  /  Next step",
                        groups={0: "Device access", 4: "Servers"},
                        hints=[
                            "Use your own VPN profile",
                            "Create a separate guest profile",
                            "Search, share or revoke",
                            "Issue a profile per device",
                            "Install or check your VPN",
                            "Test connections from here",
                            "See a website’s route",
                            "Backups, alerts and updates",
                            "Update this app",
                        ],
                    )
                    if choice is None:
                        return
                    focus, action, value = choice, HOME[choice][0], None
                if action in ("local", "give", "devices") and not (
                    saved.get("a") and saved.get("b")
                ):
                    next_step = screen.choose(
                        "Set up your two servers first",
                        ["Set up my VPN", "Back"],
                        "Have the IP address and login for each server ready. The wizard can also open an existing installation.",
                        section="First use",
                    )
                    if next_step != 0:
                        action, value = "home", None
                        continue
                    action, value = "setup", None
                if action == "local":
                    connect_computer(screen, perform)
                elif action == "give":
                    give_access(screen, perform)
                elif action in ("devices", "open-device"):
                    devices(screen, perform, value["name"] if value else None)
                elif action == "device-action":
                    row, command = value
                    device_action(screen, perform, row, command)
                elif action == "lookup-devices":
                    screen.heading("Searching devices on " + screen.device_server, "Find")
                    rows = perform("devices")
                    find(screen, perform, query=value, rows=rows)
                elif action == "bulk":
                    names = batch_input(screen)
                    if names and confirm_batch(screen, names):
                        batch_results(screen, perform, names)
                elif action == "setup":
                    if setup(screen, perform, setup_defaults, draft() if draft else None):
                        focus = 0
                elif action == "check":
                    if saved.get("_direct_active"):
                        screen.heading("Checking direct Russian exit", "Connection")
                        perform("entry-check")
                        screen.choose(
                            "Both paths passed",
                            ["Back"],
                            "Russian sites saw A. Other sites saw B through the encrypted IPv6 link.",
                        )
                    else:
                        diagnostic_flow(screen, perform)
                elif action == "route":
                    destination = screen.ask(
                        "Which exit does a website use?",
                        description="Enter a website or an IP address.",
                    )
                    if destination:
                        read_report(
                            screen,
                            "Website route",
                            perform("route", device=destination.strip()),
                        )
                elif action == "maintenance":
                    maintenance(screen, perform)
                elif action in ("backup-create", "backup-restore"):
                    backup(screen, perform, 0 if action == "backup-create" else 1)
                elif action == "alerts":
                    from maintenance_ui import server_alerts

                    server_alerts(screen, perform)
                elif action == "update-servers":
                    updates(screen, perform)
                elif action == "update-app":
                    app_updates(screen, perform("app-state"))
            except Navigate as jump:
                action, value = jump.action, jump.device
                continue
            except (
                KeyboardInterrupt,
                ValueError,
                OSError,
                RuntimeError,
                subprocess.CalledProcessError,
            ) as exc:
                message = (
                    str(exc)
                    if not isinstance(exc, KeyboardInterrupt)
                    else "You can return to this task from Home."
                )
                try:
                    screen.choose(
                        "Interrupted"
                        if isinstance(exc, KeyboardInterrupt)
                        else "Action needs attention",
                        ["Back"],
                        message,
                    )
                except Navigate as jump:
                    action, value = jump.action, jump.device
                    continue
            action, value = "home", None
