"""Local desktop handoff. Only pass a path to a known VPN document handler."""

import os
import plistlib
import re
import shutil
import subprocess
import sys
from pathlib import Path

from controller import open_folder


def reveal_file(path):
    path = Path(path).resolve(strict=True)
    if sys.platform == "darwin":
        subprocess.run(["open", "-R", str(path)], check=True)
    elif os.name == "nt":
        # Explorer parses /select and its argument as one command-line switch.
        subprocess.Popen(
            'explorer.exe /select,"' + str(path) + '"',
            executable=str(Path(os.environ["WINDIR"]) / "explorer.exe"),
        )
    else:
        if shutil.which("gdbus"):
            uri = path.as_uri()
            try:
                result = subprocess.run(
                    [
                        "gdbus",
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.FileManager1",
                        "--object-path",
                        "/org/freedesktop/FileManager1",
                        "--method",
                        "org.freedesktop.FileManager1.ShowItems",
                        "['" + uri + "']",
                        "",
                    ],
                    capture_output=True,
                    timeout=6,
                    check=False,
                )
                if result.returncode == 0:
                    return True
            except (OSError, subprocess.TimeoutExpired):
                pass
        if not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")) or not shutil.which(
            "xdg-open"
        ):
            return False
        open_folder(path.parent)
        return False
    return True


def mac_handles(app, extension):
    try:
        with (app / "Contents/Info.plist").open("rb") as f:
            info = plistlib.load(f)
    except (OSError, ValueError, plistlib.InvalidFileException):
        return False
    types = info.get("UTExportedTypeDeclarations", []) + info.get("UTImportedTypeDeclarations", [])

    def values(v):
        return [v] if isinstance(v, str) else v or []

    identifiers = {
        item.get("UTTypeIdentifier")
        for item in types
        if extension
        in values(item.get("UTTypeTagSpecification", {}).get("public.filename-extension"))
    }
    return any(
        extension in values(row.get("CFBundleTypeExtensions"))
        or bool(identifiers.intersection(values(row.get("LSItemContentTypes"))))
        for row in info.get("CFBundleDocumentTypes", [])
    )


def windows_handler(ext):
    import ctypes
    from ctypes import wintypes

    size = wintypes.DWORD(32768)
    buffer = ctypes.create_unicode_buffer(size.value)
    query = ctypes.windll.shlwapi.AssocQueryStringW
    return buffer.value if query(0, 2, ext, "open", buffer, ctypes.byref(size)) == 0 else ""


def linux_handler(path):
    if not shutil.which("xdg-mime") or not shutil.which("gio"):
        return None

    def mime(*args):
        result = subprocess.run(
            ["xdg-mime", "query", *args],
            capture_output=True,
            text=True,
            timeout=5,
            check=False,
        )
        return result.stdout.strip() if result.returncode == 0 else ""

    content_type = mime("filetype", str(path))
    if not content_type:
        return None
    application = mime("default", content_type)
    if not re.fullmatch(r"(?:[A-Za-z0-9_-]+\.)*amneziavpn\.desktop", application, re.I):
        return None
    dirs = [
        os.environ.get("XDG_DATA_HOME", str(Path.home() / ".local/share")),
        *os.environ.get("XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(":"),
    ]
    for directory in dirs:
        file = Path(directory) / "applications" / application
        if file.is_file() and re.search(
            r"^Exec=[^\n]*%[fFuU]", file.read_text(encoding="utf8"), re.M
        ):
            return file
    return None


def open_in_amnezia(path):
    path = Path(path).resolve(strict=True)
    if path.suffix.lower() != ".conf":
        return False
    if sys.platform == "darwin":
        for parent in (Path("/Applications"), Path.home() / "Applications"):
            app = parent / "AmneziaVPN.app"
            if app.is_dir() and mac_handles(app, "conf"):
                return (
                    subprocess.run(["open", "-a", str(app), str(path)], check=False).returncode == 0
                )
    elif os.name == "nt":
        handler = windows_handler(".conf")
        if Path(handler).name.casefold() == "amneziavpn.exe" and Path(handler).is_file():
            os.startfile(str(path))
            return True
    elif os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"):
        desktop = linux_handler(path)
        if desktop:
            return (
                subprocess.run(["gio", "launch", str(desktop), str(path)], check=False).returncode
                == 0
            )
    return False
