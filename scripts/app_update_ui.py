"""Review and update the local application, without contacting either VPN server."""

import shutil
import subprocess

from app_release import REPO, AccessRequired, GitHub, credential, version_number
from app_update import AppUpdates, base_version
from app_version import VERSION
from controller import prepare_state
from terminal_ui import read_report


def authentication(screen):
    actions = ["Use a read-only token"]
    if shutil.which("gh"):
        actions.insert(0, "Sign in with GitHub in my browser")
    choice = screen.choose(
        "Sign in to the private release",
        actions + ["Back"],
        "Use an account with access to "
        + REPO
        + ". For a fine-grained token, select this repository and Contents: read.",
    )
    if choice is None or choice >= len(actions):
        return None
    if actions[choice].startswith("Use"):
        return (
            screen.ask(
                "GitHub token", secret=True, description="Use a read-only token for this session."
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
        detail = f"Running · {VERSION}   Computer · {manager.label}"
        if selected != VERSION:
            detail += f"\nReady for next launch · {selected}"
        actions = ["Check for updates"]
        if "previous" in state:
            previous = state["previous"]
            previous = previous["version"] if previous else manager.base
            actions.append("Restore " + previous)
        actions.append("Back")
        choice = screen.choose("Update VPN Access", actions, detail, section="This computer")
        if choice is None or choice == len(actions) - 1:
            return
        if choice == 1:
            if (
                screen.choose(
                    "Restore previous VPN Access?",
                    ["Keep current version", actions[choice]],
                    "The previous version will open the next time you start your usual launcher.",
                )
                == 1
            ):
                prepare_state(root)
                restored = manager.rollback(state)
                screen.choose(
                    "Previous version selected",
                    ["Back"],
                    f"Close VPN Access and reopen it to run {restored}.",
                )
            continue
        if selected != VERSION:
            screen.choose(
                "An update is ready",
                ["Back"],
                "Close VPN Access and reopen your usual launcher to run " + selected + ".",
            )
            continue
        screen.heading("Checking for a stable release", "This computer")
        screen.note("Checking GitHub for " + manager.label + "…")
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
                    "You are up to date",
                    ["Back"],
                    f"Running · {VERSION}\nLatest stable release · {release.version}",
                )
                continue
            review = (
                f"Installed · {VERSION}   Available · {release.version}\n{release.filename}\n\n"
                + release.notes
            )
            if read_report(
                screen, "Review app update", review, confirm="Install " + release.version
            ):
                prepare_state(root)
                screen.heading("Downloading and checking the update", "This computer")
                manager.apply(github, release)
                screen.choose(
                    "Update ready",
                    ["Back"],
                    f"Close VPN Access and reopen your usual launcher to run {release.version}. You can restore {VERSION} from this screen.",
                )
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
            screen.choose(
                "App update could not finish", ["Back"], str(exc), section="This computer"
            )
