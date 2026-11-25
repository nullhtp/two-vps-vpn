"""Review and update the local application, without contacting either VPN server."""

import shutil
import subprocess

from app_release import REPO, AccessRequired, GitHub, credential, version_number
from app_update import AppUpdates, base_version
from app_version import VERSION
from controller import prepare_state
from i18n import tr
from terminal_ui import read_report


def authentication(screen):
    actions = [tr("Use a read-only token")]
    if shutil.which("gh"):
        actions.insert(0, tr("Sign in with GitHub in my browser"))
    choice = screen.choose(
        tr("Sign in to the private release"),
        actions + [tr("Back")],
        tr("Use an account with access to ")
        + REPO
        + tr(". For a fine-grained token, select this repository and Contents: read."),
    )
    if choice is None or choice >= len(actions):
        return None
    if actions[choice] == tr("Use a read-only token"):
        return (
            screen.ask(
                tr("GitHub token"), secret=True, description=tr("Use a read-only token for this session.")
            )
            or ""
        ).strip()
    result = subprocess.run(
        ["gh", "auth", "login", "--hostname", "github.com", "--web"], check=False
    )
    return credential() if result.returncode == 0 else None


def app_updates(screen, root):
    manager = AppUpdates(root, base_version())
    token = None
    while True:
        state = manager.state()
        selected = state["active"]["version"] if state["active"] else manager.base
        detail = tr("Running · {0}   Computer · {1}").format(VERSION, manager.label)
        if selected != VERSION:
            detail += tr("\nReady for next launch · {0}").format(selected)
        actions = [tr("Check for updates")]
        if "previous" in state:
            previous = state["previous"]
            previous = previous["version"] if previous else manager.base
            actions.append(tr("Restore ") + previous)
        actions.append(tr("Back"))
        choice = screen.choose(tr("Update VPN Access"), actions, detail, section=tr("This computer"))
        if choice is None or choice == len(actions) - 1:
            return
        if choice == 1:
            if (
                screen.choose(
                    tr("Restore previous VPN Access?"),
                    [tr("Keep current version"), actions[choice]],
                    tr(
                        "The previous version will open the next time you start your usual launcher."
                    ),
                )
                == 1
            ):
                prepare_state(root)
                restored = manager.rollback(state)
                screen.choose(
                    tr("Previous version selected"),
                    [tr("Back")],
                    tr("Close VPN Access and reopen it to run {0}.").format(restored),
                )
            continue
        if selected != VERSION:
            screen.choose(
                tr("An update is ready"),
                [tr("Back")],
                tr("Close VPN Access and reopen your usual launcher to run ") + selected + ".",
            )
            continue
        screen.heading(tr("Checking for a stable release"), tr("This computer"))
        screen.note(tr("Checking GitHub for ") + manager.label + "…")
        try:
            token = token or credential()
            while True:
                try:
                    github = GitHub(token)
                    release = github.latest(manager.label)
                    break
                except AccessRequired:
                    token = authentication(screen)
                    if not token:
                        break
            if not token:
                continue
            if version_number(release.version) <= version_number(VERSION):
                screen.choose(
                    tr("You are up to date"),
                    [tr("Back")],
                    tr("Running · {0}\nLatest stable release · {1}").format(
                        VERSION, release.version
                    ),
                )
                continue
            review = (
                tr("Installed · {0}   Available · {1}\n{2}\n\n").format(VERSION, release.version, release.filename)
                + release.notes
            )
            if read_report(
                screen, tr("Review app update"), review, confirm=tr("Install ") + release.version
            ):
                prepare_state(root)
                screen.heading(tr("Downloading and checking the update"), tr("This computer"))
                manager.apply(github, release)
                screen.choose(
                    tr("Update ready"),
                    [tr("Back")],
                    tr(
                        "Close VPN Access and reopen your usual launcher to run {0}. You can restore {1} from this screen."
                    ).format(release.version, VERSION),
                )
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
            screen.choose(
                tr("App update could not finish"), [tr("Back")], str(exc), section=tr("This computer")
            )
