"""Owner connection and guest-device actions in the English TUI."""

import subprocess
from datetime import datetime

from controller import open_folder
from desktop import open_in_amnezia, reveal_file
from guest_node import label
from terminal_ui import ListCursor, PanelChoice


def connect_computer(screen, perform):
    screen.heading("Connect this computer", "This computer")
    file = perform("this-computer")
    if not file:
        return
    try:
        handed_off = open_in_amnezia(file)
    except (OSError, subprocess.SubprocessError):
        handed_off = False
    message = (
        "The profile was sent to AmneziaVPN. Review the import and press Connect."
        if handed_off
        else "In AmneziaVPN, choose + → Import from file, select "
        + file.name
        + ", then press Connect."
    )
    if not handed_off:
        try:
            reveal_file(file)
        except (OSError, subprocess.SubprocessError):
            pass
    while True:
        choice = screen.choose(
            "Connect this computer",
            ["Show profile in folder", "Back"],
            message + "\n" + str(file),
            section="This computer",
            initial=1,
        )
        if choice != 0:
            return
        reveal_file(file)


def device_info(row):
    stamp = row.get("seen")
    server = "A" if row.get("entry") else "B"
    if stamp:
        status = f"Last confirmed by {server} · " + datetime.fromtimestamp(stamp).astimezone().strftime(
            "%d %b %Y, %H:%M %Z"
        )
    elif stamp == 0:
        status = f"No handshake recorded by {server}"
    else:
        status = "Last connection unavailable"
    return status + (
        "\nProfile available on this computer"
        if row["local"]
        else "\nProfile belongs to another issuing computer"
    )


def actions(row):
    return (["Show QR", "Export file", "Check first connection"] if row["local"] else []) + [
        "Revoke access"
    ]


def device_action(screen, perform, row, action):
    name = row["name"]
    if action == "Revoke access":
        confirm = screen.choose(
            "Revoke access?",
            ["Keep access", "Revoke access"],
            f"{name}\nAll copies of this profile will stop working.",
            section="Devices",
        )
        if confirm != 1:
            return False
        result = perform("revoke-device", device=row)
        screen.choose(
            "Access revoked" if result else "Access already revoked",
            ["Back"],
            name,
            section="Devices",
        )
        return True
    if action == "Check first connection":
        screen.heading("Waiting for this device")
        screen.note(f"Tap Connect in AmneziaVPN. Checking {screen.device_server} for up to 90 seconds…")
        stamp = perform("handshake", device=name)
        screen.choose(
            name,
            ["Back"],
            (
                f"Confirmed by {screen.device_server} · " + str(datetime.fromtimestamp(stamp).astimezone())
                if stamp
                else "No handshake observed yet. Check the imported profile and try again."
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
            "File ready for sharing",
            ["Back"],
            f"{file.name}\nSend this file privately to the person using {name}.\n{file}",
            section="Devices",
        )
    return False


def give_access(screen, perform):
    default = ""
    while True:
        entered = screen.ask(
            "Give someone access",
            default=default,
            description="Name one phone or computer, for example Anna-iPhone. An existing name reopens its profile.",
        )
        if not entered or not entered.strip():
            return
        try:
            name = label(entered)
            break
        except ValueError as exc:
            default = entered
            screen.choose("Check the device name", ["Edit name"], str(exc))
    screen.heading("Preparing guest access")
    profile = perform("share", device=name)
    row = dict(name=profile.name, public=profile.public, local=True, seen=None)
    choices = ["Export file", "Show QR", "Check first connection", "Back"]
    while True:
        index = screen.choose(
            "Guest access ready",
            choices,
            profile.name
            + (
                "\nExisting profile reopened."
                if profile.reopened
                else "\nA separate device profile was created."
            ),
            section="Guest access",
        )
        if index is None or choices[index] == "Back":
            return
        device_action(screen, perform, row, choices[index])


def devices(screen, perform, selected=None):
    screen.heading("Devices")
    screen.note(f"Reading guest profiles and handshake times from {screen.device_server}…")
    rows = perform("devices")
    if selected and not any(row["name"] == selected for row in rows):
        screen.choose("Device no longer active", ["Back"], selected)
        return
    cursor = ListCursor(next((i for i, row in enumerate(rows) if row["name"] == selected), 0))
    while rows:
        names = [r["name"] for r in rows]
        result = screen.choose(
            "Devices",
            names,
            "Select a device · Enter for actions",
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
            chosen = screen.choose(row["name"], options, device_info(row), section="Devices")
            if chosen is None or options[chosen] == "Back":
                break
            if device_action(screen, perform, row, options[chosen]):
                rows.pop(index)
                cursor.item = min(index, len(rows) - 1)
                break
    if (
        screen.choose(
            "No guest devices yet", ["Give someone access", "Back"], section="Devices", initial=1
        )
        == 0
    ):
        give_access(screen, perform)
