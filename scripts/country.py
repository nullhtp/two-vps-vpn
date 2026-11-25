#!/usr/bin/python3
"""IP geolocation by DB-IP (https://db-ip.com), CC BY 4.0. Uses the RU subset."""
import csv
import datetime
import gzip
import ipaddress
import os
from pathlib import Path
import subprocess
import tempfile

base = Path("/opt/two-vps-vpn/etc")
table = "inet two_vps_vpn"
os.umask(0o077)


def build(archive, output, release, target_table=None):
    target_table = target_table or table
    groups = {4: [], 6: []}
    with gzip.open(archive, "rt", encoding="utf-8", newline="") as source:
        for first, last, country in csv.reader(source):
            if country != "RU":
                continue
            start, end = ipaddress.ip_address(first), ipaddress.ip_address(last)
            if start.version != end.version or int(end) < int(start):
                raise ValueError("invalid country range")
            if not start.is_global or not end.is_global:
                continue
            group = groups[start.version]
            if group and int(start) <= int(group[-1][1]):
                raise ValueError("country rows overlap or are out of order")
            if group and int(start) == int(group[-1][1]) + 1:
                group[-1] = (group[-1][0], end)
            else:
                group.append((start, end))
    total4 = sum(int(end) - int(start) + 1 for start, end in groups[4])
    if not 1_000_000 < total4 < 120_000_000 or len(groups[4]) < 1000 or len(groups[6]) < 100:
        raise ValueError("incomplete RU country data")
    with output.open("w") as result:
        print(
            f"# {release} | IP Geolocation by DB-IP, https://db-ip.com, RU subset, https://creativecommons.org/licenses/by/4.0/",
            file=result,
        )
        for family, group in groups.items():
            name = f"ru{family}"
            print(f"flush set {target_table} {name}", file=result)
            for offset in range(0, len(group), 450):
                intervals = [
                    str(a) if a == b else f"{a}-{b}" for a, b in group[offset : offset + 450]
                ]
                print(f"add element {target_table} {name} {{ " + ", ".join(intervals) + " }", file=result)
    print(
        f"DB-IP {release}: {len(groups[4])} IPv4 ranges, {len(groups[6])} IPv6 ranges", flush=True
    )


def update():
    current = datetime.datetime.now(datetime.timezone.utc).date()
    release = current.strftime("%Y-%m")
    cached = base / "ru.nft"
    if cached.exists():
        with cached.open() as existing:
            if existing.readline().startswith(f"# {release} |"):
                return
    with tempfile.TemporaryDirectory(dir=base) as directory:
        scratch = Path(directory)
        archive, candidate = scratch / "country.gz", scratch / "ru.nft"
        previous = (current.replace(day=1) - datetime.timedelta(days=1)).strftime("%Y-%m")
        for month in (release, previous):
            if month == previous and cached.exists():
                return
            url = f"https://download.db-ip.com/free/dbip-country-lite-{month}.csv.gz"
            download = subprocess.run(
                [
                    "curl",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "-fsSL",
                    "--retry",
                    "2",
                    "--connect-timeout",
                    "10",
                    "--max-time",
                    "140",
                    "--output",
                    str(archive),
                    "--write-out",
                    "%{http_code}",
                    url,
                ],
                stdout=subprocess.PIPE,
                text=True,
            )
            if download.returncode == 0:
                break
            if download.stdout != "404":
                download.check_returncode()
        else:
            raise RuntimeError("Country data is unavailable for this month and last month.")
        build(archive, candidate, month)
        if (
            subprocess.run(
                ["nft", "list", "table", *table.split()], capture_output=True
            ).returncode
            == 0
        ):
            subprocess.run(["nft", "-c", "-f", str(candidate)], check=True)
            subprocess.run(["nft", "-f", str(candidate)], check=True)
        else:
            # Validate initial data together with its table before exposing either to traffic.
            combined = (base / "firewall.nft").read_bytes() + b"\n" + candidate.read_bytes()
            subprocess.run(["nft", "-c", "-f", "-"], input=combined, check=True)
        os.replace(candidate, cached)


if __name__ == "__main__":
    import fcntl
    with (base / "country.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        update()
