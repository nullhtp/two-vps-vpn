"""Plain-language first-time setup, shared with the existing installer."""

from dataclasses import dataclass
import ipaddress
from pathlib import Path
import re
from typing import Optional

from controller import open_folder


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
        "1 of 3" if entry else "2 of 3",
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
            step="3 of 3",
        )
        if selection != 2:
            return selection
        screen.heading("Provider firewall settings", "Server setup")
        firewall_help(p)
        input("  Press Enter to return to the review. ")


def setup(screen, perform, saved):
    while True:
        entry = server_fields(screen, "a", saved)
        if not entry:
            return False
        saved.update(entry)
        exit_server = server_fields(screen, "b", saved, entry["a_v4"])
        if not exit_server:
            continue
        saved.update(exit_server)
        screen.heading("Sign in to your servers", "Server setup", "2 of 3")
        screen.note("The terminal asks for each password when needed. Typing stays hidden.")
        screen.note(
            "On a first login, compare the SSH fingerprint with your provider's panel before typing yes."
        )
        screen.note(
            "If your login needs administrator rights, enter its password again when prompted."
        )
        edit = False

        def review(p, state):
            nonlocal edit
            selection = review_servers(screen, p, state)
            edit = selection == 1
            if selection == 0:
                title = "Setting up your VPN" if state in ("new", "resume") else "Checking your VPN"
                screen.heading(title, "Server setup", "3 of 3")
                return True
            return False

        result = perform("setup", connection={**entry, **exit_server}, review=review)
        if edit:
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
            "Both servers passed their health checks. Your existing device profiles are still in use.\n"
            "To add a phone or computer, choose Create or reopen a profile in the main menu.",
            section="Server setup",
        )
    return True
