"""Review the exact shareable text locally before using the system clipboard."""

import subprocess
from pathlib import Path

from controller import copy_text, open_folder
from diagnostics import report
from i18n import tr
from issues import cause, issue_text, support_text
from terminal_ui import read_report


def preview_copy(screen, title, value):
    if read_report(screen, title, value, confirm=tr("Copy this text")):
        if copy_text(value):
            screen.choose(
                tr("Copied to clipboard"), [tr("Back")], tr("You can now paste the text where you need it.")
            )
        else:
            screen.heading(tr("Select and copy the text below"))
            print(value, flush=True)
            read_report(screen, tr("Select and copy the report"), value)


def diagnostic_flow(screen, perform):
    while True:
        screen.heading(tr("Check my connection"), tr("Connection"))
        rows, code = [], None
        try:
            rows = perform("diagnose")
        except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
            code = cause(exc)
        detail = " · ".join(issue_text(code)) if code else report(rows)
        report_text = support_text(
            rows,
            code,
            rows[0].get("versions") if rows else None,
            rows[0].get("checked") if rows else None,
        )
        working = [row for row in rows if row["ok"]]
        actions = [tr("Retry checks"), tr("Copy support report"), tr("View all check details")]
        actions.extend(tr("Open ") + row["name"] + tr(" profile folder") for row in working)
        actions.append(tr("Back"))
        while True:
            choice = screen.choose(
                tr("Connection results"),
                actions,
                detail,
                section=tr("Connection"),
                initial=len(actions) - 1 if len(working) == 2 else 0,
            )
            if choice is None or choice == len(actions) - 1:
                return
            if choice == 0:
                break
            if choice == 1:
                preview_copy(screen, tr("Preview support report"), report_text)
            elif choice == 2:
                read_report(screen, tr("Connection details"), detail)
            else:
                open_folder(Path(working[choice - 3]["file"]).parent)
