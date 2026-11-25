"""Public, actionable failure categories. Reports contain only fields we explicitly allow."""

import configparser
import platform
import re
import socket
import ssl
from datetime import datetime, timezone

from app_version import VERSION
from i18n import tr

ISSUES = {
    "pass": ("Working", "Both HTTPS exit checks passed."),
    "certificate": (
        "HTTPS certificate check failed",
        "Check the clock and trusted certificates on this device, then retry.",
    ),
    "entry": (
        "No VPN traffic observed at A",
        "Check the entry address, the current network and A's inbound firewall.",
    ),
    "relay": (
        "Forwarded traffic did not reach B",
        "Check the relay on A and the provider's IPv6 firewall on B.",
    ),
    "observer": (
        "Packet observation incomplete",
        "Check administrative SSH access to both servers, then retry.",
    ),
    "ssh_a": (
        "SSH sign-in to A failed",
        "Check A's login, SSH port, key or password and saved host fingerprint.",
    ),
    "ssh_b": (
        "SSH sign-in to B failed",
        "Check B's login, SSH port, key or password and saved host fingerprint.",
    ),
    "profile": (
        "Owner profile missing or invalid",
        "Select the owner profile folder for this server pair, or restore its backup.",
    ),
    "setup": (
        "No VPN found on this pair",
        "Choose Set up my VPN and confirm the entry and exit servers.",
    ),
    "targets": (
        "B could not prepare the internet checks",
        "Check DNS on B and its destination routing table, then retry.",
    ),
    "dns": (
        "Name lookup failed",
        "Check the DNS resolver and retry after the network is available.",
    ),
    "timeout": (
        "Connection timed out",
        "Retry on this network, then try the other protocol or another network.",
    ),
    "http": (
        "Test website returned an HTTP error",
        "Retry the website check before changing your VPN configuration.",
    ),
    "exit": (
        "Unexpected internet exit",
        "Look up the test destination in the website route screen and check B's routing rules.",
    ),
    "client": ("VPN client test failed", "Check the device credentials and try the other profile."),
    "ipv6_a": (
        "A needs its provider's IPv6 settings",
        "Request A's assigned public IPv6, prefix length and gateway.",
    ),
    "ipv6_b": (
        "B needs a public IPv6 address",
        "Ask B's provider to assign and enable a public IPv6 address.",
    ),
    "network": (
        "IPv6 route could not be confirmed",
        "Check the assigned address, gateway and IPv6 firewall in the hosting panel.",
    ),
    "services": (
        "VPN services need attention",
        "Check the displayed server or port problem, correct it and retry this step.",
    ),
    "unknown": (
        "The check could not finish",
        "Retry the check. Preview the support report if the problem persists.",
    ),
}


def issue_text(code):
    title, detail = ISSUES.get(code, ISSUES["unknown"])
    return tr(title), tr(detail)


class ProviderSettingsError(ValueError):
    def __init__(self, role, field, detail):
        self.role, self.field = role, field
        self.code = "ipv6_" + role.lower()
        super().__init__(detail)

    def message(self, host):
        need = {
            "address": tr("assigned public IPv6 address"),
            "prefix": tr("IPv6 prefix length"),
            "gateway": tr("IPv6 gateway"),
        }[self.field]
        return (
            tr("Hello, please help me configure IPv6 on my VPS (server {0}, {1}). I am missing its {2}. Please confirm the assigned public IPv6 address, prefix length and default gateway, and whether any setting needs enabling in your panel.").format(self.role, host, need)
        )


class CheckIssue(RuntimeError):
    def __init__(self, code):
        self.code = code if code in ISSUES else "unknown"
        super().__init__(" · ".join(issue_text(self.code)))


def cause(exc, default="unknown"):
    if isinstance(exc, (CheckIssue, ProviderSettingsError)):
        return exc.code
    if isinstance(exc, ssl.SSLCertVerificationError):
        return "certificate"
    if isinstance(exc, (socket.timeout, TimeoutError)):
        return "timeout"
    if isinstance(exc, socket.gaierror):
        return "dns"
    if isinstance(exc, (configparser.Error, KeyError)):
        return "profile"
    return default


def safe_versions(values):
    return {
        k: v
        for k, v in (values or {}).items()
        if k in ("Xray on B", "AmneziaWG on B")
        and isinstance(v, str)
        and re.fullmatch(r"v?[0-9]{1,9}(?:\.[0-9]{1,9}){1,3}", v)
    }


def support_text(rows, code=None, versions=None, checked=None):
    when = datetime.fromtimestamp(checked, timezone.utc) if checked else datetime.now(timezone.utc)
    os_name = platform.system()
    os_name = os_name if os_name in ("Darwin", "Windows", "Linux") else tr("Unknown OS")
    release = re.match(r"\d+(?:\.\d+){0,3}", platform.release())
    lines = [
        tr("VPN Access {0} · support report").format(VERSION),
        tr("Checked ") + when.strftime("%Y-%m-%d %H:%M UTC"),
        tr("Controller · ")
        + ("macOS (Darwin)" if os_name == "Darwin" else os_name)
        + (" " + release[0] if release else ""),
    ]
    for name, version in safe_versions(versions).items():
        lines.append(tr(name) + " · " + version)
    if code:
        lines.append(tr("Check · ") + issue_text(code)[0])
    for row in rows:
        if row.get("name") not in ("Xray", "AmneziaWG"):
            continue

        def status(value):
            return tr("observed" if value is True else "failed" if value is False else "untested")

        seen = row.get("seen", {})
        lines += [
            row["name"] + " · " + issue_text(row.get("code"))[0],
            tr("  Entry A · {0}  |  IPv6 at B · {1}").format(
                status(seen.get("A")), status(seen.get("B"))
            ),
            tr("  HTTPS and exits · ") + status(row.get("https")),
        ]
        if row.get("active") is True:
            lines.append(tr("  Used the active AmneziaVPN interface on macOS."))
    return "\n".join(lines)
