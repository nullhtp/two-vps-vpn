"""Extract only connection fields from a provider panel, then let the operator review them."""

import ipaddress
import re
import shlex
from urllib.parse import urlsplit

from controller import read_clipboard
from forms import FieldError, form
from i18n import tr

USER = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}")
ADDRESS = re.compile(r"(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?")
LABELS = {
    "ip": r"(?:(?:server )?ipv4(?:[- ]?(?:address|адрес))?|ip(?:v4)?[- ]?(?:address|адрес)(?: сервера)?|server (?:ip(?: address)?|address)|ip|host(?:name)?|адрес сервера|хост)",
    "login": r"(?:ssh[ -]?)?(?:user(?:name)?|login|account|логин|пользователь|имя пользователя)",
    "port": r"(?:(?:ssh[ -]?)?(?:port|порт)(?:[ -]?ssh)?)",
}


def endpoint(text):
    address, colon, port = text.strip().partition(":")
    try:
        ip = str(ipaddress.IPv4Address(address))
    except ValueError:
        raise ValueError(tr("Enter the four-part IPv4 address from the provider's panel.")) from None
    if colon and (not re.fullmatch(r"[0-9]{1,5}", port) or not 1 <= int(port) <= 65535):
        raise ValueError(tr("The SSH port must be a number between 1 and 65535."))
    return ip, int(port) if colon else 22


def parse_details(raw):
    found = {}

    def add(key, value):
        if key == "ip":
            ip, port = endpoint(value)
            if ":" in value:
                add("port", str(port))
            value = ip
        elif key == "login" and not USER.fullmatch(value):
            raise ValueError(tr("The pasted SSH login is invalid. Enter it in the Login field."))
        elif key == "port":
            if not re.fullmatch(r"[0-9]{1,5}", value) or not 1 <= int(value) <= 65535:
                raise ValueError(tr("Enter an SSH port between 1 and 65535."))
            value = str(int(value))
        if key in found and found[key] != value:
            raise ValueError(
                tr("The block contains multiple values for one field. Paste details for one server.")
            )
        found[key] = value

    pending = None
    for line in raw.splitlines():
        line = line.strip()
        if not line:
            continue
        if pending == "ignore":
            pending = None
            continue
        credential = re.match(
            r"(?i)^(?:ssh[ -]?)?(?:password|passphrase|пароль|secret|private key|token)\b(.*)$",
            line,
        )
        if credential:
            pending = None if credential[1].strip(" :=\t") else "ignore"
            continue
        line = re.sub(r"(?i)^SSH(?: command)?\s*[:=](?!//)\s*", "", line)
        if re.match(r"(?i)^ssh\s+(?!port\b|порт\b|login\b|user(?:name)?\s*[:=]|логин\b)", line):
            pending = None
            try:
                args = shlex.split(line)[1:]
            except ValueError:
                raise ValueError(
                    tr("The SSH example could not be read. Enter the three fields below.")
                ) from None
            destination_found = False
            while args:
                arg = args.pop(0)
                if arg in ("-p", "-l") and args:
                    add("port" if arg == "-p" else "login", args.pop(0))
                elif re.fullmatch(r"-p[0-9]{1,5}", arg):
                    add("port", arg[2:])
                elif arg in ("-i", "-o", "-F", "-J") and args:
                    args.pop(0)
                elif not arg.startswith("-"):
                    account, sep, host = arg.rpartition("@")
                    if destination_found or not ADDRESS.fullmatch(host):
                        break
                    destination_found = True
                    add("ip", host)
                    if sep:
                        add("login", account)
            continue
        if line.startswith("ssh://"):
            try:
                parsed = urlsplit(line)
                port = parsed.port
            except ValueError:
                raise ValueError(tr("Check the address and port in the pasted SSH URL.")) from None
            if parsed.hostname:
                add("ip", parsed.hostname)
            if parsed.username:
                add("login", parsed.username)
            if port is not None:
                add("port", str(port))
            continue
        match = next(
            (
                (k, m)
                for k, pat in LABELS.items()
                if (m := re.fullmatch(pat + r"(?:\s*[:=]\s*|\s+)?(.*?)", line, re.I))
                and re.match(pat + r"(?:\s*[:=]|\s|$)", line, re.I)
            ),
            None,
        )
        if match:
            key, m = match
            value = m[1].strip()
            pending = None if value else key
            if value:
                add(key, value)
        elif pending:
            add(pending, line)
            pending = None
        elif ADDRESS.fullmatch(line):
            add("ip", line)
        elif "@" in line and ADDRESS.fullmatch(line.rpartition("@")[2]):
            user, _, host = line.rpartition("@")
            add("login", user)
            add("ip", host)
    if not found:
        raise ValueError(tr("No IPv4 address, SSH login or SSH port was recognized."))
    return found


def edit_servers(screen, saved):
    fields, initial = {}, {}
    for role, label in (("a", tr("A in Russia")), ("b", tr("B outside Russia"))):
        user, _, address = saved.get(role, "").rpartition("@")
        initial.update(
            {
                role + "ip": address,
                role + "login": user or "root",
                role + "port": str(saved.get(role + "_port") or 22),
            }
        )
        fields.update(
            {
                role + "ip": label + tr(" · IPv4"),
                role + "login": role.upper() + tr(" · Login"),
                role + "port": role.upper() + tr(" · SSH port"),
            }
        )
    values = saved.setdefault("_setup_fields", initial)
    connection = {}

    def apply(role, raw):
        parsed = parse_details(raw)
        values.update({role + k: v for k, v in parsed.items()})

    def paste(role):
        raw = read_clipboard()
        if not raw or not raw.strip():
            raw = screen.ask(
                tr("Paste server ") + role.upper() + tr(" details"),
                secret=True,
                multiline=True,
                description=tr("Paste one hosting-panel block. Only IPv4, login and SSH port are kept."),
            )
        if raw:
            apply(role, raw)

    def validate():
        for role in ("a", "b"):
            try:
                ip, embedded = endpoint(values[role + "ip"])
            except ValueError as exc:
                raise FieldError(role + "ip", str(exc)) from None
            login, port = values[role + "login"].strip(), values[role + "port"].strip()
            if not USER.fullmatch(login):
                raise FieldError(
                    role + "login",
                    tr("Enter the SSH login from your provider, for example root or ubuntu."),
                )
            if not re.fullmatch(r"[0-9]{1,5}", port) or not 1 <= int(port) <= 65535:
                raise FieldError(role + "port", tr("Enter the SSH port (1–65535)."))
            if ":" in values[role + "ip"]:
                if int(port) not in (22, embedded):
                    raise FieldError(
                        role + "port",
                        tr("The IPv4 field and SSH port field contain different ports."),
                    )
                port = str(embedded)
            if role == "b" and ip == connection["a_v4"]:
                raise FieldError(
                    "bip",
                    tr("Enter the other server's IP. The two servers need different addresses."),
                )
            connection.update({role: login + "@" + ip, role + "_port": int(port)})
            if role == "a":
                connection["a_v4"] = ip
            values[role + "ip"], values[role + "port"] = ip, port

    def pasted(field, raw):
        if (
            any(ch.isspace() for ch in raw.strip())
            or any(ch in raw for ch in "\n\r@=")
            or (":" in raw and not ADDRESS.fullmatch(raw.strip()))
        ):
            apply(field[0], raw)
            return True
        return False

    if form(
        screen,
        tr("Your two servers"),
        fields,
        values,
        section=tr("Server setup · 1 of 4"),
        description=tr(
            "Type the details, or paste a hosting-panel block into a field for A or B. Passwords are entered at sign-in."
        ),
        extra=[
            (tr("Paste A details from clipboard"), lambda: paste("a")),
            (tr("Paste B details from clipboard"), lambda: paste("b")),
        ],
        submit=tr("Sign in to these servers"),
        validate=validate,
        on_paste=pasted,
    ):
        saved.update(connection)
        return connection
    return None
