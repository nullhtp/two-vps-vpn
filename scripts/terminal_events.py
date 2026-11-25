"""Keyboard, mouse and paste events from a POSIX terminal or a Windows console."""

import codecs
import os
import re
import shutil
import sys
from contextlib import contextmanager
from dataclasses import dataclass

from i18n import tr


@dataclass(frozen=True)
class Mouse:
    x: int
    y: int
    action: str


@dataclass(frozen=True)
class Paste:
    value: str


LIMIT = 65536
ESCAPES = {
    b"[A": "up",
    b"[B": "down",
    b"[C": "right",
    b"[D": "left",
    b"OA": "up",
    b"OB": "down",
    b"OC": "right",
    b"OD": "left",
    b"[H": "home",
    b"[F": "end",
    b"OH": "home",
    b"OF": "end",
    b"[1~": "home",
    b"[4~": "end",
    b"[5~": "pageup",
    b"[6~": "pagedown",
    b"[3~": "delete",
    b"[Z": "backtab",
}


def escape_event(sequence):
    match = re.fullmatch(rb"\[<(\d{1,3});(\d{1,6});(\d{1,6})([Mm])", sequence)
    if match:
        button, x, y = map(int, match.groups()[:3])
        if match[4] == b"M" and button in (0, 64, 65):
            return Mouse(x, y, {0: "click", 64: "wheelup", 65: "wheeldown"}[button])
        return ""
    return ESCAPES.get(sequence, "")


@contextmanager
def input_mode(ansi):
    if not ansi:
        yield
        return
    if os.name == "nt":
        from windows_input import console_mode

        with console_mode():
            yield
        return
    import termios

    try:
        fd = sys.stdin.fileno()
        old = termios.tcgetattr(fd)
    except (OSError, ValueError, termios.error):
        yield
        return
    new = termios.tcgetattr(fd)
    new[3] &= ~(termios.ECHO | termios.ICANON)
    new[6][termios.VMIN], new[6][termios.VTIME] = 1, 0
    termios.tcsetattr(fd, termios.TCSANOW, new)
    try:
        print("\x1b[?1000h\x1b[?1006h\x1b[?2004h", end="", flush=True)
        yield
    finally:
        print("\x1b[?2004l\x1b[?1006l\x1b[?1000l\x1b[?25h", end="", flush=True)
        termios.tcsetattr(fd, termios.TCSANOW, old)


def read_key():
    if os.name == "nt":
        from windows_input import read_event

        return read_event()
    import select

    fd = sys.stdin.fileno()
    size = shutil.get_terminal_size()

    def ready(timeout):
        return bool(select.select([fd], [], [], timeout)[0])

    while not ready(0.15):
        if shutil.get_terminal_size() != size:
            return "resize"
    first = os.read(fd, 1)
    if not first:
        raise EOFError
    if first == b"\x1b" and ready(0.06):
        sequence = os.read(fd, 1)
        if sequence in (b"[", b"O"):
            while len(sequence) < 48 and ready(0.08):
                char = os.read(fd, 1)
                sequence += char
                if not char or 64 <= char[0] <= 126:
                    break
        if sequence == b"[200~":
            end = b"\x1b[201~"
            data, tail, overflow = bytearray(), bytearray(), False
            while ready(4):
                char = os.read(fd, 1)
                if not char:
                    raise EOFError
                tail = (tail + char)[-len(end) :]
                if len(data) < LIMIT + len(end):
                    data.extend(char)
                else:
                    overflow = True
                if tail == end:
                    if overflow:
                        raise ValueError(tr("The pasted text exceeds 64 KB."))
                    return Paste(data[: -len(end)].decode("utf-8", "replace"))
            raise ValueError(tr("Incomplete paste. Paste the text again."))
        return escape_event(sequence)
    decoder = codecs.getincrementaldecoder(sys.stdin.encoding or "utf-8")(errors="replace")
    key = decoder.decode(first)
    while not key and ready(0.1):
        more = os.read(fd, 1)
        key = decoder.decode(more, final=not more)
    return key
