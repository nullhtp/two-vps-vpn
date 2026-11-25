"""Serve this installer on the stdin/stdout of one authenticated SSH session on Ubuntu."""

import base64
import json
import os
import select
import subprocess
import sys
import tempfile


RUN_SOURCE = "import base64,sys;exec(base64.b64decode(sys.argv[1]))"
ADMIN_PROMPT = "TVPN ADMIN PASSWORD"
DEPLOY = (
    "set -eu; umask 077; d=$(mktemp -d /var/tmp/two-vps.XXXXXXXX); "
    'trap \'rm -rf -- "$d"\' EXIT; tar -xzf - -C "$d"; python3 "$d/node.py"'
)


def stop(watcher):
    if watcher is not None:
        watcher.kill()
        watcher.wait()
        watcher.stdout.close()


def line(process, timeout):
    return (
        process.stdout.readline().strip()
        if select.select([process.stdout], [], [], timeout)[0]
        else b""
    )


def serve():
    source = sys.stdin.buffer
    print("TVPN SESSION READY", flush=True)
    watcher = None
    try:
        for header in source:
            task, args, length = json.loads(header)
            with tempfile.TemporaryFile() as payload:
                while length > 0:
                    part = source.read(min(length, 1024 * 1024))
                    if not part:
                        return
                    payload.write(part)
                    length -= len(part)
                payload.seek(0)
                code, out = 0, b""
                if task in ("read", "deploy"):
                    command = ["python3", "-", *args] if task == "read" else ["sh", "-c", DEPLOY]
                    run = subprocess.run(command, stdin=payload, stdout=subprocess.PIPE)
                    code, out = run.returncode, run.stdout
                elif task == "entry":
                    run = subprocess.run(["python3","/opt/two-vps-entry/entry_node.py"],stdin=payload,stdout=subprocess.PIPE)
                    code, out = run.returncode, run.stdout
                elif task == "watch":
                    stop(watcher)
                    watcher = subprocess.Popen(
                        ["python3", "-", *args], stdin=payload, stdout=subprocess.PIPE
                    )
                    out = line(watcher, 15)
                elif task == "match" and watcher:
                    out = line(watcher, 6)
                elif task == "stop":
                    stop(watcher)
                    watcher = None
                else:
                    raise ValueError("Unknown installer request")
                print(json.dumps([code, base64.b64encode(out).decode("ascii")]), flush=True)
    finally:
        stop(watcher)


if __name__ == "__main__":
    if os.geteuid() != 0:
        # The distinct stderr prompt is emitted only if sudo needs the login password.
        os.execvp(
            "sudo",
            [
                "sudo",
                "-S",
                "-p",
                ADMIN_PROMPT + "\n",
                "--",
                sys.executable,
                "-u",
                "-c",
                RUN_SOURCE,
                sys.argv[1],
            ],
        )
    serve()
