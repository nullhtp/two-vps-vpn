"""Terminal forms with shared focus, editing, mouse hit-testing and draft retention."""

from getpass import getpass

from i18n import tr
from terminal_events import LIMIT, Mouse, Paste
from terminal_ui import Menu, interactive


class FieldError(ValueError):
    def __init__(self, field, message):
        super().__init__(message)
        self.field = field


def plain_value(screen, title, old, secret, multiple):
    prompt = getpass if secret else input

    def submitted(label):
        while True:
            value = prompt(label)
            if not secret and value == ":find" and screen.finder and not screen.finding:
                screen.finder()
            else:
                return value

    if multiple:
        screen.note(tr("Paste the lines. Enter a single dot to finish, or :back to return."))
        lines = []
        while True:
            value = submitted("  > ")
            if value == ":back":
                return None
            if value == ".":
                return "\n".join(lines)
            lines.append(value)
            if sum(map(len, lines)) > LIMIT:
                raise ValueError(tr("Input exceeds 64 KB."))
    text = submitted("  " + title + (f" [{old}]" if old and not secret else "") + " > ")
    return None if text == ":back" else text or old


@interactive
def form(
    screen,
    title,
    fields,
    values,
    *,
    section="Devices",
    description="",
    submit="Continue",
    extra=(),
    validate=None,
    initial=0,
    secret=False,
    multiline=False,
    on_paste=None,
):
    """Edit the caller's draft in place; validation can focus a specific field."""
    section, submit = tr(section), tr(submit)
    names = list(fields)
    masked = set(names) if secret is True else set(secret or ())
    count = len(names)
    focus = min(initial, count - 1)
    caret, replace, error = len(values.get(names[focus], "")), True, ""
    total = count + len(extra) + 2

    def move(new):
        nonlocal focus, caret, replace
        focus = new % total
        caret = len(values.get(names[focus], "")) if focus < count else 0
        replace = True

    while True:
        if not screen.ansi and count == 1 and not extra:
            screen.heading(title, section)
            if description:
                screen.note(description)
            result = plain_value(
                screen,
                fields[names[0]],
                values.get(names[0], ""),
                names[0] in masked,
                multiline,
            )
            if result is None:
                return False
            values[names[0]] = result
            return True
        cols, _ = screen.dimensions()
        items = []
        for i, name in enumerate(names):
            value = values.get(name, "")
            if name in masked:
                display = tr("Text entered") if value else ""
            elif multiline:
                display = value.splitlines()[-1] if value.splitlines() else ""
            else:
                display = value
            if screen.ansi and i == focus and name not in masked and not multiline:
                start = max(0, caret - max(5, cols - len(fields[name]) - 15))
                display = ("…" if start else "") + value[start:caret] + "▏" + value[caret:]
            items.append(fields[name] + "   " + (display or "—"))
        items.extend(action for action, _ in extra)
        items += [submit, tr("Back")]
        if not screen.ansi:
            selected = screen.choose(
                title,
                items,
                (error + "\n" if error else "") + description,
                initial=focus,
                section=section,
            )
            if selected is None:
                return False
            move(selected)
            if focus < count:
                value = plain_value(
                    screen,
                    fields[names[focus]],
                    values.get(names[focus], ""),
                    names[focus] in masked,
                    multiline,
                )
                if value is not None:
                    values[names[focus]] = value
                continue
            key = "\r"
        else:
            help_text = tr("Type to replace the selected value · ←/→ edit")
            if multiline:
                help_text = tr("Paste or type lines · Ctrl+D to apply · Tab for actions · Esc Back")
            desc = "\n".join(part for part in (error, description, help_text) if part)
            menu = Menu(title, items, desc, section, "", False, tr("Back"), (), {}, "field")
            lines, _ = screen.menu_frame(menu, list(range(total)), focus, "", False)
            screen.draw(lines)
            key = screen.key()
            if isinstance(key, Mouse):
                if key.action != "click":
                    move(focus + (-1 if key.action == "wheelup" else 1))
                    continue
                if key.y not in screen.hits:
                    continue
                move(screen.hits[key.y])
                if focus < count:
                    continue
                key = "\r"
            if key == "\x1b":
                return False
            if key in ("\t", "down", "backtab", "up"):
                move(focus + (1 if key in ("\t", "down") else -1))
                continue
        if key == "\x04" and multiline:
            move(total - 2)
            key = "\r"
        if key in ("\r", "\n") and (focus >= count or not multiline):
            if focus == total - 1:
                return False
            if count <= focus < total - 2:
                try:
                    extra[focus - count][1]()
                    error = ""
                except ValueError as exc:
                    error = tr(str(exc))
                continue
            if focus < count - 1:
                move(focus + 1)
                continue
            try:
                if validate:
                    validate()
                return True
            except FieldError as exc:
                error = tr(str(exc))
                move(names.index(exc.field))
                continue
        if focus >= count:
            continue
        field = names[focus]
        value = values.get(field, "")
        if key in ("left", "right", "home", "end"):
            caret = {
                "left": max(0, caret - 1),
                "right": min(len(value), caret + 1),
                "home": 0,
                "end": len(value),
            }[key]
            replace = False
        elif key in ("\b", "\x7f", "delete", "\x15"):
            if replace or key == "\x15":
                value, caret = "", 0
            elif key == "delete":
                value = value[:caret] + value[caret + 1 :]
            elif caret:
                value = value[: caret - 1] + value[caret:]
                caret -= 1
            values[field], replace = value, False
        else:
            if isinstance(key, Paste):
                if on_paste:
                    try:
                        if on_paste(field, key.value):
                            move(focus)
                            error = ""
                            continue
                    except ValueError as exc:
                        error = tr(str(exc))
                        continue
                raw = key.value.replace("\r\n", "\n").replace("\r", "\n")
                raw = "".join(ch for ch in raw if ch.isprintable() or multiline and ch in "\n\t")
            elif multiline and key in ("\r", "\n"):
                raw = "\n"
            elif len(key) == 1 and key.isprintable():
                raw = key
            else:
                continue
            if replace:
                value, caret = "", 0
            if len(value) + len(raw) > LIMIT:
                error = tr("Input exceeds 64 KB.")
                continue
            values[field] = value[:caret] + raw + value[caret:]
            caret += len(raw)
            replace, error = False, ""


def ask(screen, title, default="", *, secret=False, multiline=False, description=""):
    values = {"text": default} if secret else screen.drafts.setdefault(title, {"text": default})
    if form(
        screen,
        title,
        {"text": tr("Text") if multiline else tr("Value")},
        values,
        secret=secret,
        multiline=multiline,
        description=description,
        submit=tr("Apply") if multiline else tr("Continue"),
    ):
        if not secret:
            screen.drafts.pop(title, None)
        return values["text"]
    return None
