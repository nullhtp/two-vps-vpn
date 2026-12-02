"""Drive the installed desktop flow against two isolated SSH protocol fixtures."""
import hashlib
import io
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

from terminal import DOWN, END, ENTER, ESC, UP, launch

HOME = b"\x1b[H"
TAB = b"\t"


def go(t, keys, screen):
    t.send(keys)
    t.screen(screen)


def choose(t, index, screen):
    go(t, HOME + DOWN * index + ENTER, screen)


def image_fixture(root, executable):
    tag = subprocess.check_output([executable, "--app-version"], text=True).split()[-1]
    manifest = [{"RepoTags": ["vpn-access-node:" + tag], "Config": "1" * 64 + ".json"}]
    data = json.dumps(manifest).encode()
    image = root / "node.tar.gz"
    with tarfile.open(image, "w:gz") as archive:
        entry = tarfile.TarInfo("manifest.json")
        entry.size = len(data)
        archive.addfile(entry, io.BytesIO(data))
    return ["--image", str(image), "--image-sha256", hashlib.sha256(image.read_bytes()).hexdigest()]


def setup(binary, root, extra, pending):
    probe = root / "bin"
    state = root / ("pending" if pending else "state")
    if pending:
        (probe / "status-down").touch()
    with launch(binary, root, extra + ["--a", "root@front", "--b", "root@exit"], state) as t:
        t.screen("Restore")
        go(t, ENTER, "Entrance")
        choose(t, 4, "installation")
        choose(t, 1, "IPv6")
        choose(t, 2, "Entrance")
        choose(t, 2, "exit")
        go(t, b"\x15revised" + ENTER, "revised")
        choose(t, 4, "revised")
        requests = (probe / "requests").read_text()
        assert "revised route4" in requests
        if not pending:
            assert "install-docker" not in requests
        choose(t, 0, "unconfirmed" if pending else "verified")
        if pending:
            (probe / "status-down").unlink()
            choose(t, 1, "verified")
            go(t, ESC, "installed")
            choose(t, 3, "Devices")
        else:
            go(t, ENTER, "name")
            go(t, b"Nearby" + ENTER, "QR")
            # Delayed recipient: the default result action opens the saved folder.
            choose(t, 1, "Destination")
            go(t, ENTER, "folder")
            assert (root / "out" / "Nearby.conf").is_file()
            go(t, ESC, "QR")
            t.send(HOME + ENTER)
            t.expect("Enter or Esc")
            t.send(ESC)
            t.screen("Nearby")
            t.expect("Check")
            go(t, ESC, "Devices")
        t.send(ESC)
    assert "revised install-docker" in (probe / "requests").read_text()
    assert "exit install-docker" not in (probe / "requests").read_text()
    if not pending:
        assert json.loads((state / "hosts.json").read_text())["b"] == "root@revised"


def device(t, name):
    go(t, TAB + HOME + ENTER, "name")
    go(t, name.encode() + ENTER, "QR")


def qr_results(binary, root):
    probe = root / "bin"
    for name in ("Observed", "Pending", "Unavailable"):
        with launch(binary, root) as t:
            t.screen("Devices")
            device(t, name)
            peers = json.loads((probe / "A.json").read_text())
            if name == "Observed":
                peers[name]["seen"] = int(time.time()) - 3600
                (probe / "A.json").write_text(json.dumps(peers))
            elif name == "Unavailable":
                (probe / "devices-down").touch()
            t.send(ENTER)
            outcome = {"Observed": "recorded", "Pending": "confirmed", "Unavailable": "Could"}
            t.screen(outcome[name], timeout=45)
            go(t, ESC, name)
            if name == "Observed":
                t.expect("ago")
            go(t, ESC, "Devices")
            t.send(ESC)
    (probe / "devices-down").unlink()


def revoke(binary, root):
    probe = root / "bin"
    db = probe / "A.json"
    initial = json.loads(db.read_text())["Nearby"]["public"]
    def more(t):
        choose(t, 3, "Revoke")
        t.send(DOWN + ENTER)
    with launch(binary, root) as t:
        t.screen("Devices")
        go(t, TAB + HOME + ENTER, "name")
        go(t, b"Nearby" + ENTER, "existing")
        go(t, ENTER, "QR")
        more(t)
        t.screen("Cancel")
        go(t, ENTER, "QR")
        assert json.loads(db.read_text())["Nearby"]["public"] == initial
        (probe / "ssh-down").touch()
        more(t)
        t.screen("failed")
        (probe / "ssh-down").unlink()
        go(t, ESC, "QR")
        more(t)
        t.screen("Cancel")
        replacement = json.loads(db.read_text())
        replacement["Nearby"]["public"] = "replacement"
        db.write_text(json.dumps(replacement))
        go(t, DOWN + ENTER, "could")
        assert json.loads(db.read_text())["Nearby"]["public"] == "replacement"
        go(t, ESC, "QR")
        replacement["Nearby"]["public"] = initial
        db.write_text(json.dumps(replacement))
        more(t)
        t.screen("Cancel")
        go(t, DOWN + ENTER, "revoked")
        go(t, ESC, "Devices")
        t.send(ESC)
    assert "Nearby" not in json.loads(db.read_text())


def batch(binary, root):
    folder = root / "out"
    conflict = folder / "Family-02.conf"
    conflict.write_text("existing different file")
    with launch(binary, root, ["--output-dir", str(folder)]) as t:
        t.screen("Devices")
        go(t, TAB + HOME + DOWN * 3 + ENTER, "prefix")
        go(t, b"Family" + ENTER, "Number")
        go(t, b"2" + ENTER, "Continue")
        go(t, ENTER, "Destination")
        go(t, ENTER, "interrupted")
        first = (folder / "Family-01.conf").read_bytes()
        peers = json.loads((root / "bin/A.json").read_text())
        conflict.unlink()
        go(t, ENTER, "folder")
        assert (folder / "Family-01.conf").read_bytes() == first
        assert conflict.is_file()
        assert json.loads((root / "bin/A.json").read_text()) == peers
        go(t, ESC, "Devices")
        t.send(ESC)


def servers(binary, root):
    with launch(binary, root, ["--output-dir", str(root / "out")]) as t:
        t.screen("Devices")
        go(t, ENTER, "Export")
        go(t, ENTER, "Destination")
        go(t, ENTER, "folder")
        go(t, ESC, "Export")
        assert (root / "out/direct/A-AmneziaVPN.conf").is_file()
        go(t, ESC, "Devices")
        go(t, TAB + HOME + DOWN * 4 + ENTER, "Servers")
        choose(t, 0, "verified")
        (root / "bin/status-down").touch()
        choose(t, 1, "unconfirmed")
        t.expect("Last")
        choose(t, 2, "unknown")
        (root / "bin/status-down").unlink()
        go(t, ESC, "Details")
        go(t, ESC, "Servers")
        choose(t, 1, "Website")
        go(t, b"example.org" + ENTER, "Russia")
        go(t, ESC, "Servers")
        choose(t, 3, "Entrance")
        go(t, ESC, "Servers")
        choose(t, 2, "group")
        choose(t, 1, "Devices")
        go(t, ENTER, "Export")
        go(t, ESC, "Devices")
        # Only the owner exists in the newly selected group.
        go(t, DOWN + ENTER, "Export")
        go(t, ESC, "Devices")
        t.send(ESC)


def russian_access(binary, root):
    language = root / "state/language.json"
    language.write_text(json.dumps("ru"))
    with launch(binary, root, ["--output-dir", str(root / "out")]) as t:
        t.screen("Устройства")
        go(t, ENTER, "владельца")
        go(t, ENTER, "сохранить")
        go(t, ENTER, "папку")
        go(t, ESC, "владельца")
        go(t, ESC, "Устройства")
        go(t, TAB + HOME + ENTER, "Имя")
        go(t, "Телефон".encode() + ENTER, "QR")
        choose(t, 1, "сохранить")
        go(t, ENTER, "папку")
        go(t, ESC, "QR")
        assert (root / "out/Телефон.amnezia-ru.txt").is_file()
        choose(t, 3, "Отозвать")
        go(t, DOWN + ENTER, "Отмена")
        go(t, DOWN + ENTER, "отозван")
        go(t, ESC, "Устройства")
        t.send(ESC)
    language.write_text(json.dumps("en"))


def run(executable):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        probe = root / "bin"
        probe.mkdir()
        shutil.copy2(Path(__file__).with_name("gateway.py"), probe / "ssh")
        (probe / "ssh").chmod(0o700)
        for name in ("open", "xdg-open"):
            (probe / name).write_text('#!/bin/sh\ntest -e "$1"\n')
            (probe / name).chmod(0o700)
        launcher = root / "vpn"
        shutil.copy2(Path(__file__).resolve().parents[3] / "vpn", launcher)
        (root / "VPNAccess").symlink_to(executable)
        binary = str(launcher)
        extra = image_fixture(root, executable) + ["--output-dir", str(root / "out")]
        setup(binary, root, extra, pending=False)
        qr_results(binary, root)
        revoke(binary, root)
        batch(binary, root)
        russian_access(binary, root)
        servers(binary, root)
        # A second first-time installation has its own pair and owner keys.
        for role in ("A", "B"):
            (probe / (role + ".json")).unlink()
        for plan in probe.glob("*-plan.json"):
            plan.unlink()
        setup(binary, root, extra, pending=True)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
