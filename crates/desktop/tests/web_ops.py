"""Exercise the localhost web API with two isolated SSH protocol fixtures."""
from http.cookiejar import CookieJar
from pathlib import Path
from urllib.request import build_opener, HTTPCookieProcessor, Request
from urllib.parse import urlsplit
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile

from online import image_fixture


def run(root, binary):
    bindir = root / "bin"
    bindir.mkdir()
    ssh = bindir / "ssh"
    shutil.copyfile(Path(__file__).with_name("gateway.py"), ssh)
    ssh.chmod(0o700)
    proc = subprocess.Popen(
        [binary, "web", "--no-open", "--state-dir", str(root / "state"), *image_fixture(root, binary)],
        stdout=subprocess.PIPE, text=True, env=dict(os.environ, PATH=str(bindir) + ":" + os.environ["PATH"]),
    )
    try:
        launch = proc.stdout.readline().strip()
        origin = "http://" + urlsplit(launch).netloc
        client = build_opener(HTTPCookieProcessor(CookieJar()))
        client.open(launch, timeout=10).close()
        headers = {"Origin": origin, "Content-Type": "application/json"}

        def request(path, body=None):
            data = None if body is None else json.dumps(body).encode()
            return client.open(Request(origin + "/api/" + path, data=data, headers=headers), timeout=15)

        def api(path, body=None):
            with request(path, body) as response:
                return json.load(response)

        def operation(path, body=None, error=False):
            key = api(path, body)["op_id"]
            with request("events/" + key) as events:
                for line in events:
                    if not line.startswith(b"data:"):
                        continue
                    event = json.loads(line[5:])
                    assert event["type"] != "auth_prompt", path
                    if event["type"] == "error" and error:
                        return
                    assert event["type"] != "error", (path, event.get("error"))
                    if event["type"] == "done":
                        assert not error, path
                        return event["data"]
            raise AssertionError(path)

        headers["X-VPN-Token"] = api("state")["csrf_token"]
        draft = dict(a={"address":"front"}, b={"address":"exit"}, sni="relay.example.org", enroll_key=True)
        operation("setup/preflight", draft)
        sessions = (bindir / "sessions").read_text()
        operation("setup/install", draft)
        assert sessions == (bindir / "sessions").read_text()
        requests = (bindir / "requests").read_text().splitlines()
        assert requests.count("front listeners") == requests.count("exit listeners") == 1
        assert json.loads((bindir / "front-plan.json").read_text())["sni"] == draft["sni"]
        assert api("state")["app_key_enrolled"]
        operation("setup/preflight", draft)
        before_reconnect = (bindir / "sessions").read_text().splitlines()
        (bindir / "disconnect-front").touch()
        operation("setup/install", draft)
        assert (bindir / "sessions").read_text().splitlines()[len(before_reconnect):] == ["front", "exit"]
        synced = operation("sync", {"silent": True})
        assert synced["versions"]["a"] == "2.2.0" and synced["tunnel"]["verified"]
        assert operation("alerts")["a"]["failures"] == 0
        enabled = operation("alerts", {"enabled":True,"webhook":"https://example.org/hook"})
        assert enabled["a"]["enabled"] and enabled["b"]["webhook"]
        operation("devices/batch", {"prefix":"Guest","count":2,"start":1})
        assert api("devices/next-start?prefix=Guest")["start"] == 3
        guests = [d for d in api("devices")["devices"] if not d["owner"]]
        with request("devices/batch-zip", {"ids":[d["id"] for d in guests]}) as response:
            with zipfile.ZipFile(io.BytesIO(response.read())) as archive:
                assert archive.testzip() is None and len(archive.namelist()) == 6
        # A key issued by a different controller can only be replaced after verifying its public key.
        registry = bindir / "A.json"
        peers = json.loads(registry.read_text())
        peers["Remote"] = dict(name="Remote",owner=False,public="other-controller",seen=100,rx_bytes=22,tx_bytes=0)
        registry.write_text(json.dumps(peers))
        operation("sync", {})
        remote = next(d for d in api("devices")["devices"] if d["name"] == "Remote")
        assert not remote["local_available"] and remote["rx_bytes"] == 22 and remote["tx_bytes"] == 0
        path = "devices/" + remote["id"]
        verified = operation(path + "/revoke/verify", {})
        confirm = dict(verified, group="direct", confirmed=True)
        operation(path + "/reissue", dict(confirm, public="stale"), error=True)
        assert json.loads(registry.read_text())["Remote"]["public"] == verified["public"]
        fresh = operation(path + "/reissue", confirm)
        assert fresh["public"] != verified["public"] and api(path + "/qr")["xray"]["link"].startswith("vless://")
        # A stale local profile and a different gateway key with the same name stay distinct.
        conflict = guests[0]["name"]
        peers = json.loads(registry.read_text())
        peers[conflict]["public"] = "different-controller-key"
        registry.write_text(json.dumps(peers))
        operation("sync", {})
        copies = [d for d in api("devices")["devices"] if d["name"] == conflict]
        assert len({d["id"] for d in copies}) == 2
        local = next(d for d in copies if d["local_available"])
        gateway = next(d for d in copies if d["gateway_known"])
        operation("devices/" + local["id"] + "/revoke/verify", {}, error=True)
        checked = operation("devices/" + gateway["id"] + "/revoke/verify", {})
        assert checked["public"] == peers[conflict]["public"]
        before = registry.read_bytes()
        operation("servers/update", {"confirmed":True})
        assert registry.read_bytes() == before
        operation("servers/rollback", {"confirmed":True})
        assert registry.read_bytes() == before
        assert "front down" in (bindir / "requests").read_text()
        api("shutdown", {})
    finally:
        proc.terminate()
        proc.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        run(Path(work), sys.argv[1])
