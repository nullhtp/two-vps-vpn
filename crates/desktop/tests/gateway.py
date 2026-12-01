#!/usr/bin/env python3
"""SSH session fixture for terminal tests. All state belongs to the test directory."""
import json
from pathlib import Path
import sys
import time

root = Path(__file__).parent
host = sys.argv[sys.argv.index("--") + 1].split("@")[-1]
role = "A" if host == "front" else "B"
db = root / (role + ".json")


def reply(operation, data):
    if operation in ("rpc", "init"):
        req = json.loads(data)
        action = req["operation"]
        peers = json.loads(db.read_text()) if db.exists() else {}
        if action == "devices":
            if (root / "devices-down").exists():
                raise ValueError("fixture unavailable")
            return {"devices": list(peers.values())}
        if action == "issue":
            name = req["name"]
            exists = name in peers
            if exists and peers[name]["public"] != req["public"]:
                raise ValueError("key changed")
            peers[name] = dict(name=name, public=req["public"], owner=name == "Owner", seen=0)
            db.write_text(json.dumps(peers))
            return dict(name=name, address="10.1.1.2", public="server", psk="fixture",
                        header="fixture", reopened=exists,
                        reality=dict(uuid="fixture", reality_public="fixture", sid="01", path="/"))
        if action == "revoke":
            if peers[req["name"]]["public"] != req["public"]:
                raise ValueError("key changed")
            del peers[req["name"]]
            db.write_text(json.dumps(peers))
            return {}
        if action == "status":
            if role == "B" and (root / "status-down").exists():
                raise ValueError("fixture unavailable")
            now = int(time.time())
            return dict(role=role, time=now, last_handshake=now, healthy=True)
        if action == "initialize":
            return dict(public="fixture", psk="fixture", header="fixture")
        if action == "link":
            return {}
        if action == "route":
            return {"addresses": [{"ip": "192.0.2.1", "exit": "A"}]}
    elif operation == "stored-plan":
        return None
    elif operation == "route4":
        return [{"src": "192.0.2.10" if role == "A" else "192.0.2.20"}]
    elif operation == "route6":
        return [{"src": "2001:db8::10" if role == "A" else "2001:db8::20"}]
    elif operation in ("tun", "listeners", "install-docker", "stage", "relay", "manifest", "validate", "up"):
        return b""
    elif operation == "arch":
        return b"x86_64"
    elif operation == "machine":
        return host.encode()
    elif operation == "image-present":
        return b"sha256:" + b"1" * 64
    raise AssertionError(operation)


def main():
    if (root / "ssh-down").exists():
        return 1
    print("VPN-ACCESS/2 READY", flush=True)
    stream = sys.stdin.buffer
    while line := stream.readline():
        op, size = line.decode().split()
        data = stream.read(int(size))
        with (root / "requests").open("a") as log:
            detail = json.loads(data)["operation"] if op in ("rpc", "init") else op
            print(host, detail, file=log)
        try:
            result = reply(op, data)
            output = result if isinstance(result, bytes) else json.dumps(result).encode()
            code = 0
        except ValueError:
            code, output = 1, b""
        sys.stdout.buffer.write(f"{code} {len(output)}\n".encode() + output)
        sys.stdout.buffer.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main())
