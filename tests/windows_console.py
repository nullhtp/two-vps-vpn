"""Drive the real Windows console input queue in an isolated CI console window."""

import ctypes
import msvcrt
import os
import runpy
import sys
from ctypes import wintypes
from pathlib import Path


class KeyEvent(ctypes.Structure):
    _fields_ = [
        ("event_type", wintypes.WORD),
        ("down", wintypes.BOOL),
        ("repeat", wintypes.WORD),
        ("virtual_key", wintypes.WORD),
        ("scan", wintypes.WORD),
        ("char", wintypes.WCHAR),
        ("controls", wintypes.DWORD),
    ]


def enqueue(records):
    # The program's stdin is read-only. Inject test events through a separate writable handle.
    written = wintypes.DWORD()
    fd = os.open("CONIN$", os.O_RDWR | os.O_BINARY)
    try:
        handle = wintypes.HANDLE(msvcrt.get_osfhandle(fd))
        if not ctypes.windll.kernel32.WriteConsoleInputW(
            handle, records, len(records), ctypes.byref(written)
        ):
            raise ctypes.WinError()
        assert written.value == len(records)
    finally:
        os.close(fd)


def type_in_console(keys):
    records = (KeyEvent * len(keys))(*(KeyEvent(1, True, 1, vk, 0, char, 0) for vk, char in keys))
    enqueue(records)


def main():
    sys.stdin = open("CONIN$", encoding="utf-8")
    sys.stdout = open("CONOUT$", "w", encoding="utf-8", buffering=1)
    assert sys.stdin.isatty() and sys.stdout.isatty()
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
    from terminal_ui import Screen, terminal_display

    # VK_PACKET supplies the same Unicode characters as a pasted device name.
    type_in_console([(0xBF, "/"), (0xE7, "и"), (0xE7, "р"), (0x0D, "\r")])
    with terminal_display() as ansi:
        assert ansi
        assert Screen(ansi).choose("Devices", ["Alex", "Ира"], searchable=True) == 1
    from terminal_events import Mouse, input_mode, read_key
    from windows_input import Record

    def next_input():
        event = read_key()
        while event == "resize":
            event = read_key()
        return event

    rec = Record()
    rec.kind = 2
    rec.data.mouse.pos.x, rec.data.mouse.pos.y = 4, 5
    rec.data.mouse.buttons = 1
    with input_mode(True):
        enqueue((Record * 1)(rec))
        click = next_input()
        assert isinstance(click, Mouse) and click.action == "click"
        rec.data.mouse.flags = 4
        rec.data.mouse.buttons = 120 << 16
        enqueue((Record * 1)(rec))
        assert next_input().action == "wheelup"
        rec = Record()
        rec.kind = 1
        rec.data.key.down = True
        rec.data.key.repeat = 1
        rec.data.key.vk = 9
        rec.data.key.mod = 0x10
        enqueue((Record * 1)(rec))
        assert next_input() == "backtab"
    type_in_console([(0x51, "q")])
    sys.argv = ["vpn", "access", "--state-dir", sys.argv[1]]
    runpy.run_path("vpn", run_name="__main__")


if __name__ == "__main__":
    main()
