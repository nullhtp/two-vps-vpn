"""Authenticated portable backups. Only VPN Access host settings, profiles and keys travel."""

import base64
import errno
import hashlib
import json
import os
import re
import shutil
import stat
import tempfile
from pathlib import Path, PurePosixPath

from controller import local_lock, make_private_subdir, prepare_state
from guest_node import label
from i18n import tr
from runtime_deps import library

MAGIC = b"TVPN-BACKUP\x01"
LIMIT = 48 * 1024 * 1024
OWNER = {
    f"{role}-{name}" for role in "AB" for name in ("Xray.txt", "AWG31.conf", "AmneziaVPN.conf")
}


def allowed(name):
    if not isinstance(name, str) or not name or "\\" in name or len(name) > 240:
        return False
    p = name.split("/")
    if any(not part or part in (".", "..") or ":" in part or "\0" in part for part in p):
        return False
    if p == ["hosts.json"]:
        return True
    if len(p) == 2 and p[0] == "direct-entry":
        return bool(re.fullmatch(r"[0-9a-f]{24}\.json", p[1]))
    if len(p) == 3 and p[0] == "entry-keys":
        return bool(
            re.fullmatch(r"[0-9a-f]{18}", p[1]) and re.fullmatch(r"[0-9a-f]{64}\.json", p[2])
        )
    if len(p) == 3 and p[1] == "direct-profiles" and re.fullmatch(r"[0-9a-f]{18}", p[0]):
        return p[2] in (".vpn-entry-pair","A-Xray.txt","A-AWG31.conf","A-AmneziaVPN.conf")
    if p[0] == "owner-profiles":
        return len(p) == 2 and p[1] in OWNER
    if re.fullmatch(r"[0-9a-f]{18}", p[0]):
        return p[1:] == ["device.json"] or len(p) == 3 and p[1] == "profiles" and p[2] in OWNER
    if len(p) < 4 or p[0] != "access" or not re.fullmatch(r"[0-9a-f]{18}", p[1]):
        return False
    if p[2] == "keys":
        return len(p) == 4 and bool(re.fullmatch(r"[0-9a-f]{64}\.json", p[3]))
    if len(p) != 5 or p[2] != "profiles" or p[-1] != "VPN.conf":
        return False
    try:
        device = p[3]
        if device.startswith("_") and re.fullmatch(
            r"_(CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])", device, re.I
        ):
            device = device[1:]
        return label(device) == device
    except ValueError:
        return False


def safe_path(root, name):
    if not allowed(name):
        raise ValueError(tr("Unrecognized file in backup."))
    current = root
    parts = list(PurePosixPath(name).parts)
    if (
        os.name == "nt"
        and len(parts) == 5
        and parts[0] == "access"
        and re.fullmatch(r"CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9]", parts[3], re.I)
    ):
        parts[3] = "_" + parts[3]
    for part in parts:
        current = current / part
        try:
            st = current.lstat()
        except FileNotFoundError:
            continue
        if stat.S_ISLNK(st.st_mode) or getattr(st, "st_file_attributes", 0) & 0x400:
            raise ValueError(tr("A backup path contains a link."))
    return current


def host_data(data):
    fields = json.loads(data)
    allowed_keys = {"a", "b", "a_port", "b_port", "interactive_login"}
    if not isinstance(fields, dict) or not all(
        isinstance(fields.get(k), str)
        and re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.@:\[\]-]*", fields[k])
        for k in ("a", "b")
    ):
        raise ValueError(tr("Invalid saved SSH hosts."))
    for role in ("a_port", "b_port"):
        port = fields.get(role)
        if port is not None and (type(port) is not int or not 1 <= port <= 65535):
            raise ValueError(tr("Invalid saved SSH port."))
    return json.dumps(
        {k: v for k, v in fields.items() if k in allowed_keys}, sort_keys=True
    ).encode()


def cipher(root, password, header):
    library("Cryptodome", root)
    from Cryptodome.Cipher import AES
    from Cryptodome.Protocol.KDF import scrypt

    salt, nonce = header[len(MAGIC) : -12], header[-12:]
    key = scrypt(password.encode("utf-8"), salt, key_len=32, N=2**16, r=8, p=1)
    aes = AES.new(key, AES.MODE_GCM, nonce=nonce, mac_len=16)
    aes.update(header)
    return aes


def backup_data(name, data):
    if name == "hosts.json":
        return host_data(data)
    if name.startswith("direct-entry/"):
        from ipaddress import ip_address

        record = json.loads(data)
        if not re.fullmatch(r"[0-9a-f]{18}", record.get("pair", "")):
            raise ValueError(tr("Invalid direct entry identity."))
        out = {"pair": record["pair"], "primary": record.get("primary", True)}
        if type(out["primary"]) is not bool:
            raise ValueError(tr("Invalid profile selection."))
        for key in ("a4", "a6", "b4", "b6"):
            addr = ip_address(record[key])
            if addr.version != int(key[1]):
                raise ValueError(tr("Invalid direct entry address."))
            out[key] = str(addr)
        for key in ("site", "usertcp", "userudp"):
            port = record.get(key)
            if type(port) is not int or not 1 <= port <= 65535:
                raise ValueError(tr("Invalid direct entry port."))
            out[key] = port
        sni = record.get("sni", "")
        if not isinstance(sni, str) or not re.fullmatch(r"[A-Za-z0-9.-]{1,253}", sni):
            raise ValueError(tr("Invalid direct entry server name."))
        out["sni"] = sni
        return json.dumps(out, sort_keys=True).encode()
    return data


def gather(root, extra):
    files = {}
    for pattern in (
        "hosts.json",
        "*/device.json",
        "*/profiles/*",
        "owner-profiles/*",
        "direct-entry/*.json",
        "entry-keys/*/*.json",
        "*/direct-profiles/*",
        "access/*/keys/*.json",
        "access/*/profiles/*/VPN.conf",
    ):
        for path in root.glob(pattern):
            name = path.relative_to(root).as_posix()
            if allowed(name):
                files[name] = safe_path(root, name)
    for location in root.glob("*/owner-location.json"):
        pair = location.parent.name
        if not re.fullmatch(r"[0-9a-f]{18}", pair) or location.is_symlink():
            continue
        original = Path(json.loads(location.read_text(encoding="utf8")))
        for item in OWNER:
            path = original / item
            if path.is_file() and not path.is_symlink():
                files.setdefault(pair + "/profiles/" + item, path)
    for record_file in (root / "direct-entry").glob("*.json"):
        if record_file.is_symlink() or not allowed("direct-entry/" + record_file.name):
            continue
        raw = record_file.read_bytes()
        pair = json.loads(backup_data("direct-entry/" + record_file.name, raw))["pair"]
        folder = Path(json.loads(raw).get("folder") or root / pair / "direct-profiles")
        marker = folder / ".vpn-entry-pair"
        if marker.is_file() and not marker.is_symlink() and marker.read_text() == pair:
            for item in (".vpn-entry-pair", "A-Xray.txt", "A-AWG31.conf", "A-AmneziaVPN.conf"):
                source = folder / item
                if source.is_file() and not source.is_symlink():
                    files[pair+"/direct-profiles/"+item]=source
    if extra:
        extra = Path(extra).expanduser()
        selected = [x for x in sorted(OWNER) if (extra / x).is_file()]
        if not selected:
            raise ValueError(tr("The selected folder contains no owner profiles."))
        for item in selected:
            name = "owner-profiles/" + item
            path = extra / item
            if path.is_symlink() or (
                name in files and path.read_bytes() != files[name].read_bytes()
            ):
                raise ValueError(tr("Conflicting or linked owner profile."))
            files[name] = path
    if (
        not files
        or len(files) > 10000
        or sum(p.stat().st_size for p in files.values()) > LIMIT // 2
    ):
        raise ValueError(tr("The VPN state is empty or too large for this backup format."))
    result = {}
    for name, path in files.items():
        data = path.read_bytes()
        result[name] = base64.b64encode(backup_data(name,data)).decode(
            "ascii"
        )
    return result


def export_backup(root, path, password, extra=None):
    if len(password) < 10:
        raise ValueError(tr("Use a backup password of at least 10 characters."))
    prepare_state(root)
    with local_lock(root / ".lock"):
        finish_restore(root)
        files = gather(root, extra)
        salt, nonce = os.urandom(16), os.urandom(12)
        header = MAGIC + salt + nonce
        ciphertext, tag = cipher(root, password, header).encrypt_and_digest(
            json.dumps(files).encode()
        )
        path = Path(path).expanduser()
        with tempfile.TemporaryDirectory(dir=path.parent) as temp:
            stage = Path(temp) / "backup"
            with stage.open("xb") as f:
                if os.name != "nt":
                    os.fchmod(f.fileno(), 0o600)
                f.write(header + ciphertext + tag)
                f.flush()
                os.fsync(f.fileno())
            try:
                if os.name == "nt":
                    stage.rename(path)  # Windows rename refuses an existing destination.
                else:
                    os.link(stage, path)
            except OSError as exc:
                if exc.errno not in (errno.EPERM, errno.EOPNOTSUPP, errno.ENOSYS):
                    raise
                # exFAT volumes lack hard links. Reserve a fresh name before the atomic rename.
                with path.open("xb"):
                    pass
                try:
                    os.replace(stage, path)
                except OSError:
                    path.unlink(missing_ok=True)
                    raise
    return len(files)


def finish_restore(root):
    transaction = root / ".restore-pending"
    if not transaction.exists():
        return
    if transaction.is_symlink():
        raise ValueError(tr("Invalid restore transaction."))
    manifest = json.loads((transaction / "manifest").read_text(encoding="utf-8"))
    for name, digest in manifest.items():
        target = safe_path(root, name)
        if not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest):
            raise ValueError(tr("Invalid restore staging data."))
        data = (transaction / digest).read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(tr("Restore staging is damaged."))
        if target.exists() and target.read_bytes() != data:
            if backup_data(name,target.read_bytes()) != data:
                raise ValueError(
                    tr("Existing file differs: {0}. Restore to an empty state folder.").format(name)
                )
    for name, digest in manifest.items():
        target = safe_path(root, name)
        if not target.exists():
            make_private_subdir(target.parent)
            os.link(transaction / digest, target)
    complete = root / (".restore-done-" + os.urandom(8).hex())
    transaction.rename(complete)
    shutil.rmtree(complete)


def restore_backup(root, path, password):
    from binascii import Error as Base64Error

    path = Path(path).expanduser()
    if path.stat().st_size > LIMIT:
        raise ValueError(tr("This file exceeds the maximum backup size."))
    data = path.read_bytes()
    size = len(MAGIC) + 28
    if not data.startswith(MAGIC) or len(data) < size + 16:
        raise ValueError(tr("Choose a VPN Access encrypted backup."))
    prepare_state(root)
    with local_lock(root / ".lock"):
        finish_restore(root)
        aes = cipher(root, password, data[:size])
        try:
            plaintext = aes.decrypt_and_verify(data[size:-16], data[-16:])
        except ValueError:
            raise ValueError(tr("Incorrect password or damaged backup.")) from None
        files = json.loads(plaintext)
        if not isinstance(files, dict) or not 0 < len(files) <= 10000:
            raise ValueError(tr("Invalid backup file list."))
        with tempfile.TemporaryDirectory(dir=root) as temp:
            stage = Path(temp) / "new"
            make_private_subdir(stage)
            manifest, names = {}, set()
            for name, encoded in files.items():
                target = safe_path(root, name)
                canonical = target.relative_to(root).as_posix().casefold()
                if canonical in names:
                    raise ValueError(tr("Two backup paths have the same name."))
                names.add(canonical)
                try:
                    raw = base64.b64decode(encoded, validate=True)
                except (ValueError, TypeError, Base64Error):
                    raise ValueError(tr("Invalid backup content.")) from None
                raw = backup_data(name,raw)
                if target.exists():
                    stored = target.read_bytes()
                    if backup_data(name,stored) != raw:
                        raise ValueError(
                            tr("Existing file differs: {0}. Restore to an empty state folder.").format(name)
                        )
                digest = hashlib.sha256(raw).hexdigest()
                part = stage / digest
                if not part.exists():
                    with part.open("xb") as f:
                        if os.name != "nt":
                            os.fchmod(f.fileno(), 0o600)
                        f.write(raw)
                manifest[name] = digest
            (stage / "manifest").write_text(json.dumps(manifest), encoding="utf-8")
            stage.rename(root / ".restore-pending")
        finish_restore(root)
    return len(files)
