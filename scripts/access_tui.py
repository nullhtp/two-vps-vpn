"""Interactive guest access manager. Uses the system terminal and native SSH prompts."""

from contextlib import contextmanager
import os
import shutil
import subprocess
import sys

from controller import open_folder
from guest_node import label
from guests import device_names, names_from_file, numbered_names, print_result
from setup_wizard import setup


@contextmanager
def terminal_display():
    if os.name != "nt":
        yield os.environ.get("TERM") != "dumb"
        return
    import ctypes
    import msvcrt
    from ctypes import wintypes

    kernel = ctypes.windll.kernel32
    handle = wintypes.HANDLE(msvcrt.get_osfhandle(sys.stdout.fileno()))
    mode = wintypes.DWORD()
    enabled = kernel.GetConsoleMode(handle, ctypes.byref(mode)) and kernel.SetConsoleMode(
        handle, mode.value | 4
    )
    try:
        yield bool(enabled)
    finally:
        if enabled:
            kernel.SetConsoleMode(handle, mode.value)


def read_key():
    if os.name == "nt":
        import msvcrt

        key = msvcrt.getwch()
        if key in ("\x00", "\xe0"):
            return {
                "H": "up",
                "P": "down",
                "G": "home",
                "O": "end",
                "I": "pageup",
                "Q": "pagedown",
            }.get(msvcrt.getwch(), "")
        return key
    import select
    import termios
    import tty

    fd = sys.stdin.fileno()
    mode = termios.tcgetattr(fd)
    try:
        tty.setcbreak(fd, termios.TCSANOW)
        key = os.read(fd, 1)
        if not key:
            raise EOFError
        if key == b"\x1b" and select.select([fd], [], [], 0.08)[0]:
            seq = os.read(fd, 1)
            if seq in (b"[", b"O"):
                while len(seq) < 8 and select.select([fd], [], [], 0.08)[0]:
                    byte = os.read(fd, 1)
                    seq += byte
                    if not byte or 64 <= byte[0] <= 126:
                        break
            return {
                b"[A": "up",
                b"[B": "down",
                b"OA": "up",
                b"OB": "down",
                b"[H": "home",
                b"[F": "end",
                b"[5~": "pageup",
                b"[6~": "pagedown",
            }.get(seq, "")
        return key.decode("ascii", errors="ignore")
    finally:
        termios.tcsetattr(fd, termios.TCSANOW, mode)


class Screen:
    def __init__(self, ansi):
        self.ansi = ansi
        self.color = ansi and "NO_COLOR" not in os.environ

    def heading(self, title):
        if self.ansi:
            print("\x1b[2J\x1b[H", end="")
        print("\x1b[1;36mVPN ACCESS\x1b[0m" if self.color else "VPN ACCESS")
        print(title)
        width = shutil.get_terminal_size().columns or 80
        print("─" * min(60, max(1, width - 2)))

    def choose(self, title, items, description="", searchable=False, back="Back", initial=0):
        index, query = initial, ""
        while True:
            visible = [i for i, item in enumerate(items) if query.casefold() in item.casefold()]
            size = shutil.get_terminal_size()
            rows = max(1, (size.lines or 24) - 10) if self.ansi else max(1, len(visible))
            offset = min(max(0, index - rows // 2), max(0, len(visible) - rows))
            self.heading(title)
            if description:
                print(description)
            if searchable:
                print(
                    f"{len(visible)} of {len(items)} devices"
                    + (f"   Filter: {query}" if query else "")
                )
            print()
            for pos in range(offset, min(offset + rows, len(visible))):
                text = items[visible[pos]]
                number = f"{pos + 1}  " if len(visible) <= 9 or not self.ansi else ""
                pointer = ">" if pos == index and self.ansi else " "
                line = f" {pointer}  {number}{text}"[: max(1, (size.columns or 80) - 1)]
                print(f"\x1b[7m{line}\x1b[0m" if self.ansi and pos == index else line)
            if not visible:
                print("No matches.")
            if len(visible) > rows:
                print(f"    {offset + 1}–{min(offset + rows, len(visible))} of {len(visible)}")
            find = "   / Filter" if searchable else ""
            if self.ansi:
                print(f"\n↑/↓ Move   Enter Select{find}   Esc/Q {back}", flush=True)
                key = read_key().lower()
            else:
                key = input(f"\nNumber{find}   Q {back} > ").strip().lower()
            if key in ("q", "0", "\x1b", "\x04"):
                return None
            if key == "\x03":
                raise KeyboardInterrupt
            if key == "/" and searchable:
                query = input("Filter device names (blank for all) > ").strip()
                index = 0
            elif key in ("up", "k", "down", "j", "pageup", "pagedown", "home", "end"):
                move = {
                    "up": -1,
                    "k": -1,
                    "down": 1,
                    "j": 1,
                    "pageup": -rows,
                    "pagedown": rows,
                    "home": -len(visible),
                    "end": len(visible),
                }
                index = max(0, min(len(visible) - 1, index + move[key]))
            elif (key in ("\r", "\n") or not self.ansi and not key) and visible:
                return visible[index]
            elif key.isdecimal() and (not self.ansi or len(visible) <= 9):
                if 1 <= int(key) <= len(visible):
                    return visible[int(key) - 1]


def show_files(screen, command, result):
    screen.heading("Profile ready" if command == "share" else "Batch results")
    print_result(command, result)
    files = [result.path] if command == "share" else [row.path for row in result.rows if row.path]
    if not files:
        input("\nPress Enter to return. ")
        return
    folder = files[0].parent if len(files) == 1 else files[0].parent.parent
    print("\nGive each device its own VPN.conf. In AmneziaVPN use + > Import from file.")
    if input("O Open folder   Enter Back > ").strip().lower() == "o":
        open_folder(folder)


def batch_input(screen):
    mode = screen.choose(
        "Create a batch", ["Numbered names", "Paste a list of names", "Read a names file"]
    )
    if mode is None:
        return []
    if mode == 0:
        screen.heading("Numbered names")
        print("Example: Team-01, Team-02, Team-03")
        prefix = input("Name prefix (blank to go back) > ").strip()
        if not prefix:
            return []
        count = input("Number of devices > ").strip()
        start = input("First number [1] > ").strip() or "1"
        if not count.isdecimal() or not start.isdecimal():
            raise ValueError("Enter whole numbers for the count and first number.")
        return numbered_names(prefix, int(count), int(start))
    if mode == 1:
        screen.heading("Paste device names")
        print("One name per line. Finish with a single dot on its own line.")
        lines = []
        while True:
            line = input()
            if line.strip() == ".":
                return device_names(lines) if any(s.strip() for s in lines) else []
            lines.append(line)
    screen.heading("Read a names file")
    path = input("UTF-8 text file, one name per line (blank to go back) > ").strip()
    return names_from_file(path.strip('"')) if path else []


def run(perform, saved=None):
    saved = {} if saved is None else saved
    setup_defaults = dict(saved)
    first_time = not saved
    with terminal_display() as ansi:
        screen = Screen(ansi)
        while True:
            action = screen.choose(
                "Your VPN",
                [
                    "Create or reopen a profile",
                    "Browse active devices",
                    "Revoke access",
                    "Create profiles in bulk",
                    "Set up my VPN on two servers",
                ],
                "First time? Choose 5 to set up your two servers."
                if first_time
                else "Manage your devices or check a server pair.",
                back="Quit",
                initial=4 if first_time else 0,
            )
            if action is None:
                return
            try:
                if action == 4:
                    if setup(screen, perform, setup_defaults):
                        first_time = False
                    continue
                if action == 3:
                    names = batch_input(screen)
                    if not names:
                        continue
                    screen.heading(f"Review {len(names)} device names")
                    print(*names, sep="\n")
                    print("\nExisting names will reopen their profiles on the issuing computer.")
                    if input("Issue these profiles? [y/N] > ").strip().lower() not in ("y", "yes"):
                        continue

                    def progress(index, total, name):
                        print(f"[{index}/{total}] {name}", flush=True)

                    print("Connecting over SSH…", flush=True)
                    result = perform("share-batch", devices=names, progress=progress)
                    show_files(screen, "share-batch", result)
                    continue
                if action == 0:
                    screen.heading("Create or reopen a profile")
                    name = input("Device name, e.g. Alex Phone (blank to go back) > ").strip()
                    if not name:
                        continue
                    name = label(name)
                else:
                    print("Loading active devices from B…", flush=True)
                    devices = perform("users")
                    if not devices:
                        input("No active guest devices. Press Enter to return. ")
                        continue
                    title = (
                        "Choose a device to revoke" if action == 2 else "Choose a profile to reopen"
                    )
                    selected = screen.choose(title, devices, searchable=True)
                    if selected is None:
                        continue
                    name = devices[selected]
                if action == 2:
                    choice = screen.choose(
                        f"Revoke access for {name}?",
                        ["Keep access", "Revoke access"],
                        "All copies of this profile will stop working.",
                    )
                    if choice == 1:
                        print_result("revoke", perform("revoke", device=name), name)
                        input("Press Enter to return. ")
                else:
                    print("Connecting over SSH…", flush=True)
                    show_files(screen, "share", perform("share", device=name))
            except KeyboardInterrupt:
                if action == 4:
                    print("\nSetup interrupted. Choose Set up my VPN on two servers to continue.")
                elif action == 3:
                    print("\nInterrupted. You can rerun a batch to reopen completed profiles.")
                else:
                    print("\nCancelled.")
                input("Press Enter to return. ")
            except (ValueError, OSError, RuntimeError, subprocess.CalledProcessError) as exc:
                print(f"\nError: {exc}")
                input("Press Enter to return. ")
