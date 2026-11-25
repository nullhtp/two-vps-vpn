"""Keyboard navigation and terminal-sized layouts for VPN Access."""

import os
import re
import shutil
import sys
import unicodedata
from contextlib import contextmanager
from dataclasses import dataclass
from functools import wraps

from i18n import tr
from terminal_events import Mouse, Paste, input_mode, read_key


def interactive(func):
    @wraps(func)
    def session(screen, *args, **kwargs):
        if screen.in_input or not screen.ansi:
            return func(screen, *args, **kwargs)
        with input_mode(True):
            screen.in_input = True
            try:
                return func(screen, *args, **kwargs)
            finally:
                screen.in_input = False

    return session


class Navigate(Exception):
    def __init__(self, action, device=None):
        self.action = action
        self.device = device


@dataclass
class PanelChoice:
    item: int
    action: str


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
    kind: str = "menu"


class Screen:
    def __init__(self, ansi):
        self.ansi = ansi
        self.in_input = False
        self.finder = None
        self.finding = False
        self.drafts = {}
        self.device_server = "B"
        self.hits = {}
        self.find_hit = None
        self.color = ansi and "NO_COLOR" not in os.environ

    def style(self, text, code):
        return f"\x1b[{code}m{text}\x1b[0m" if self.color else text

    def dimensions(self):
        columns, rows = shutil.get_terminal_size()
        return min(116, max(1, (columns or 80) - 1)), max(1, rows or 24)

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
        section = tr(section)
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
        back_hint = "Esc " + menu.back if menu.kind in ("field", "find") else "Esc/Q " + menu.back
        if height < 6:
            hint = tr("Esc Clear") if searching else back_hint
            return [self.style(clip(tr("Enter Select  ") + hint, cols), "36")]
        footer = (
            [tr("Tab Next"), tr("Shift+Tab Previous"), tr("Enter Continue")]
            if menu.kind == "field"
            else [tr("↑↓ Move"), tr("Enter Select")]
        )
        if self.finder and not self.finding:
            footer.append(tr("Ctrl+K Find…") if cols >= 34 else tr("Find…"))
        if menu.searchable:
            footer.append(tr("Esc Clear") if searching else tr("/ Search"))
        if not searching:
            footer.append(back_hint)
        elif not visible:
            footer = [tr("Backspace Edit"), tr("Esc Clear")]
        if cols < 47:
            footer[0] = "↑↓" if not searching or visible else tr("⌫ Edit")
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

    def menu_frame(self, menu, visible, index, query, searching, columns=None):
        cols, height = self.dimensions()
        cols = columns or cols
        self.hits = {}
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
                    tr("Search  ")
                    + (
                        query
                        or (
                            tr("Type an action or device")
                            if menu.kind == "find"
                            else tr("Type a device name")
                        )
                    )
                    + f"   ·   {len(visible)}/{len(menu.items)}"
                ]
            else:
                count = len(menu.items)
                meta = [tr("{0} device" if count == 1 else "{0} devices").format(count)]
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
        numbered = not self.ansi or len(visible) <= 9 or menu.kind == "home"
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
            if self.ansi and menu.kind == "home" and pos == 9:
                number = " L  "
            prefix = ("› " if selected else "  ") + number
            row = clip(prefix + menu.items[original], cols)
            if show_hints:
                label = clip(menu.items[original], label_col - 1)
                left = prefix + label + " " * (label_col - width(label))
                hint = clip(menu.hints[original], max(0, cols - width(left)))
                row = left + (hint if selected else self.style(hint, "2"))
            if selected:
                row = self.style(row + " " * max(0, cols - width(row)), "1;7")
            self.hits[len(lines) + 1] = pos
            lines.append(row)
        if not visible:
            lines.append(clip(tr("No matches. Try a shorter name."), cols))
        if scroll and available >= 2:
            count = tr("{0}–{1} of {2}").format(offset + 1, min(offset + rows, len(visible)), len(visible))
            lines.append(self.style(clip(count, cols), "2"))
        if self.ansi:
            lines.extend([""] * max(0, height - len(foot) - len(lines)))
        lines += foot
        return [margin + line for line in lines], rows

    def draw(self, lines):
        self.find_hit = None
        for n, line in enumerate(lines, 1):
            plain = re.sub(r"\x1b\[[0-9;]*m", "", line)
            match = re.search(r"(?:Ctrl\+K )?" + re.escape(tr("Find…")), plain)
            if match:
                left = width(plain[: match.start()]) + 1
                self.find_hit = n, left, left + width(match.group()) - 1
        if self.ansi:
            sys.stdout.write(
                "\x1b[?25l\x1b[H" + "\n".join("\x1b[2K" + line for line in lines) + "\x1b[J"
            )
            sys.stdout.flush()
        else:
            print("\n" + "\n".join(lines))

    def key(self):
        key = read_key()
        if key == "\x03":
            raise KeyboardInterrupt
        if isinstance(key, Mouse) and key.action == "click" and self.find_hit:
            y, left, right = self.find_hit
            if key.y == y and left <= key.x <= right:
                key = "\x0b"
        if key == "\x0b" and self.finder and not self.finding:
            self.finder()
            return "resize"
        return key

    def ask(self, title, default="", *, secret=False, multiline=False, description=""):
        from forms import ask

        return ask(
            self,
            title,
            default,
            secret=secret,
            multiline=multiline,
            description=description,
        )

    @interactive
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
        panel=None,
        start_search=False,
        keywords=None,
        always=None,
        home=False,
    ):
        section, back = tr(section), tr(back)
        menu = Menu(
            title,
            items,
            description,
            section,
            step,
            searchable,
            back,
            hints,
            groups or {},
            "find" if start_search else "home" if home else "menu",
        )
        query = cursor.query if cursor else ""
        searching = start_search or bool(query) and self.ansi
        index, right_focus = None, None
        while True:
            cols, height = self.dimensions()
            tokens = query.casefold().split()
            visible = [
                i
                for i, item in enumerate(items)
                if all(t in (keywords[i] if keywords else item).casefold() for t in tokens)
            ]
            if always is not None and always not in visible:
                visible.append(always)
            if index is None:
                selected = cursor.item if cursor else initial
                index = visible.index(selected) if selected in visible else 0
            index = max(0, min(index, len(visible) - 1))
            if cursor:
                cursor.query = query
                if visible:
                    cursor.item = visible[index]
            split = (
                cols // 2
                if self.ansi and panel and visible and cols >= 76 and height >= 16
                else None
            )
            lines, rows = self.menu_frame(menu, visible, index, query, searching, split)
            action_hits, actions = {}, []
            if split:
                details, actions = panel(visible[index])
                if right_focus is not None:
                    right_focus = min(right_focus, len(actions) - 1)
                right = [self.style(clip(items[visible[index]], cols - split - 4), "1;36")]
                right += wrap(details, cols - split - 4) + [""]
                start = min(3, max(0, height - len(actions) - len(right) - 1))
                right = right[: max(1, height - start - len(actions))]
                for n, action in enumerate(actions):
                    action_hits[start + len(right) + 1] = n
                    right.append(
                        self.style(
                            ("› " if n == right_focus else "  ") + tr(action),
                            "1;7" if n == right_focus else "36",
                        )
                    )
                for y, content in enumerate(right, start):
                    if y < len(lines):
                        used = width(re.sub(r"\x1b\[[0-9;]*m", "", lines[y]))
                        lines[y] += " " * max(0, split - used) + " │ " + content
            else:
                right_focus = None
            self.draw(lines)
            if self.ansi:
                key = self.key()
            else:
                hint = tr(", /text to search") if searchable else ""
                key = input(
                    tr("Number{0}, Enter to select, Q to {1}, :find to search actions > ").format(hint, back.lower())
                ).strip()
                if key == ":find" and self.finder and not self.finding:
                    self.finder()
                    continue
            if isinstance(key, Paste):
                if searchable:
                    query = (query + " ".join(key.value.split()))[:160]
                    searching, index = True, 0
                continue
            if isinstance(key, Mouse):
                if key.action != "click":
                    index += -3 if key.action == "wheelup" else 3
                    continue
                if split and key.x > split:
                    if key.y in action_hits:
                        return PanelChoice(visible[index], actions[action_hits[key.y]])
                    continue
                if key.y not in self.hits:
                    continue
                index = self.hits[key.y]
                if cursor:
                    cursor.item = visible[index]
                if split:
                    right_focus = None
                    continue
                return visible[index]
            if key in ("resize", "") and self.ansi:
                continue
            if right_focus is not None:
                if key in ("left", "\x1b"):
                    right_focus = None
                    continue
                if key in ("up", "down", "\t", "backtab"):
                    shift = -1 if key in ("up", "backtab") else 1
                    next_action = right_focus + shift
                    right_focus = next_action if 0 <= next_action < len(actions) else None
                    continue
                if key in ("\r", "\n"):
                    return PanelChoice(visible[index], actions[right_focus])
            if searching and self.ansi:
                if key == "\x1b":
                    if start_search:
                        return None
                    searching, query, index = False, "", 0
                    continue
                if key in ("\b", "\x7f"):
                    query, index = query[:-1], 0
                    continue
                if len(key) == 1 and key.isprintable():
                    query, index = (query + key)[:160], 0
                    continue
            if searchable and (key == "/" or not self.ansi and key.startswith("/")):
                query = "" if self.ansi else key[1:].strip()
                searching, index = self.ansi, 0
                continue
            command = key.lower()
            if command in ("q", "0", "\x1b", "\x04"):
                return None
            if split and command in ("right", "\t", "backtab", "\r", "\n"):
                right_focus = len(actions) - 1 if command == "backtab" else 0
                continue
            moves = {
                "up": -1,
                "down": 1,
                "k": -1,
                "j": 1,
                "pageup": -rows,
                "pagedown": rows,
                "home": -len(visible),
                "end": len(visible),
                "\t": 1,
                "backtab": -1,
            }
            if command in moves:
                if command in ("\t", "backtab") and visible:
                    index = (index + moves[command]) % len(visible)
                else:
                    index = max(0, min(len(visible) - 1, index + moves[command]))
                continue
            if shortcuts and command in shortcuts:
                return shortcuts[command]
            if command in ("\r", "\n") or not self.ansi and not command:
                if not visible:
                    continue
            elif command in {str(n) for n in range(1, len(visible) + 1)} and (
                not self.ansi or len(visible) <= 9 or home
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
                input(tr("  Type YES to {0}, or press Enter to go back > ").format(confirm.lower())).strip()
                == "YES"
            )
        lines = wrap(text, max(9, cols - 4))
        size = max(1, height - 13)
        last = max(0, (len(lines) - 1) // size)
        page = min(page, last)
        actions = []
        if page < last:
            actions.append(tr("Next page"))
        if page:
            actions.append(tr("Previous page"))
        if confirm and page == last:
            actions.append(confirm)
        actions.append(tr("Back"))
        choice = screen.choose(
            title,
            actions,
            "\n".join(lines[page * size : (page + 1) * size]),
            section=tr("Results · {0}/{1}").format(page + 1, last + 1),
        )
        if choice is None or actions[choice] == tr("Back"):
            return
        if confirm and actions[choice] == confirm:
            return True
        page += 1 if actions[choice] == tr("Next page") else -1
