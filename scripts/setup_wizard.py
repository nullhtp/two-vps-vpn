"""Plain-language first-time setup, shared with the existing installer."""

import json
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

from controller import open_folder
from i18n import tr
from issues import ProviderSettingsError, cause, issue_text, support_text
from recovery_ui import preview_copy
from server_form import edit_servers

STEPS = ("Server sign-in", "IPv6 link", "VPN services", "Internet access")


class StepStopped(Exception):
    def __init__(self, number):
        self.number = number


class SetupSteps:
    def __init__(self, screen, connection):
        self.screen, self.connection = screen, connection
        self.edit = False
        self.resuming = False
        self.checkpoint = lambda number: None

    def __call__(self, plan, state):
        choice = review_servers(self.screen, plan, state)
        self.edit = choice == 1
        return choice == 0

    def run(self, number, job, default, detail=""):
        self.checkpoint(number)
        while True:
            self.screen.heading(tr(STEPS[number - 1]), tr("Server setup"), tr("{0} of 4").format(number))
            if detail:
                self.screen.note(detail)
            try:
                return job()
            except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
                code = cause(exc, default)
                reason, action = issue_text(code)
                failure = str(exc)
                provider = isinstance(exc, ProviderSettingsError)
                message = (
                    exc.message(self.connection[exc.role.lower()].rsplit("@", 1)[-1])
                    if provider
                    else ""
                )
                actions = [tr("Retry this step")]
                if provider:
                    actions.append(tr("Copy message for my provider"))
                actions += [tr("Copy support report"), tr("View step details"), tr("Back")]
                description = (failure if provider else reason) + "\n" + action
                while True:
                    choice = self.screen.choose(
                        tr(STEPS[number - 1]) + tr(" needs attention"),
                        actions,
                        description,
                        section=tr("Server setup"),
                        step=tr("{0} of 4").format(number),
                    )
                    if choice is None or actions[choice] == tr("Back"):
                        raise StepStopped(number) from None
                    if choice == 0:
                        break
                    if actions[choice] == tr("Copy message for my provider"):
                        preview_copy(self.screen, tr("Message for hosting support"), message)
                    elif actions[choice] == tr("View step details"):
                        from terminal_ui import read_report

                        read_report(self.screen, tr("Step details"), failure + "\n" + action)
                    else:
                        preview_copy(
                            self.screen,
                            tr("Preview support report"),
                            support_text([], code)
                            + tr("\nSetup step {0}/4 · ").format(number)
                            + tr(STEPS[number - 1]),
                        )


def read_draft(root):
    try:
        draft = json.loads((root / "setup-draft.json").read_text(encoding="utf-8"))
        endpoints = draft["endpoints"]
        if (
            type(draft["step"]) is int
            and 1 <= draft["step"] <= 4
            and all(isinstance(endpoints.get(k), str) for k in ("a", "b"))
            and all(
                type(endpoints.get(k)) is int and 0 < endpoints[k] <= 65535
                for k in ("a_port", "b_port")
            )
        ):
            return draft
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        pass
    return {}


@dataclass
class SetupResult:
    profiles: Optional[Path] = None


def firewall_help(p):
    print(
        tr("If your provider has a firewall, ask support to allow these connections:\n  Entry server A ({0}): incoming IPv4 TCP {1} and UDP {2}.\n  Exit server B ({3}): incoming IPv6 TCP {4} and UDP {5} from {6}.").format(p['a4'], p['atcp'], p['audp'], p['b6'], p['btcp'], p['budp'], p['a6'])
    )
    if p.get("site"):
        print(tr("  Both servers: IPv6 UDP {0} between {1} and {2}.").format(p['site'], p['a6'], p['b6']))
    print(
        tr("  For direct backup access: incoming IPv4 TCP {0} and UDP {1} on {2}.").format(p['btcp'], p['budp'], p['b4'])
    )


def review_servers(screen, p, state):
    action, summary = {
        "new": (tr("Install my VPN"), tr("Both servers are ready for setup.")),
        "resume": (tr("Continue setup"), tr("A previous setup can be continued.")),
        "ready": (tr("Check my VPN and open profiles"), tr("Your VPN is already installed.")),
        "existing": (tr("Check existing VPN"), tr("A VPN is already installed on this pair.")),
    }[state]
    description = (
        tr("{0}\nA · Device entry and Russian sites → {1}\nB · Other sites → {2}").format(summary, p['a4'], p['b4'])
    )
    if state in ("new", "resume"):
        description += tr("\nSetup will install the VPN on both servers and test both connections.")
    elif state == "ready":
        description += tr("\nDisconnect any other device using this owner profile before testing.")
    while True:
        selection = screen.choose(
            tr("Review your servers"),
            [action, tr("Edit server details"), tr("Show ports for my provider")],
            description,
            section=tr("Server setup"),
            step=tr("2 of 4"),
        )
        if selection != 2:
            return selection
        from contextlib import redirect_stdout
        from io import StringIO

        from terminal_ui import read_report

        with redirect_stdout(StringIO()) as out:
            firewall_help(p)
        read_report(screen, tr("Provider firewall settings"), out.getvalue())


def setup(screen, perform, saved, draft=None):
    reuse = False
    if draft:
        saved.update(draft["endpoints"])
        choice = screen.choose(
            tr("Continue setup"),
            [tr("Continue with these servers"), tr("Edit server details"), tr("Back")],
            tr("A · {0}\nB · {1}\nLast step · {2}.").format(
                saved["a"], saved["b"], tr(STEPS[draft["step"] - 1])
            )
            + tr(" The app checks the saved servers before continuing."),
            section=tr("Server setup"),
        )
        if choice not in (0, 1):
            return False
        reuse = choice == 0
    while True:
        resuming = reuse
        if reuse:
            connection = {k: saved[k] for k in ("a", "a_port", "b", "b_port")}
            connection["a_v4"] = saved["a"].rsplit("@", 1)[-1]
            reuse = False
        else:
            connection = edit_servers(screen, saved)
            if connection is None:
                return False
        screen.heading(tr("Sign in to your servers"), tr("Server setup"), tr("1 of 4"))
        screen.note(tr("The terminal asks for each password when needed. Typing stays hidden."))
        screen.note(
            tr("On a first login, compare the SSH fingerprint with your provider's panel before typing yes.")
        )
        screen.note(
            tr("If your login needs administrator rights, enter its password again when prompted.")
        )
        steps = SetupSteps(screen, connection)
        steps.resuming = resuming
        try:
            result = perform("setup", connection=connection, review=steps)
        except StepStopped:
            return False
        if steps.edit:
            continue
        if result is None:
            return False
        break
    if result.profiles:
        description = (
            tr("Both VPN connections passed the internet test.\nAmneziaVPN · Import A-AmneziaVPN.conf with + → Import from file.\nXray · Import the link in A-Xray.txt if your network blocks UDP.\n")
            + str(result.profiles)
        )
        while (
            screen.choose(
                tr("Your VPN is ready"),
                [tr("Open profiles folder [O]"), tr("Back")],
                description,
                section=tr("Server setup"),
                initial=1,
                shortcuts={"o": 0},
            )
            == 0
        ):
            open_folder(result.profiles)
    else:
        screen.choose(
            tr("VPN checked"),
            [tr("Back")],
            tr(
                "Both servers passed their health checks. Internet access was not tested on this computer.\nChoose Fix connection with your owner profiles to test internet access."
            ),
            section=tr("Server setup"),
        )
    return True
