"""Observe only IPv6 and port headers on B while a client connects through A."""

import ipaddress
import socket
import struct
import sys
import time

source, destination, kind, port = sys.argv[1:]
source = ipaddress.IPv6Address(source).packed
destination = ipaddress.IPv6Address(destination).packed
protocol = {"tcp": socket.IPPROTO_TCP, "udp": socket.IPPROTO_UDP}[kind]
port = int(port)
with socket.socket(socket.AF_PACKET, socket.SOCK_DGRAM, socket.htons(0x86DD)) as capture:
    print("READY", flush=True)
    deadline = time.monotonic() + 65
    while time.monotonic() < deadline:
        capture.settimeout(max(0.01, deadline - time.monotonic()))
        try:
            header = capture.recv(44)
        except socket.timeout:
            break
        if (
            len(header) == 44
            and header[6] == protocol
            and header[8:24] == source
            and header[24:40] == destination
            and struct.unpack("!H", header[42:44])[0] == port
        ):
            print("MATCH", flush=True)
            break
    else:
        sys.exit(1)
