"""Look up destinations without sending their IPs or names to a geolocation API."""

import csv
import gzip
import ipaddress
import os
import re
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlsplit

from controller import make_private_subdir
from i18n import tr


def hostname(value):
    value = value.strip()
    if any(ord(c) < 32 or ord(c) == 127 for c in value):
        raise ValueError(tr("Invalid character in website address."))
    try:
        return str(ipaddress.ip_address(value.strip("[]")))
    except ValueError:
        pass
    parsed = urlsplit(value if "://" in value else "//" + value)
    if (
        parsed.scheme not in ("", "https", "http")
        or parsed.username is not None
        or not parsed.hostname
    ):
        raise ValueError(tr("Enter an IP address, website name or HTTP(S) URL."))
    host = parsed.hostname.rstrip(".").encode("idna").decode("ascii")
    try:
        return str(ipaddress.ip_address(host))
    except ValueError:
        if len(host) > 253 or not all(
            re.fullmatch(r"[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?", x)
            for x in host.split(".")
        ):
            raise ValueError(tr("Invalid website name."))
    return host


def countries(archive, addresses):
    missing = {ipaddress.ip_address(x) for x in addresses}
    result = {}
    with gzip.open(archive, "rt", encoding="utf8") as f:
        for first, last, cc in csv.reader(f):
            if not missing:
                break
            a = ipaddress.ip_address(first)
            if not any(i.version == a.version for i in missing):
                continue
            b = ipaddress.ip_address(last)
            found = {i for i in missing if i.version == a.version and a <= i <= b}
            result.update({str(i): cc for i in found})
            missing -= found
    return result


def lookup(host, layout, value, root):
    name = hostname(value)
    result = host.read("route_node.py", layout, name)
    return route_report(name, result, root)


def route_report(name,result,root,direct=False):
    month, rows = result["month"], result["addresses"]
    addresses = [r["ip"] for r in rows if r["exit"] != "Special address"]
    cache = root / "cache" / "countries"
    make_private_subdir(cache)
    if not re.fullmatch(r"\d{4}-(?:0[1-9]|1[012])", month):
        raise ValueError(tr("Unrecognized country data release."))
    archive = cache / (month + ".csv.gz")
    country, note = {}, ""
    if addresses:
        try:
            if not archive.exists():
                with tempfile.TemporaryDirectory(dir=cache) as temp:
                    pending = Path(temp) / "download.gz"
                    subprocess.run(
                        [
                            "curl",
                            "--proto",
                            "=https",
                            "--proto-redir",
                            "=https",
                            "-fsSL",
                            "--retry",
                            "2",
                            "--max-time",
                            "75",
                            "--max-filesize",
                            "35000000",
                            "-o",
                            str(pending),
                            f"https://download.db-ip.com/free/dbip-country-lite-{month}.csv.gz",
                        ],
                        check=True,
                    )
                    country = countries(pending, addresses)
                    os.replace(pending, archive)
            else:
                country = countries(archive, addresses)
        except (OSError, ValueError, EOFError, subprocess.SubprocessError):
            note = (
                tr("The country database could not be read. Exit results below come from the server.")
            )
    decision = "A" if direct else "B"
    lines = [tr("{0} · DNS and routes on {1} · DB-IP {2}").format(name, decision, month)]
    for dest in dict.fromkeys(row["exit"] for row in rows):
        lines.append("")
        if dest in ("A", "B"):
            route = (
                (tr("Device → A → Site") if direct else tr("Device → A → B → A → Site"))
                if dest == "A"
                else tr("Device → A → B → Site")
            )
            lines.extend([route, tr("Main profile · VPN ends at {0} · Site sees {1}").format(decision, dest)])
        else:
            lines.append(
                tr("Main profile · Route unconfirmed")
                if dest in ("Unknown","Unavailable")
                else tr("Special address · No public exit")
            )
        for row in (r for r in rows if r["exit"] == dest):
            lines.append(
                f"{row['ip']}   {country.get(row['ip'], '—')}   "
                + (tr("Exit {0}").format(dest) if dest in ("A", "B") else tr(dest))
                + (" · " + tr(row["reason"]) if row.get("reason") else "")
            )
    if note:
        lines.append(note)
    return "\n".join(lines)
