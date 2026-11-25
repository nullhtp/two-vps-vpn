"""Observe packet headers during a client test; never collect a VPN payload."""

import ipaddress
import socket
import struct
import sys
import time

source, destination, kind, port = sys.argv[1:]
target = ipaddress.ip_address(destination)
source = ipaddress.ip_address(source).packed if source else None
proto = {"tcp": socket.IPPROTO_TCP, "udp": socket.IPPROTO_UDP}[kind]
ether_type = 0x86DD if target.version == 6 else 0x0800
with socket.socket(socket.AF_PACKET, socket.SOCK_DGRAM, socket.htons(ether_type)) as capture:
    print("READY", flush=True)
    deadline = time.monotonic() + 100
    while time.monotonic() < deadline:
        capture.settimeout(max(0.05, deadline - time.monotonic()))
        try:
            size = 44
            if target.version == 4:
                prefix = capture.recv(20, socket.MSG_PEEK)
                size = ((prefix[0] & 15) * 4 + 4) if len(prefix) == 20 else 20
            header = capture.recv(size)
        except socket.timeout:
            break
        if target.version == 6:
            if len(header) < 44 or header[6] != proto:
                continue
            start, src, dst = 40, header[8:24], header[24:40]
        else:
            if len(header) < 24 or header[9] != proto:
                continue
            start, src, dst = (header[0] & 15) * 4, header[12:16], header[16:20]
        if (source is None or src == source) and dst == target.packed and len(header) >= start + 4:
            if struct.unpack_from("!H", header, start + 2)[0] == int(port):
                print("MATCH", flush=True)
                break
