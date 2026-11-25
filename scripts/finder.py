"""Searchable actions and guest devices for the active server pair."""

from device_ui import actions
from i18n import search_terms, tr
from terminal_ui import ListCursor, Navigate

HOME = [
    ("local", "Connect this computer", "open my vpn import laptop mac"),
    ("give", "Give someone access", "share invite guest phone create"),
    ("devices", "Devices", "browse active users guests handshakes revoke"),
    ("bulk", "Create profiles in bulk", "batch team list guests"),
    ("setup", "Set up my VPN on two servers", "install ssh ip login"),
    ("check", "Fix connection", "diagnose test connection https"),
    ("route", "Which exit does a website use?", "lookup route domain myip"),
    ("maintenance", "Backup and maintenance", "alerts server updates"),
    ("update-app", "Update VPN Access", "upgrade program restore app"),
    ("language", "Language / Язык", "language settings язык языки настройки русский english"),
]
EXTRA = [
    ("backup-create", "Create encrypted backup", "save backup export"),
    ("backup-restore", "Restore encrypted backup", "import backup move"),
    ("alerts", "Server alerts", "notification link"),
    ("update-servers", "Review server software updates", "upgrade xray amnezia"),
]


def find(screen, perform, query="", rows=None, configured=True):
    if screen.finding:
        return
    screen.finding = True
    try:
        known = rows if rows is not None else perform("cached-devices") if configured else []
        entries = [(tr(title), search_terms(title, alias), code, None) for code, title, alias in HOME + EXTRA]
        for row in known or []:
            name = row["name"]
            entries.append((tr("Open ") + name, search_terms("open device ") + " " + name, "open-device", row))
            for action in actions(row):
                title = tr(action) + tr(" for ") + name
                entries.append((title, search_terms(action) + " " + name, "device-action", (row, action)))
        if rows is None and configured:
            entries.append(
                (
                    tr("Search devices on server ") + screen.device_server,
                    search_terms("refresh search devices on ") + screen.device_server,
                    "lookup-devices",
                    None,
                )
            )
            lookup = len(entries) - 1
        else:
            lookup = None
        cursor = ListCursor(query=query)
        idx = screen.choose(
            tr("Find an action or device"),
            [r[0] for r in entries],
            tr("Type words in any order, such as anna qr or backup. Enter opens a result."),
            section=tr("Find"),
            searchable=True,
            start_search=True,
            cursor=cursor,
            keywords=[r[1] for r in entries],
            always=lookup,
        )
        if idx is not None:
            _, _, action, value = entries[idx]
            raise Navigate(action, cursor.query if action == "lookup-devices" else value)
    finally:
        screen.finding = False
