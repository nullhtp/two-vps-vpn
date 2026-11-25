"""Owner connection and guest-device actions in the TUI."""

import subprocess
from datetime import datetime

from controller import open_folder
from desktop import open_in_amnezia, reveal_file
from guest_node import label
from i18n import tr
from terminal_ui import ListCursor, PanelChoice


def connect_computer(screen, perform):
    screen.heading(tr("Connect this computer"), tr("This computer"))
    file = perform("this-computer")
    if not file:
        return
    try:
        handed_off = open_in_amnezia(file)
    except (OSError, subprocess.SubprocessError):
        handed_off = False
    message = (
        tr("The profile was sent to AmneziaVPN. Review the import and press Connect.")
        if handed_off
        else tr("In AmneziaVPN, choose + → Import from file, select ")
        + file.name
        + tr(", then press Connect.")
    )
    if not handed_off:
        try:
            reveal_file(file)
        except (OSError, subprocess.SubprocessError):
            pass
    while True:
        choice = screen.choose(
            tr("Connect this computer"),
            [tr("Show profile in folder"), tr("Back")],
            message + "\n" + str(file),
            section=tr("This computer"),
            initial=1,
        )
        if choice != 0:
            return
        reveal_file(file)


def device_info(row):
    stamp = row.get("seen")
    server = "A" if row.get("entry") else "B"
    if stamp:
        status = tr("Last confirmed by {0} · ").format(server) + datetime.fromtimestamp(
            stamp
        ).astimezone().strftime(tr("%d %b %Y, %H:%M %Z"))
    elif stamp == 0:
        status = tr("No handshake recorded by {0}").format(server)
    else:
        status = tr("Last connection unavailable")
    return status + (
        tr("\nProfile available on this computer")
        if row["local"]
        else tr("\nProfile belongs to another issuing computer")
    )


def actions(row):
    return (["Show QR", "Export file", "Check first connection"] if row["local"] else []) + [
        "Revoke access"
    ]


def device_action(screen, perform, row, action):
    name = row["name"]
    if action == "Revoke access":
        confirm = screen.choose(
            tr("Revoke access?"),
            [tr("Keep access"), tr("Revoke access")],
            tr("{0}\nAll copies of this profile will stop working.").format(name),
            section=tr("Devices"),
        )
        if confirm != 1:
            return False
        result = perform("revoke-device", device=row)
        screen.choose(
            tr("Access revoked") if result else tr("Access already revoked"),
            [tr("Back")],
            name,
            section=tr("Devices"),
        )
        return True
    if action == "Check first connection":
        screen.heading(tr("Waiting for this device"))
        screen.note(tr("Tap Connect in AmneziaVPN. Checking {0} for up to 90 seconds…").format(screen.device_server))
        stamp = perform("handshake", device=name)
        screen.choose(
            name,
            [tr("Back")],
            (
                tr("Confirmed by {0} · ").format(screen.device_server) + str(datetime.fromtimestamp(stamp).astimezone())
                if stamp
                else tr("No handshake observed yet. Check the imported profile and try again.")
            ),
        )
    elif action == "Show QR":
        profile = perform("existing-device", device=row)
        open_folder(perform("qr", device=profile))
    elif action == "Export file":
        file = perform("export-device", device=row)
        try:
            reveal_file(file)
        except (OSError, subprocess.SubprocessError):
            pass
        screen.choose(
            tr("File ready for sharing"),
            [tr("Back")],
            tr("{0}\nSend this file privately to the person using {1}.\n{2}").format(
                file.name, name, file
            ),
            section=tr("Devices"),
        )
    return False


def give_access(screen, perform):
    default = ""
    while True:
        entered = screen.ask(
            tr("Give someone access"),
            default=default,
            description=tr("Name one phone or computer, for example Anna-iPhone. An existing name reopens its profile."),
        )
        if not entered or not entered.strip():
            return
        try:
            name = label(entered)
            break
        except ValueError as exc:
            default = entered
            screen.choose(tr("Check the device name"), [tr("Edit name")], tr(str(exc)))
    screen.heading(tr("Preparing guest access"))
    profile = perform("share", device=name)
    row = dict(name=profile.name, public=profile.public, local=True, seen=None)
    choices = ["Export file", "Show QR", "Check first connection", "Back"]
    while True:
        index = screen.choose(
            tr("Guest access ready"),
            [tr(option) for option in choices],
            profile.name
            + (
                tr("\nExisting profile reopened.")
                if profile.reopened
                else tr("\nA separate device profile was created.")
            ),
            section=tr("Guest access"),
        )
        if index is None or choices[index] == "Back":
            return
        device_action(screen, perform, row, choices[index])


def devices(screen, perform, selected=None):
    screen.heading(tr("Devices"))
    screen.note(tr("Reading guest profiles and handshake times from {0}…").format(screen.device_server))
    rows = perform("devices")
    if selected and not any(row["name"] == selected for row in rows):
        screen.choose(tr("Device no longer active"), [tr("Back")], selected)
        return
    cursor = ListCursor(next((i for i, row in enumerate(rows) if row["name"] == selected), 0))
    while rows:
        names = [r["name"] for r in rows]
        result = screen.choose(
            tr("Devices"),
            names,
            tr("Select a device · Enter for actions"),
            searchable=True,
            cursor=cursor,
            panel=lambda i: (device_info(rows[i]), actions(rows[i])),
        )
        if result is None:
            return
        if isinstance(result, PanelChoice):
            index, action = result.item, result.action
            if device_action(screen, perform, rows[index], action):
                rows.pop(index)
                cursor.item = min(index, len(rows) - 1)
            continue
        index = result
        while True:
            row = rows[index]
            options = actions(row) + ["Back"]
            chosen = screen.choose(row["name"], [tr(option) for option in options], device_info(row), section=tr("Devices"))
            if chosen is None or options[chosen] == "Back":
                break
            if device_action(screen, perform, row, options[chosen]):
                rows.pop(index)
                cursor.item = min(index, len(rows) - 1)
                break
    if (
        screen.choose(
            tr("No guest devices yet"), [tr("Give someone access"), tr("Back")], section=tr("Devices"), initial=1
        )
        == 0
    ):
        give_access(screen, perform)
