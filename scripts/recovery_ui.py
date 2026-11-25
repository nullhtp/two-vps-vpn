"""Review the exact shareable text locally before using the system clipboard."""

import subprocess
from pathlib import Path

from controller import copy_text, open_folder
from diagnostics import report
from issues import ISSUES, cause, support_text
from terminal_ui import read_report


def preview_copy(screen, title, value):
    if read_report(screen, title, value, confirm="Copy this text"):
        if copy_text(value):
            screen.choose(
                "Copied to clipboard", ["Back"], "You can now paste the text where you need it."
            )
        else:
            screen.heading("Select and copy the text below")
            print(value, flush=True)
            input("  A system clipboard is unavailable. Press Enter when finished. ")


def diagnostic_flow(screen, perform):
    while True:
        screen.heading("Check my connection", "Connection")
        rows, code = [], None
        try:
            rows = perform("diagnose")
        except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
            code = cause(exc)
        detail = " · ".join(ISSUES[code]) if code else report(rows)
        report_text = support_text(
            rows,
            code,
            rows[0].get("versions") if rows else None,
            rows[0].get("checked") if rows else None,
        )
        working = [row for row in rows if row["ok"]]
        actions = ["Retry checks", "Copy support report", "View all check details"]
        actions.extend("Open " + row["name"] + " profile folder" for row in working)
        actions.append("Back")
        while True:
            choice = screen.choose(
                "Connection results",
                actions,
                detail,
                section="Connection",
                initial=len(actions) - 1 if len(working) == 2 else 0,
            )
            if choice is None or choice == len(actions) - 1:
                return
            if choice == 0:
                break
            if choice == 1:
                preview_copy(screen, "Preview support report", report_text)
            elif choice == 2:
                read_report(screen, "Connection details", detail)
            else:
                open_folder(Path(working[choice - 3]["file"]).parent)
