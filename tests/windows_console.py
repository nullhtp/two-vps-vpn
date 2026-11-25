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


def type_in_console(keys):
    # INPUT_RECORD's key-event union is DWORD-aligned. Write to this test's CONIN$ only.
    records = (KeyEvent * len(keys))(*(KeyEvent(1, True, 1, vk, 0, char, 0) for vk, char in keys))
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
    from ctypes import wintypes as W

    from terminal_events import Mouse, input_mode, read_key
    from windows_input import Record, handle, kernel

    rec = Record()
    rec.kind = 2
    rec.data.mouse.pos.x, rec.data.mouse.pos.y = 4, 5
    rec.data.mouse.buttons = 1
    with input_mode(True):
        written = W.DWORD()
        assert kernel.WriteConsoleInputW(
            handle(sys.stdin), ctypes.byref(rec), 1, ctypes.byref(written)
        )
        click = read_key()
        assert isinstance(click, Mouse) and click.action == "click"
        rec.kind = 1
        rec.data.key.down = True
        rec.data.key.repeat = 1
        rec.data.key.vk = 9
        rec.data.key.mod = 0x10
        assert kernel.WriteConsoleInputW(
            handle(sys.stdin), ctypes.byref(rec), 1, ctypes.byref(written)
        )
        assert read_key() == "backtab"
    type_in_console([(0x51, "q")])
    sys.argv = ["vpn", "access", "--state-dir", sys.argv[1]]
    runpy.run_path("vpn", run_name="__main__")


if __name__ == "__main__":
    main()
