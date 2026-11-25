"""Read native console events, including mouse input in Windows Terminal and conhost."""

import ctypes
import msvcrt
import sys
from contextlib import contextmanager
from ctypes import wintypes as W

from terminal_events import Mouse

kernel = ctypes.windll.kernel32


class Coord(ctypes.Structure):
    _fields_ = [("x", ctypes.c_short), ("y", ctypes.c_short)]


class Rect(ctypes.Structure):
    _fields_ = [(s, ctypes.c_short) for s in ("left", "top", "right", "bottom")]


class BufferInfo(ctypes.Structure):
    _fields_ = [
        ("size", Coord),
        ("cursor", Coord),
        ("attrs", W.WORD),
        ("window", Rect),
        ("maxsize", Coord),
    ]


class Key(ctypes.Structure):
    _fields_ = [
        ("down", W.BOOL),
        ("repeat", W.WORD),
        ("vk", W.WORD),
        ("scan", W.WORD),
        ("char", W.WCHAR),
        ("mod", W.DWORD),
    ]


class Pointer(ctypes.Structure):
    _fields_ = [("pos", Coord), ("buttons", W.DWORD), ("mod", W.DWORD), ("flags", W.DWORD)]


class Data(ctypes.Union):
    _fields_ = [("key", Key), ("mouse", Pointer)]


class Record(ctypes.Structure):
    _fields_ = [("kind", W.WORD), ("data", Data)]


def handle(stream):
    return W.HANDLE(msvcrt.get_osfhandle(stream.fileno()))


@contextmanager
def console_mode():
    try:
        source = handle(sys.stdin)
    except (ValueError, OSError):
        yield
        return
    old = W.DWORD()
    if not kernel.GetConsoleMode(source, ctypes.byref(old)):
        yield
        return
    # Keep processed Ctrl+C, receive native mouse/window input, suspend Quick Edit.
    mode = (old.value | 0x80 | 0x10 | 0x08) & ~(0x40 | 0x200 | 0x02 | 0x04)
    if not kernel.SetConsoleMode(source, mode):
        raise ctypes.WinError()
    try:
        yield
    finally:
        kernel.SetConsoleMode(source, old.value)


def read_event():
    source = handle(sys.stdin)
    surrogate = ""
    while True:
        record, count = Record(), W.DWORD()
        if not kernel.ReadConsoleInputW(source, ctypes.byref(record), 1, ctypes.byref(count)):
            raise ctypes.WinError()
        if record.kind == 4:
            return "resize"
        if record.kind == 2:
            mouse = record.data.mouse
            if mouse.flags == 4:
                action = "wheelup" if ctypes.c_short(mouse.buttons >> 16).value > 0 else "wheeldown"
            elif mouse.flags in (0, 2) and mouse.buttons & 1:
                action = "click"
            else:
                continue
            info = BufferInfo()
            kernel.GetConsoleScreenBufferInfo(handle(sys.stdout), ctypes.byref(info))
            return Mouse(
                mouse.pos.x - info.window.left + 1, mouse.pos.y - info.window.top + 1, action
            )
        if record.kind != 1 or not record.data.key.down:
            continue
        key = record.data.key
        special = {
            0x26: "up",
            0x28: "down",
            0x25: "left",
            0x27: "right",
            0x24: "home",
            0x23: "end",
            0x21: "pageup",
            0x22: "pagedown",
            0x2E: "delete",
            0x1B: "\x1b",
            0x0D: "\r",
            0x09: "backtab" if key.mod & 0x10 else "\t",
        }
        if key.vk in special:
            return special[key.vk]
        if key.mod & 0x0C and key.vk == 0x4B:
            return "\x0b"
        char = key.char
        if not char or char == "\0":
            continue
        if "\ud800" <= char <= "\udbff":
            surrogate = char
            continue
        if surrogate and "\udc00" <= char <= "\udfff":
            return chr(0x10000 + ((ord(surrogate) - 0xD800) << 10) + ord(char) - 0xDC00)
        return char
