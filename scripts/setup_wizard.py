"""Plain-language first-time setup, shared with the existing installer."""

import ipaddress
import json
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

from controller import open_folder
from issues import ISSUES, ProviderSettingsError, cause, support_text
from recovery_ui import preview_copy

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
            self.screen.heading(STEPS[number - 1], "Server setup", f"{number} of 4")
            if detail:
                self.screen.note(detail)
            try:
                return job()
            except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
                code = cause(exc, default)
                reason, action = ISSUES[code]
                failure = str(exc)
                provider = isinstance(exc, ProviderSettingsError)
                message = (
                    exc.message(self.connection[exc.role.lower()].rsplit("@", 1)[-1])
                    if provider
                    else ""
                )
                actions = ["Retry this step"]
                if provider:
                    actions.append("Copy message for my provider")
                actions += ["Copy support report", "View step details", "Back"]
                description = (failure if provider else reason) + "\n" + action
                while True:
                    choice = self.screen.choose(
                        STEPS[number - 1] + " needs attention",
                        actions,
                        description,
                        section="Server setup",
                        step=f"{number} of 4",
                    )
                    if choice is None or actions[choice] == "Back":
                        raise StepStopped(number) from None
                    if choice == 0:
                        break
                    if actions[choice] == "Copy message for my provider":
                        preview_copy(self.screen, "Message for hosting support", message)
                    elif actions[choice] == "View step details":
                        from terminal_ui import read_report

                        read_report(self.screen, "Step details", failure + "\n" + action)
                    else:
                        preview_copy(
                            self.screen,
                            "Preview support report",
                            support_text([], code)
                            + f"\nSetup step {number}/4 · "
                            + STEPS[number - 1],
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


def endpoint(text):
    address, colon, port = text.strip().partition(":")
    try:
        ip = str(ipaddress.IPv4Address(address))
    except ValueError:
        raise ValueError(
            "Copy the four-part IP address from your server order, for example 203.0.113.10."
        ) from None
    if colon and (
        not port.isascii() or not port.isdecimal() or len(port) > 5 or not 1 <= int(port) <= 65535
    ):
        raise ValueError(
            "Use an IP address, or IP:port if your provider gave you a special login port."
        )
    return ip, int(port) if colon else 22


def server_fields(screen, role, saved, other=None):
    entry = role == "a"
    screen.heading(
        "Server in Russia" if entry else "Server outside Russia",
        "Server setup",
        "1 of 4",
    )
    screen.note(
        "Your phone or computer connects here. Russian sites see this server."
        if entry
        else "Your VPN runs here. Other sites see this server."
    )
    screen.note("Copy the IP and login from your provider's panel.")
    user, _, address = (saved.get(role) or "").rpartition("@")
    try:
        default, _ = endpoint(address)
    except ValueError:
        default, user = "", ""
    port = saved.get(role + "_port") or 22
    if default and port != 22:
        default += f":{port}"
    while True:
        hint = f" [{default}]" if default else ""
        entered = input(f"\n  Server IP{hint} (Q to go back) > ").strip()
        if entered.lower() == "q":
            return None
        try:
            ip, port = endpoint(entered or default)
            if ip == other:
                raise ValueError(
                    "Enter the other server's IP. The two servers need different addresses."
                )
        except ValueError as exc:
            screen.note(str(exc), "33")
            continue
        default = ip if port == 22 else f"{ip}:{port}"
        while True:
            account = (
                input(f"  Login [{user or 'root'}] (/back to edit IP) > ").strip() or user or "root"
            )
            if account == "/back":
                break
            if re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}", account):
                fields = {role: f"{account}@{ip}", role + "_port": port}
                if entry:
                    fields["a_v4"] = ip
                return fields
            screen.note("Enter the login name from the provider, for example root or ubuntu.", "33")


def firewall_help(p):
    print(
        f"If your provider has a firewall, ask support to allow these connections:\n"
        f"  Entry server A ({p['a4']}): incoming IPv4 TCP {p['atcp']} and UDP {p['audp']}.\n"
        f"  Exit server B ({p['b6']}): incoming IPv6 TCP {p['btcp']} and UDP {p['budp']} from {p['a6']}."
    )
    if p.get("site"):
        print(f"  Both servers: IPv6 UDP {p['site']} between {p['a6']} and {p['b6']}.")
    print(
        f"  For direct backup access: incoming IPv4 TCP {p['btcp']} and UDP {p['budp']} on {p['b4']}."
    )


def review_servers(screen, p, state):
    action, summary = {
        "new": ("Install my VPN", "Both servers are ready for setup."),
        "resume": ("Continue setup", "A previous setup can be continued."),
        "ready": ("Check my VPN and open profiles", "Your VPN is already installed."),
        "existing": ("Check existing VPN", "A VPN is already installed on this pair."),
    }[state]
    description = (
        f"{summary}\nA · Device entry and Russian sites → {p['a4']}\nB · Other sites → {p['b4']}"
    )
    if state in ("new", "resume"):
        description += "\nSetup will install the VPN on both servers and test both connections."
    elif state == "ready":
        description += "\nDisconnect any other device using this owner profile before testing."
    while True:
        selection = screen.choose(
            "Review your servers",
            [action, "Edit server details", "Show ports for my provider"],
            description,
            section="Server setup",
            step="2 of 4",
        )
        if selection != 2:
            return selection
        screen.heading("Provider firewall settings", "Server setup")
        firewall_help(p)
        input("  Press Enter to return to the review. ")


def setup(screen, perform, saved, draft=None):
    reuse = False
    if draft:
        saved.update(draft["endpoints"])
        choice = screen.choose(
            "Continue setup",
            ["Continue with these servers", "Edit server details", "Back"],
            f"A · {saved['a']}\nB · {saved['b']}\nLast step · {STEPS[draft['step'] - 1]}."
            + " The app checks the saved servers before continuing.",
            section="Server setup",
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
            entry = server_fields(screen, "a", saved)
            if not entry:
                return False
            saved.update(entry)
            exit_server = server_fields(screen, "b", saved, entry["a_v4"])
            if not exit_server:
                continue
            saved.update(exit_server)
            connection = {**entry, **exit_server}
        screen.heading("Sign in to your servers", "Server setup", "1 of 4")
        screen.note("The terminal asks for each password when needed. Typing stays hidden.")
        screen.note(
            "On a first login, compare the SSH fingerprint with your provider's panel before typing yes."
        )
        screen.note(
            "If your login needs administrator rights, enter its password again when prompted."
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
            "Both VPN connections passed the internet test.\n"
            "AmneziaVPN · Import A-AmneziaVPN.conf with + → Import from file.\n"
            "Xray · Import the link in A-Xray.txt if your network blocks UDP.\n"
            + str(result.profiles)
        )
        while (
            screen.choose(
                "Your VPN is ready",
                ["Open profiles folder [O]", "Back"],
                description,
                section="Server setup",
                initial=1,
                shortcuts={"o": 0},
            )
            == 0
        ):
            open_folder(result.profiles)
    else:
        screen.choose(
            "VPN checked",
            ["Back"],
            "Both servers passed their health checks. Internet access was not tested on this computer.\n"
            "Choose Fix connection with your owner profiles to test internet access.",
            section="Server setup",
        )
    return True
