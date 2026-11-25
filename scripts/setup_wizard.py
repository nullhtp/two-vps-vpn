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
    title = "1 of 2  •  Server in Russia" if role == "a" else "2 of 2  •  Server outside Russia"
    screen.heading(title)
    print(
        "This is where your phone or computer connects."
        if role == "a"
        else "This is where the VPN runs. International sites see this server."
    )
    print("Copy the IP and login from the server details in your provider's panel.")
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
        entered = input(f"Server IP{hint} (Q to go back) > ").strip()
        if entered.lower() == "q":
            return None
        try:
            ip, port = endpoint(entered or default)
            if ip == other:
                raise ValueError(
                    "Enter the other server's IP. The two servers need different addresses."
                )
            break
        except ValueError as exc:
            print(exc)
    while True:
        account = input(f"Login [{user or 'root'}] > ").strip() or user or "root"
        if re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}", account):
            fields = {role: f"{account}@{ip}", role + "_port": port}
            if role == "a":
                fields["a_v4"] = ip
            return fields
        print("Enter the login name from the provider, for example root or ubuntu.")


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


def setup(screen, perform, saved):
    entry = server_fields(screen, "a", saved)
    if not entry:
        return False
    exit_server = server_fields(screen, "b", saved, entry["a_v4"])
    if not exit_server:
        return False
    saved.update({**entry, **exit_server})
    print("\nThe terminal will ask for each server's password when needed. Typing stays hidden.")
    print(
        "On a first login, compare the SSH fingerprint with your provider's panel before typing yes."
    )
    print("If your login needs administrator rights, enter its password again when prompted.")

    def review(p, state):
        action = {
            "new": "Install my VPN",
            "resume": "Continue setup",
            "ready": "Check my VPN and open profiles",
            "existing": "Check existing VPN",
        }[state]
        summary = {
            "new": "Both servers are ready for setup.",
            "resume": "A previous setup can be continued.",
            "ready": "Your VPN is already installed.",
            "existing": "A VPN is already installed on this pair.",
        }[state]
        description = (
            f"{summary}\nDevices connect to {p['a4']}. Russian destinations use {p['a4']}.\n"
            f"Other destinations use {p['b4']}."
        )
        if state in ("new", "resume"):
            description += (
                "\nSetup installs and starts the VPN on both servers, then tests your connection."
            )
        if state == "ready":
            description += (
                "\nFor the check, disconnect any other device using this same owner profile."
            )
        while True:
            selection = screen.choose(
                "Review your servers",
                [action, "Go back", "Show ports for my provider"],
                description,
            )
            if selection != 2:
                return selection == 0
            screen.heading("Provider firewall settings")
            firewall_help(p)
            input("Press Enter to return to the review. ")

    result = perform("setup", connection={**entry, **exit_server}, review=review)
    if result is None:
        return False
    screen.heading("Your VPN")
    if result.profiles:
        print("Both VPN connections passed the internet test.")
        print("For AmneziaVPN, import this file using + > Import from file:")
        print(result.profiles / "A-AmneziaVPN.conf")
        print(
            "For a network that blocks UDP, import the link from A-Xray.txt into an Xray-compatible app."
        )
        if input("O Open profiles folder   Enter Back > ").strip().lower() == "o":
            open_folder(result.profiles)
    else:
        print(
            "Both servers passed their health checks. Your existing device profiles are still in use."
        )
        print("For a new phone or computer, choose Create or reopen a profile in the main menu.")
        input("Press Enter to return. ")
    return True
