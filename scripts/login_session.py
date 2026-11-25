"""Keep one native OpenSSH login per VPS, including accounts that use a sudo password."""

import base64
from collections import deque
from contextlib import contextmanager
import getpass
import json
import os
import queue
import shlex
import shutil
import subprocess
import sys
import threading
import warnings

from transport import Host, ROOT, network_failure
from ssh_channel import ADMIN_PROMPT, RUN_SOURCE


def start_command():
    source = base64.b64encode((ROOT / "scripts/ssh_channel.py").read_bytes()).decode("ascii")
    return "exec python3 -u -c " + shlex.quote(RUN_SOURCE) + " " + source


class LoginSession(Host):
    def __init__(self, role, name, port, config, sock, batch):
        super().__init__(role, name, port, config, sock, batch)
        self.batch = batch
        self.ssh += ["-o", "StrictHostKeyChecking=" + ("yes" if batch else "ask")]
        self.proc = None
        self.errors = deque(maxlen=12)
        self.stderr_thread = None
        self.ready = False

    def _start(self):
        if not shutil.which("ssh"):
            raise ValueError(
                "Install OpenSSH Client on this computer, then reopen setup. In Windows, look under Optional features."
            )
        print(f"Connecting to server {self.role} ({self.name})…", flush=True)
        self.errors.clear()
        proc = subprocess.Popen(
            [*self.ssh, self.name, start_command()],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.proc = proc
        events = queue.Queue()

        def stderr():
            for raw in proc.stderr:
                text = raw.decode(errors="replace").rstrip()
                if text.endswith(ADMIN_PROMPT):
                    events.put("password")
                else:
                    self.errors.append(text)
                    if not self.ready:
                        print(text, file=sys.stderr, flush=True)

        def greeting():
            for raw in proc.stdout:
                if raw.strip() == b"TVPN SESSION READY":
                    events.put("ready")
                    return
            events.put("closed")

        self.stderr_thread = threading.Thread(target=stderr, daemon=True)
        self.stderr_thread.start()
        threading.Thread(target=greeting, daemon=True).start()
        supplied = False
        while True:
            event = events.get()
            if event == "ready":
                self.ready = True
                return True
            if event == "closed":
                proc.wait()
                self.stderr_thread.join()
                return False
            if self.batch or supplied:
                raise ValueError(
                    f"Server {self.role} needs a valid administrator password. Run the menu and check the login with your provider."
                )
            with warnings.catch_warnings():
                warnings.simplefilter("error", getpass.GetPassWarning)
                try:
                    password = getpass.getpass(
                        f"Administrator password for {self.name} (usually the login password): "
                    )
                except getpass.GetPassWarning:
                    raise ValueError(
                        "Open the menu in a local terminal that can hide your password."
                    ) from None
            try:
                proc.stdin.write(password.encode("utf-8") + b"\n")
                proc.stdin.flush()
            finally:
                del password
            supplied = True

    def connect(self, via=None):
        if self.proc is not None:
            if self.ready and self.proc.poll() is None:
                return
            self._close_process()
        if self._start():
            return
        message = "\n".join(self.errors).encode()
        if via and not self.jump_via and self.proc.returncode == 255 and network_failure(message):
            self._close_process()
            via.connect()
            self.use_jump(via)
            if self._start():
                return
            message = "\n".join(self.errors).encode()
        if b"host key" in message.lower() or b"host identification has changed" in message.lower():
            hint = (
                "Verify this server's SSH fingerprint in your provider's panel before continuing."
            )
        elif network_failure(message):
            hint = (
                "Check the IP and port in the provider's panel and make sure the server is online."
            )
        elif b"permission denied (publickey)" in message.lower():
            hint = "This server only accepts SSH keys. Ask the provider how to enable password login for this account, or use its existing SSH key."
        elif b"expired" in message.lower():
            hint = (
                "Use the provider's web console to change the expired password, then reopen setup."
            )
        elif b"python3" in message.lower() and b"not found" in message.lower():
            hint = "Ask your provider to install Python 3 on this server, then reopen setup."
        else:
            hint = "Check the login and password. The account needs administrator access (root or sudo) on Ubuntu."
        raise RuntimeError(f"Could not sign in to server {self.role}. {hint}")

    def request(self, task, args=(), payload=b""):
        self.connect()
        self.errors.clear()
        is_bytes = isinstance(payload, bytes)
        length = len(payload) if is_bytes else os.fstat(payload.fileno()).st_size - payload.tell()
        try:
            self.proc.stdin.write(json.dumps([task, args, length]).encode() + b"\n")
            if is_bytes:
                self.proc.stdin.write(payload)
            else:
                shutil.copyfileobj(payload, self.proc.stdin, length=1024 * 1024)
            self.proc.stdin.flush()
            response = self.proc.stdout.readline()
            if not response:
                raise EOFError
            code, value = json.loads(response)
            out = base64.b64decode(value, validate=True)
        except (EOFError, OSError, ValueError) as exc:
            self._close_process()
            raise RuntimeError(
                f"Lost the connection to server {self.role}. Check the network, then reopen setup to continue."
            ) from exc
        except KeyboardInterrupt:
            # A partial request or unread reply cannot be reused for cleanup or another mutation.
            self._close_process()
            raise
        if code:
            detail = "\n".join(list(self.errors)[-3:])
            raise RuntimeError(
                f"Server {self.role} could not finish this step (exit {code})."
                + ("\n" + detail if detail else "")
            )
        return out

    def read(self, script, *args, via=None, retry=True):
        self.connect(via)
        return json.loads(self.request("read", args, (ROOT / "scripts" / script).read_bytes()))

    def deploy_bundle(self, bundle):
        return self.request("deploy", payload=bundle)

    @contextmanager
    def observe_ingress(self, plan, protocol):
        args = (plan["a6"], plan["b6"], protocol, str(plan["b" + protocol]))

        def confirm():
            if self.request("match") != b"MATCH":
                raise RuntimeError(f"Server B did not receive {protocol.upper()} from A over IPv6.")
            print(f"Server B received {protocol.upper()} from {plan['a6']} over IPv6.", flush=True)

        try:
            if self.request("watch", args, (ROOT / "scripts/ingress.py").read_bytes()) != b"READY":
                raise RuntimeError("Server B could not start checking the connection from A.")
            try:
                yield
            except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
                try:
                    confirm()
                except (OSError, RuntimeError) as link_error:
                    raise RuntimeError(f"{exc}\n{link_error}") from exc
                raise
            else:
                confirm()
        finally:
            if self.proc and self.proc.poll() is None:
                self.request("stop")

    def _close_process(self):
        proc = self.proc
        if proc is None:
            return
        try:
            proc.stdin.close()
        except (OSError, ValueError):
            pass
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        self.stderr_thread.join(timeout=2)
        proc.stdout.close()
        proc.stderr.close()
        self.proc = None
        self.ready = False

    def close(self):
        self._close_process()
        super().close()
