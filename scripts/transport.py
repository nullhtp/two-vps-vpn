"""OpenSSH transport. Keep binary bundles and their credentials off the command line."""

import io
import json
import os
import re
import select
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from i18n import tr
from ssh_channel import DEPLOY

ROOT = Path(sys._MEIPASS) if getattr(sys, "frozen", False) else Path(__file__).resolve().parents[1]


def network_failure(message):
    return any(
        word in message.lower()
        for word in (
            b"timed out",
            b"connection refused",
            b"no route to host",
            b"network is unreachable",
            b"connection reset",
            b"connection closed",
            b"could not resolve hostname",
        )
    )


class Host:
    def __init__(self, role, name, port, config, sock, batch):
        if not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_./@:\[\]-]*", name) or "/" in name:
            raise ValueError(tr("Enter an SSH alias or user@host address."))
        self.role, self.name = role, name
        self.jump_via = None
        self.port = port
        self.multiplex = os.name != "nt"
        self.ssh = [
            "ssh",
            "-T",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ConnectTimeout=12",
            "-o",
            "ServerAliveInterval=15",
        ]
        if self.multiplex:
            self.ssh += [
                "-o",
                "ControlMaster=auto",
                "-o",
                "ControlPersist=40",
                "-S",
                str(Path(sock) / role),
            ]
        if batch:
            self.ssh += ["-o", "BatchMode=yes"]
        if port:
            self.ssh += ["-p", str(port)]
        if config:
            self.ssh += ["-F", str(config)]

    def command(self, shell):
        return [
            *self.ssh,
            self.name,
            'if [ "$(id -u)" -eq 0 ]; then exec sh -c '
            + shlex.quote(shell)
            + "; else exec sudo -n sh -c "
            + shlex.quote(shell)
            + "; fi",
        ]

    def use_jump(self, via):
        if via.jump_via is self:
            raise RuntimeError(
                "Neither server has a direct connection. Check the network and SSH ports."
            )
        self.jump_via = via
        print(
            f"Direct SSH to {self.role} is unavailable. Connecting through {via.role}.", flush=True
        )
        if self.multiplex:
            jump = shlex.join([*via.ssh, "-W", "[%h]:%p", via.name])
            self.ssh.extend(["-o", "ProxyCommand=" + jump])
        else:
            user, at, host = via.name.rpartition("@")
            if ":" in host and not host.startswith("["):
                host = "[" + host + "]"
            target = user + at + host + (f":{via.port}" if via.port else "")
            self.ssh.extend(["-J", target])

    def execute(self, shell, data, retry_read=False, via=None):
        kw = {"input": data} if isinstance(data, bytes) else {"stdin": data}
        if retry_read:
            with tempfile.TemporaryFile() as errors:
                result = subprocess.run(
                    self.command(shell), stdout=subprocess.PIPE, stderr=errors, **kw
                )
                errors.seek(0)
                message = errors.read()
            if result.returncode == 255 and network_failure(message):
                if via:
                    self.use_jump(via)
                else:
                    time.sleep(2)
                result = subprocess.run(self.command(shell), stdout=subprocess.PIPE, **kw)
            elif message:
                sys.stderr.buffer.write(message)
        else:
            result = subprocess.run(self.command(shell), stdout=subprocess.PIPE, **kw)
        if result.returncode:
            raise RuntimeError(
                f"{self.role} ({self.name}): SSH exited with code {result.returncode}"
            )
        return result.stdout

    def read(self, script, *args, via=None, retry=True):
        cmd = "exec python3 - " + " ".join(shlex.quote(str(x)) for x in args)
        return json.loads(
            self.execute(cmd, (ROOT / "scripts" / script).read_bytes(), retry_read=retry, via=via)
        )

    def ingress_args(self, plan, protocol):
        if self.role == "A":
            return ("", plan["a4"], protocol, str(plan["a" + protocol]))
        return (plan["a6"], plan["b6"], protocol, str(plan["b" + protocol]))

    @contextmanager
    def observe_ingress(self, plan, protocol, observation=None):
        args = self.ingress_args(plan, protocol)
        cmd = "exec python3 - " + " ".join(shlex.quote(arg) for arg in args)
        with (ROOT / "scripts/ingress.py").open("rb") as source:
            proc = subprocess.Popen(
                self.command(cmd), stdin=source, stdout=subprocess.PIPE, bufsize=0
            )
        try:
            if (
                not select.select([proc.stdout], [], [], 15)[0]
                or proc.stdout.readline().strip() != b"READY"
            ):
                raise RuntimeError(tr("Server {0} could not start its packet check.").format(self.role))
            try:
                yield
            finally:
                matched = bool(
                    select.select([proc.stdout], [], [], 6)[0]
                    and proc.stdout.readline().strip() == b"MATCH"
                )
                if observation is not None:
                    observation[self.role] = matched
                elif not matched:
                    raise RuntimeError(
                        tr("Server {0} did not receive {1} on the VPN port.").format(self.role, protocol.upper())
                    )
                else:
                    print(
                        tr("Server {0} received {1} from {2} on {3}.").format(self.role, protocol.upper(), args[0], args[1]),
                        flush=True,
                    )
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=4)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
            proc.stdout.close()

    def rpc(self, action, d, files=(), peer=None):
        def add(buf, name, data):
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = 0o600
            buf.addfile(info, io.BytesIO(data))

        with tempfile.TemporaryFile() as tmp:
            with tarfile.open(fileobj=tmp, mode="w:gz", compresslevel=2) as tar:
                for src in [ROOT / "scripts/node.py", ROOT / "scripts/configs.py", *files]:
                    tar.add(src, arcname=src.name, recursive=False)
                add(
                    tar,
                    "request.json",
                    json.dumps({"action": action, "deployment": d, "peer": peer}).encode(),
                )
            tmp.seek(0)
            out = self.deploy_bundle(tmp)
        lines = [x for x in out.splitlines() if x.startswith(b"TVPN ")]
        if len(lines) != 1:
            raise RuntimeError(self.role + ": the installer did not return its result")
        return json.loads(lines[0][5:])

    def deploy_bundle(self, bundle):
        return self.execute(DEPLOY, bundle)

    def close(self):
        if not self.multiplex or not shutil.which(self.ssh[0]):
            return
        subprocess.run(
            [*self.ssh, "-O", "exit", self.name],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
