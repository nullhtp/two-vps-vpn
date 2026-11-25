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
from i18n import LANGUAGES, current, save_language, tr
from setup_wizard import STEPS, setup
from terminal_ui import ListCursor, Navigate, Screen, read_report, terminal_display


def batch_input(screen):
    from forms import FieldError, form

    mode = screen.choose(
        tr("Create profiles in bulk"),
        [tr("Numbered names"), tr("Paste a list of names"), tr("Read a names file")],
        section=tr("Bulk profiles"),
        hints=[
            tr("Generate Team-01, Team-02, …"),
            tr("One device per line"),
            tr("Import a UTF-8 text file"),
        ],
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
                raise FieldError("prefix", tr(str(exc))) from None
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
                        tr("Enter a count between 1 and {0}.").format(MAX_DEVICES)
                        if field == "count"
                        else tr("Enter a positive starting number.")
                    )
                    raise FieldError(field, message)

        if form(
            screen,
            tr("Numbered names"),
            {"prefix": tr("Name prefix"), "count": tr("Device count"), "start": tr("First number")},
            data,
            validate=validate,
            section=tr("Bulk profiles"),
            submit=tr("Review names"),
        ):
            names = numbered_names(data["prefix"], int(data["count"]), int(data["start"]))
            screen.drafts.pop("numbered-devices", None)
            return names
        return []
    title = tr("Paste device names") if mode == 1 else tr("Read a names file")
    value = ""
    message = tr("One device name per line.") if mode == 1 else tr("Enter the path to a UTF-8 file.")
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
            message = tr(str(exc))


def confirm_batch(screen, names):
    preview = ", ".join(names[:3])
    if len(names) > 3:
        preview += tr("  (+{0} more)").format(len(names) - 3)
    while True:
        count = len(names)
        title = tr("Review {0} device name" if count == 1 else "Review {0} device names").format(count)
        choice = screen.choose(
            title,
            [tr("Create profiles [Y]"), tr("View all names"), tr("Cancel [N]")],
            preview + tr("\nExisting device names reopen their profiles on this computer."),
            section=tr("Bulk profiles"),
            initial=2,
            shortcuts={"y": 0, "n": 2},
        )
        if choice != 1:
            return choice == 0
        cursor = ListCursor()
        while True:
            view = screen.choose(
                tr("Names in this batch"),
                names,
                searchable=True,
                section=tr("Bulk profiles"),
                cursor=cursor,
            )
            if view is None:
                break
            screen.choose(tr("Device name"), [tr("Back")], names[view], section=tr("Bulk profiles"))


def inspect_results(screen, names, completed):
    statuses = []
    for name in names:
        row = completed.get(name)
        if row is None:
            statuses.append(tr("Not attempted"))
        elif not row.path:
            statuses.append(tr("Failed"))
        else:
            statuses.append(tr("Reopened") if row.reopened else tr("Created"))
    cursor = ListCursor()
    while True:
        index = screen.choose(
            tr("Device results"),
            names,
            searchable=True,
            section=tr("Bulk profiles"),
            hints=statuses,
            cursor=cursor,
        )
        if index is None:
            return
        name = names[index]
        row = completed.get(name)
        detail = (
            (row.error or str(row.path)) if row else tr("You can retry this device from Batch results.")
        )
        screen.choose(name, [tr("Back")], statuses[index] + "\n" + detail, section=tr("Bulk profiles"))


def batch_results(screen, perform, names):
    completed = {}
    requested = {name.casefold(): name for name in names}
    remaining = names
    while True:
        screen.heading(tr("Creating profiles"), tr("Bulk profiles"))
        screen.note(tr("Connecting to the servers…"))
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
        actions = [tr("View device results")]
        if folder:
            actions.append(tr("Open profiles folder [O]"))
        if remaining:
            actions.append(tr("Retry unfinished devices ({0})").format(len(remaining)))
        actions.append(tr("Back"))
        while True:
            choice = screen.choose(
                tr("Batch results"),
                actions,
                description,
                section=tr("Bulk profiles"),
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
                                tr("Unfinished setup · A ")
                                + endpoints["a"].rsplit("@", 1)[-1]
                                + " · B "
                                + endpoints["b"].rsplit("@", 1)[-1]
                            )
                        context += tr("\nContinue setup · ") + tr(STEPS[pending["step"] - 1])
                        if pending["step"] < 4 or not saved.get("a"):
                            primary, title = 4, tr("Set up my VPN")
                    if focus is None or primary != previous_primary:
                        focus = primary
                    previous_primary = primary
                    choice = screen.choose(
                        title,
                        [tr(row[1]) for row in HOME],
                        context,
                        back=tr("Quit"),
                        initial=focus,
                        section=tr("Your VPN  /  Next step"),
                        home=True,
                        shortcuts={"l": 9, "д": 9},
                        groups={0: tr("Device access"), 4: tr("Servers")},
                        hints=[
                            tr("Use your own VPN profile"),
                            tr("Create a separate guest profile"),
                            tr("Search, share or revoke"),
                            tr("Issue a profile per device"),
                            tr("Install or check your VPN"),
                            tr("Test connections from here"),
                            tr("See a website’s route"),
                            tr("Backups, alerts and updates"),
                            tr("Update this app"),
                            tr("Change the interface language"),
                        ],
                    )
                    if choice is None:
                        return
                    focus, action, value = choice, HOME[choice][0], None
                if action in ("local", "give", "devices") and not (
                    saved.get("a") and saved.get("b")
                ):
                    next_step = screen.choose(
                        tr("Set up your two servers first"),
                        [tr("Set up my VPN"), tr("Back")],
                        tr(
                            "Have the IP address and login for each server ready. The wizard can also open an existing installation."
                        ),
                        section=tr("First use"),
                    )
                    if next_step != 0:
                        action, value = "home", None
                        continue
                    action, value = "setup", None
                if action == "language":
                    choice = screen.choose(
                        tr("Choose your language"),
                        ["Русский", "English"],
                        section="Language / Язык",
                        initial=LANGUAGES.index(current()),
                    )
                    if choice is not None:
                        save_language(perform("app-state"), LANGUAGES[choice])
                elif action == "local":
                    connect_computer(screen, perform)
                elif action == "give":
                    give_access(screen, perform)
                elif action in ("devices", "open-device"):
                    devices(screen, perform, value["name"] if value else None)
                elif action == "device-action":
                    row, command = value
                    device_action(screen, perform, row, command)
                elif action == "lookup-devices":
                    screen.heading(tr("Searching devices on ") + screen.device_server, tr("Find"))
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
                        screen.heading(tr("Checking direct Russian exit"), tr("Connection"))
                        perform("entry-check")
                        screen.choose(
                            tr("Both paths passed"),
                            [tr("Back")],
                            tr(
                                "Russian sites saw A. Other sites saw B through the encrypted IPv6 link."
                            ),
                        )
                    else:
                        diagnostic_flow(screen, perform)
                elif action == "route":
                    destination = screen.ask(
                        tr("Which exit does a website use?"),
                        description=tr("Enter a website or an IP address."),
                    )
                    if destination:
                        read_report(
                            screen,
                            tr("Website route"),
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
                    tr(str(exc))
                    if not isinstance(exc, KeyboardInterrupt)
                    else tr("You can return to this task from Home.")
                )
                try:
                    screen.choose(
                        tr("Interrupted")
                        if isinstance(exc, KeyboardInterrupt)
                        else tr("Action needs attention"),
                        [tr("Back")],
                        message,
                    )
                except Navigate as jump:
                    action, value = jump.action, jump.device
                    continue
            action, value = "home", None
