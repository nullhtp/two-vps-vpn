"""Keyboard navigation and terminal-sized layouts for VPN Access."""

import codecs
from contextlib import contextmanager
from dataclasses import dataclass
import os
import shutil
import sys
import time
import unicodedata


@contextmanager
def terminal_display():
    enabled = os.environ.get("TERM") != "dumb"
    original = None
    if os.name == "nt" and enabled:
        import ctypes
        import msvcrt
        from ctypes import wintypes

        kernel = ctypes.windll.kernel32
        handle = wintypes.HANDLE(msvcrt.get_osfhandle(sys.stdout.fileno()))
        mode = wintypes.DWORD()
        enabled = bool(kernel.GetConsoleMode(handle, ctypes.byref(mode)))
        if enabled:
            original = mode.value
            enabled = bool(kernel.SetConsoleMode(handle, original | 4))
    try:
        if enabled:
            print("\x1b[?1049h", end="", flush=True)
        yield enabled
    finally:
        if enabled:
            print("\x1b[0m\x1b[?25h\x1b[?1049l", end="", flush=True)
        if original is not None:
            kernel.SetConsoleMode(handle, original)


def read_key():
    """Read one key or notify the menu when the terminal changes size."""
    size = shutil.get_terminal_size()
    if os.name == "nt":
        import msvcrt

        while not msvcrt.kbhit():
            if shutil.get_terminal_size() != size:
                return "resize"
            time.sleep(0.08)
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
        if "\ud800" <= key <= "\udbff":
            tail = msvcrt.getwch()
            if "\udc00" <= tail <= "\udfff":
                return chr(0x10000 + ((ord(key) - 0xD800) << 10) + ord(tail) - 0xDC00)
            return ""
        return key

    import select
    import termios
    import tty

    fd = sys.stdin.fileno()
    mode = termios.tcgetattr(fd)
    try:
        tty.setcbreak(fd, termios.TCSANOW)
        while not select.select([fd], [], [], 0.2)[0]:
            if shutil.get_terminal_size() != size:
                return "resize"
        first = os.read(fd, 1)
        if not first:
            raise EOFError
        if first == b"\x1b" and select.select([fd], [], [], 0.06)[0]:
            seq = os.read(fd, 1)
            if seq in (b"[", b"O"):
                while len(seq) < 8 and select.select([fd], [], [], 0.06)[0]:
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
                b"OH": "home",
                b"OF": "end",
                b"[1~": "home",
                b"[4~": "end",
                b"[5~": "pageup",
                b"[6~": "pagedown",
            }.get(seq, "")
        # Read a complete character so filtering also works with non-Latin names.
        decoder = codecs.getincrementaldecoder(sys.stdin.encoding or "utf-8")(errors="replace")
        key = decoder.decode(first)
        while not key and select.select([fd], [], [], 0.1)[0]:
            more = os.read(fd, 1)
            key = decoder.decode(more, final=not more)
        return key
    finally:
        termios.tcsetattr(fd, termios.TCSANOW, mode)


def cell_width(char):
    if unicodedata.combining(char):
        return 0
    return 2 if unicodedata.east_asian_width(char) in ("W", "F") else 1


def width(text):
    return sum(cell_width(char) for char in text)


def clip(text, limit):
    if width(text) <= limit:
        return text
    used = 0
    for index, char in enumerate(text):
        used += cell_width(char)
        if used > limit - 1:
            return text[:index] + ("…" if limit > 0 else "")
    return text


def wrap(text, limit):
    """Wrap by terminal cells, including an unbroken hostname or IPv6 address."""
    lines = []
    for paragraph in text.splitlines():
        line = ""
        for word in paragraph.split(" "):
            if line and word and width(line) + 1 + width(word) > limit:
                lines.append(line)
                line = ""
            if line:
                line += " "
            used = width(line)
            for char in word:
                cells = cell_width(char)
                if line and used + cells > limit:
                    lines.append(line)
                    line, used = "", 0
                line += char
                used += cells
        lines.append(line)
    return lines


@dataclass
class ListCursor:
    item: int = 0
    query: str = ""


@dataclass
class Menu:
    title: str
    items: list
    description: str
    section: str
    step: str
    searchable: bool
    back: str
    hints: tuple
    groups: dict


class Screen:
    def __init__(self, ansi):
        self.ansi = ansi
        self.color = ansi and "NO_COLOR" not in os.environ

    def style(self, text, code):
        return f"\x1b[{code}m{text}\x1b[0m" if self.color else text

    def dimensions(self):
        columns, rows = shutil.get_terminal_size()
        return min(92, max(1, (columns or 80) - 1)), max(1, rows or 24)

    def header(self, title, section, step, cols, height):
        if height < 8:
            return [self.style(clip(title, cols), "1")]
        crumb = clip("VPN Access  /  " + section, cols)
        label = clip(title, max(1, cols - len(step) - 2)) if step else clip(title, cols)
        if step and cols > len(step) + 7:
            label += " " * max(1, cols - width(label) - len(step)) + step
        lines = [self.style(crumb, "1;36"), self.style("─" * cols, "2")]
        if height >= 18:
            lines.append("")
        return lines + [self.style(label, "1")]

    def heading(self, title, section="Devices", step=""):
        cols, height = self.dimensions()
        margin = "  " if cols >= 40 else ""
        lines = self.header(title, section, step, cols - len(margin), height)
        start = "\x1b[?25h\x1b[H\x1b[2J" if self.ansi else "\n"
        print(start + "\n".join(margin + line for line in lines) + "\n", flush=True)

    def note(self, text, kind=""):
        cols, _ = self.dimensions()
        margin = "  " if cols >= 40 else ""
        for line in wrap(str(text), cols - len(margin)):
            print(margin + (self.style(line, kind) if kind else line), flush=True)

    def progress(self, current, total, name):
        cols, _ = self.dimensions()
        count = f"{current}/{total}"
        bar = ""
        if cols >= 48:
            done = 12 * (current - 1) // total
            bar = "[" + "=" * done + " " * (12 - done) + "]  "
        line = clip(f"  {bar}{count}  {name}", cols)
        print(("\r\x1b[2K" if self.ansi else "") + line, end="" if self.ansi else "\n", flush=True)

    def footer(self, menu, searching, visible, cols, height):
        if not self.ansi or height < 3:
            return []
        if height < 6:
            hint = "Esc Clear" if searching else "Esc/Q " + menu.back
            return [self.style(clip("Enter Select  " + hint, cols), "36")]
        footer = ["↑↓ Move", "Enter Select"]
        if menu.searchable:
            footer.append("Esc Clear" if searching else "/ Search")
        if not searching:
            footer.append("Esc/Q " + menu.back)
        elif not visible:
            footer = ["Backspace Edit", "Esc Clear"]
        if cols < 47:
            footer[0] = "↑↓" if not searching or visible else "⌫ Edit"
        # Keep shortcut and action together when the footer needs two lines.
        foot = [""]
        for hint in footer:
            if foot[-1] and width(foot[-1]) + 3 + len(hint) > cols:
                foot.append("")
            foot[-1] = (foot[-1] + "   " + hint).strip()
        foot = [self.style(clip(hint, cols), "36") for hint in foot]
        if height >= 12:
            foot.insert(0, self.style("─" * cols, "2"))
        return foot

    def menu_frame(self, menu, visible, index, query, searching):
        cols, height = self.dimensions()
        margin = "  " if cols >= 40 else ""
        cols -= len(margin)
        header = (
            self.header(menu.title, menu.section, menu.step, cols, height) if height > 1 else []
        )
        foot = self.footer(menu, searching, visible, cols, height)
        meta = []
        if menu.searchable and height >= 4:
            if searching or query:
                meta = [
                    "Search  "
                    + (query or "Type a device name")
                    + f"   ·   {len(visible)}/{len(menu.items)}"
                ]
            else:
                meta = [f"{len(menu.items)} device{'s' if len(menu.items) != 1 else ''}"]
        if self.ansi and foot:
            # Even in a very short window the focused action gets a line.
            footer_space = max(0, height - len(header) - len(meta) - 1)
            foot = foot[-footer_space:] if footer_space else []
        detail = wrap(menu.description, cols)
        room = height - len(header) - len(foot) - len(meta)
        if self.ansi:
            detail = detail[: max(0, room - min(5, max(1, len(visible))))]
        top = header + detail + [self.style(clip(line, cols), "36") for line in meta]
        if height >= 16 and height - len(top) - len(foot) > min(5, len(visible)):
            top.append("")
        available = (
            max(1, height - len(top) - len(foot))
            if self.ansi
            else len(visible) + 2 * len(menu.groups) + 1
        )
        use_groups = bool(menu.groups) and len(visible) + len(menu.groups) <= available
        space_groups = use_groups and len(visible) + 2 * len(menu.groups) <= available
        scroll = len(visible) > available
        rows = max(1, available - (1 if scroll and available >= 2 else 0))
        offset = min(max(0, index - rows // 2), max(0, len(visible) - rows))
        lines = list(top)
        numbered = not self.ansi or len(visible) <= 9
        digits = len(str(len(visible)))
        show_hints = bool(menu.hints) and (
            cols >= 64 or cols >= 24 and max(map(width, menu.hints)) <= 13
        )
        label_col = min(max((width(s) for s in menu.items), default=0) + 2, cols // 2)
        for pos in range(offset, min(offset + rows, len(visible))):
            original = visible[pos]
            if use_groups and original in menu.groups:
                if space_groups and pos > 0:
                    lines.append("")
                lines.append(self.style(clip(menu.groups[original], cols), "1;36"))
            selected = pos == index
            number = f"{pos + 1:>{digits}}  " if numbered else ""
            prefix = ("› " if selected else "  ") + number
            row = clip(prefix + menu.items[original], cols)
            if show_hints:
                label = clip(menu.items[original], label_col - 1)
                left = prefix + label + " " * (label_col - width(label))
                hint = clip(menu.hints[original], max(0, cols - width(left)))
                row = left + (hint if selected else self.style(hint, "2"))
            if selected:
                row = self.style(row + " " * max(0, cols - width(row)), "1;7")
            lines.append(row)
        if not visible:
            lines.append(clip("No matches. Try a shorter name.", cols))
        if scroll and available >= 2:
            count = f"{offset + 1}–{min(offset + rows, len(visible))} of {len(visible)}"
            lines.append(self.style(clip(count, cols), "2"))
        if self.ansi:
            lines.extend([""] * max(0, height - len(foot) - len(lines)))
        lines += foot
        return [margin + line for line in lines], rows

    def choose(
        self,
        title,
        items,
        description="",
        searchable=False,
        back="Back",
        initial=0,
        *,
        section="Devices",
        step="",
        hints=(),
        groups=None,
        cursor=None,
        shortcuts=None,
    ):
        menu = Menu(title, items, description, section, step, searchable, back, hints, groups or {})
        query = cursor.query if cursor else ""
        searching = bool(query) and self.ansi
        index = None
        while True:
            visible = [i for i, item in enumerate(items) if query.casefold() in item.casefold()]
            if index is None:
                selected = cursor.item if cursor else initial
                index = visible.index(selected) if selected in visible else 0
            lines, rows = self.menu_frame(menu, visible, index, query, searching)
            if self.ansi:
                # Paint a single frame and clear left-over rows after filtering or resizing.
                sys.stdout.write(
                    "\x1b[?25l\x1b[H" + "\n".join("\x1b[2K" + line for line in lines) + "\x1b[J"
                )
                sys.stdout.flush()
                try:
                    key = read_key()
                finally:
                    print("\x1b[?25h", end="", flush=True)
            else:
                print("\n" + "\n".join(lines))
                hint = ", /name to search" if searchable else ""
                key = input(f"Number{hint}, Enter to select, Q to {back.lower()} > ").strip()
            if key == "resize":
                continue
            if key == "\x03":
                raise KeyboardInterrupt
            if searching:
                if key == "\x1b":
                    searching, query, index = False, "", 0
                    continue
                if key in ("\b", "\x7f"):
                    query, index = query[:-1], 0
                    continue
                if len(key) == 1 and key.isprintable():
                    query, index = query + key, 0
                    continue
            elif searchable and (key == "/" or not self.ansi and key.startswith("/")):
                query = "" if self.ansi else key[1:].strip()
                searching, index = self.ansi, 0
                continue
            command = key.lower()
            if command in ("q", "0", "\x1b", "\x04"):
                return None
            moves = {
                "up": -1,
                "down": 1,
                "k": -1,
                "j": 1,
                "pageup": -rows,
                "pagedown": rows,
                "home": -len(visible),
                "end": len(visible),
            }
            if command in moves:
                index = max(0, min(len(visible) - 1, index + moves[command]))
                continue
            if shortcuts and command in shortcuts:
                return shortcuts[command]
            if command in ("\r", "\n") or not self.ansi and not command:
                if not visible:
                    continue
            elif command in {str(n) for n in range(1, len(visible) + 1)} and (
                not self.ansi or len(visible) <= 9
            ):
                index = int(command) - 1
            else:
                continue
            if cursor:
                cursor.item, cursor.query = visible[index], query
            return visible[index]


def read_report(screen, title, text, confirm=None):
    """Paginate long results, including on a small terminal with no scrollback."""
    page = 0
    while True:
        cols, height = screen.dimensions()
        if confirm and (height < 12 or cols < 18):
            screen.heading(title)
            print(text, flush=True)
            return (
                input(f"  {confirm}? Type YES to confirm, or press Enter to go back > ").strip()
                == "YES"
            )
        lines = wrap(text, max(9, cols - 4))
        size = max(1, height - 13)
        last = max(0, (len(lines) - 1) // size)
        page = min(page, last)
        actions = []
        if page < last:
            actions.append("Next page")
        if page:
            actions.append("Previous page")
        if confirm and page == last:
            actions.append(confirm)
        actions.append("Back")
        choice = screen.choose(
            title,
            actions,
            "\n".join(lines[page * size : (page + 1) * size]),
            section=f"Results · {page + 1}/{last + 1}",
        )
        if choice is None or actions[choice] == "Back":
            return
        if confirm and actions[choice] == confirm:
            return True
        page += 1 if actions[choice] == "Next page" else -1
