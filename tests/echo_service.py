#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
import socket
import sys
import threading

port = int(sys.argv[1])
tcp = socket.socket()
tcp.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
tcp.bind(("127.0.0.1", port))
tcp.listen()
udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
udp.bind(("127.0.0.1", port))


def tcp_loop():
    while True:
        try:
            client, _ = tcp.accept()
            data = client.recv(4096)
            client.sendall(b"tcp:" + data)
            client.close()
        except OSError:
            return


def udp_loop():
    while True:
        try:
            data, peer = udp.recvfrom(65535)
            udp.sendto(b"udp:" + data, peer)
        except OSError:
            return


threading.Thread(target=tcp_loop, daemon=True).start()
threading.Thread(target=udp_loop, daemon=True).start()
threading.Event().wait()
