"""Private local state and locking on the computer that issues profiles."""

import errno
import os
import platform
import subprocess
import sys
import time
from contextlib import contextmanager
from pathlib import Path

from i18n import tr


def state_directory():
    if os.name == "nt":
        return Path(os.environ["LOCALAPPDATA"]) / "two-vps-vpn"
    if platform.system() == "Darwin":
        return Path.home() / "Library/Application Support/two-vps-vpn"
    return Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "two-vps-vpn"


# Refuse shared existing directories. New directories get a private DACL at creation.
WINDOWS_PRIVATE_DIR = r"""
$ErrorActionPreference = 'Stop'
$p = $env:TVPN_STATE_PATH
$me = [Security.Principal.WindowsIdentity]::GetCurrent().User
if (-not [IO.Directory]::Exists($p)) {
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($me)
    $acl.SetAccessRuleProtection($true, $false)
    $rule = [Security.AccessControl.FileSystemAccessRule]::new(
        $me, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow')
    $acl.AddAccessRule($rule)
    [void][IO.Directory]::CreateDirectory($p, $acl)
}
$acl = [IO.Directory]::GetAccessControl($p)
if ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne $me.Value) { exit 1 }
$allowed = @($me.Value, 'S-1-5-18', 'S-1-5-32-544', 'S-1-3-0')
foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
    if ($rule.AccessControlType -eq 'Allow' -and $rule.IdentityReference.Value -notin $allowed) { exit 1 }
}
"""


def prepare_state(root):
    if os.name == "nt":
        result = subprocess.run(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", WINDOWS_PRIVATE_DIR],
            env={**os.environ, "TVPN_STATE_PATH": str(root)},
            capture_output=True,
        )
        if result.returncode:
            raise ValueError(
                tr("Choose a private NTFS state folder owned by your Windows account: {0}").format(root)
            )
    else:
        root.mkdir(mode=0o700, parents=True, exist_ok=True)
        if root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077:
            raise ValueError(
                tr("The state folder must belong to you and have permissions 700: {0}").format(root)
            )


def make_private_subdir(path):
    # On Windows, inherit the private state ACL instead of replacing it with a mode-based ACL.
    path.mkdir(mode=0o777 if os.name == "nt" else 0o700, parents=True, exist_ok=True)


@contextmanager
def local_lock(path):
    with path.open("a+b") as handle:
        if os.name == "nt":
            import msvcrt

            handle.seek(0)
            while True:
                try:
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                    break
                except OSError as exc:
                    if exc.errno not in (errno.EACCES, errno.EDEADLK):
                        raise
                    time.sleep(0.2)
        else:
            import fcntl

            fcntl.flock(handle, fcntl.LOCK_EX)
        yield  # Closing the handle also releases the OS lock after an exception or exit.


def open_folder(path):
    if os.name == "nt":
        os.startfile(str(path))
    else:
        opener = "open" if sys.platform == "darwin" else "xdg-open"
        subprocess.run([opener, str(path)], check=True)


def copy_text(value):
    """Send plain text to a local clipboard over stdin."""
    import shutil

    if sys.platform == "darwin":
        commands = [["pbcopy"]]
    elif os.name == "nt":
        script = "[Console]::InputEncoding=[Text.UTF8Encoding]::new($false); Set-Clipboard -Value ([Console]::In.ReadToEnd())"
        commands = [["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script]]
    else:
        commands = []
        if os.environ.get("WAYLAND_DISPLAY"):
            commands.append(["wl-copy"])
        if os.environ.get("DISPLAY"):
            commands.extend(
                [["xclip", "-selection", "clipboard"], ["xsel", "--clipboard", "--input"]]
            )
    for command in commands:
        if shutil.which(command[0]):
            try:
                result = subprocess.run(
                    command,
                    input=value.encode("utf-8"),
                    timeout=8,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
            except (OSError, subprocess.TimeoutExpired):
                continue
            if result.returncode == 0:
                return True
    return False


def read_clipboard():
    """Read local text only after an explicit Paste action. Never log the contents."""
    import shutil

    if sys.platform == "darwin":
        commands = [["pbpaste"]]
    elif os.name == "nt":
        commands = [
            [
                "powershell.exe",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Console]::Write((Get-Clipboard -Raw))",
            ]
        ]
    else:
        commands = [["wl-paste", "--no-newline"]] if os.environ.get("WAYLAND_DISPLAY") else []
        if os.environ.get("DISPLAY"):
            commands.extend(
                [["xclip", "-selection", "clipboard", "-o"], ["xsel", "--clipboard", "--output"]]
            )
    for command in commands:
        if shutil.which(command[0]):
            try:
                result = subprocess.run(command, capture_output=True, timeout=4, check=False)
            except (OSError, subprocess.TimeoutExpired):
                continue
            if result.returncode == 0:
                if len(result.stdout) > 65536:
                    raise ValueError(
                        tr("Copy just the connection details for one server (up to 64 KB).")
                    )
                return result.stdout.decode("utf8", "replace")
    return None
