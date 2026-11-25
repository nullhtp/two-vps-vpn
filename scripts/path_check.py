"""Observe the reviewed IPv6 path from A, before changing either server."""

import errno
import json
import socket
import sys

source, target, port = sys.argv[1:]
with socket.socket(socket.AF_INET6, socket.SOCK_STREAM) as sock:
    sock.settimeout(4)
    sock.bind((source, 0))
    try:
        error = sock.connect_ex((target, int(port)))
    except TimeoutError:
        error = errno.ETIMEDOUT
print(
    json.dumps(
        {
            "path": {
                0: "open",
                errno.ECONNREFUSED: "refused",
                errno.ETIMEDOUT: "timeout",
                errno.EAGAIN: "timeout",
            }.get(error, "unreachable")
        }
    )
)
