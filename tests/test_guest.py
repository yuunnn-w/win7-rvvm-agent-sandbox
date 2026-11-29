#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PORT = 18773


def receive_exact(stream, size):
    result = bytearray()
    while len(result) < size:
        chunk = stream.recv(size - len(result))
        if not chunk:
            raise EOFError
        result.extend(chunk)
    return bytes(result)


def receive_json(stream):
    size = struct.unpack("!I", receive_exact(stream, 4))[0]
    return json.loads(receive_exact(stream, size))


def send_json(stream, value):
    data = json.dumps(value, separators=(",", ":")).encode()
    stream.sendall(struct.pack("!I", len(data)) + data)


def call(stream, request):
    send_json(stream, request)
    response = receive_json(stream)
    if not response.get("ok"):
        raise AssertionError(response)
    return response


def connect():
    stream = socket.create_connection(("127.0.0.1", PORT), timeout=5)
    stream.settimeout(10)
    return stream


ECHO_PROGRAM = r"""
import socket, sys, threading
port = int(sys.argv[1])
tcp = socket.socket()
tcp.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
tcp.bind(('127.0.0.1', port))
tcp.listen()
udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
udp.bind(('127.0.0.1', port))
def tcp_loop():
    while True:
        try:
            client, _ = tcp.accept()
            data = client.recv(4096)
            client.sendall(b'tcp:' + data)
            client.close()
        except OSError:
            return
def udp_loop():
    while True:
        try:
            data, peer = udp.recvfrom(65535)
            udp.sendto(b'udp:' + data, peer)
        except OSError:
            return
threading.Thread(target=tcp_loop, daemon=True).start()
threading.Thread(target=udp_loop, daemon=True).start()
threading.Event().wait()
"""


# agent-control enumerates sockets and boot identity from procfs, so the host has
# to provide it; this mirrors the Linux guest, not a portable test harness.
PROCFS_INPUTS = ("/proc/net/tcp", "/proc/net/udp", "/proc/sys/kernel/random/boot_id")


@unittest.skipUnless(
    all(os.path.exists(path) for path in PROCFS_INPUTS),
    "guest/agent-control needs Linux procfs; run this test on Linux or in CI",
)
class GuestIntegration(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="agent-guest-test-")
        environment = os.environ.copy()
        environment["AGENT_CONTROL_WORKDIR"] = self.temporary.name
        # The shutdown command is stubbed so a control-plane test cannot power off the host
        # that runs it; test_control_poweroff... asserts on the marker the stub writes.
        environment["AGENT_CONTROL_POWEROFF"] = (
            f'printf requested > "{self.temporary.name}/poweroff-requested"'
        )
        self.process = subprocess.Popen(
            [sys.executable, str(ROOT / "guest/agent-control")],
            env=environment,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + 10
        while True:
            if self.process.poll() is not None:
                self.fail("agent-control exited during startup")
            try:
                probe = connect()
                probe.close()
                break
            except OSError:
                if time.monotonic() > deadline:
                    raise
                time.sleep(0.05)

    def tearDown(self):
        self.process.terminate()
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
        self.temporary.cleanup()

    def test_control_poweroff_reaches_the_shutdown_command(self):
        # A real VM showed the failure this guards: the control call answered {"ok":true}
        # and the guest stayed running, because the shutdown was handed to a thread that
        # never ran. The reply is not the thing to assert on - the effect is.
        stream = connect()
        try:
            call(stream, {"op": "poweroff"})
        finally:
            stream.close()
        marker = Path(self.temporary.name) / "poweroff-requested"
        deadline = time.monotonic() + 5
        while not marker.exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertEqual(marker.read_text(encoding="utf-8"), "requested")

    def test_enumeration_and_real_tcp_udp_tunnels(self):
        stream = connect()
        port = 28831
        echo = subprocess.Popen(
            [sys.executable, "-c", ECHO_PROGRAM, str(port)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            deadline = time.monotonic() + 5
            services = []
            protocols = set()
            while time.monotonic() < deadline:
                services = call(stream, {"op": "enumerate"})["services"]
                protocols = {
                    item["protocol"]
                    for item in services
                    if item["address"] == "127.0.0.1" and item["port"] == port
                }
                if protocols == {"tcp", "udp"}:
                    break
                time.sleep(0.05)
            self.assertEqual(protocols, {"tcp", "udp"})
            service = next(item for item in services if item["protocol"] == "tcp" and item["port"] == port)

            tunnel = connect()
            call(tunnel, {"op": "connect", "protocol": "tcp", "address": "127.0.0.1", "port": port})
            tunnel.sendall(b"hello")
            self.assertEqual(receive_exact(tunnel, 9), b"tcp:hello")
            tunnel.close()

            tunnel = connect()
            call(tunnel, {"op": "connect", "protocol": "udp", "address": "127.0.0.1", "port": port})
            tunnel.sendall(struct.pack("!I", 5) + b"hello")
            size = struct.unpack("!I", receive_exact(tunnel, 4))[0]
            self.assertEqual(receive_exact(tunnel, size), b"udp:hello")
            tunnel.sendall(struct.pack("!I", 0))
            tunnel.close()

            health = call(stream, {"op": "health"})["health"]
            self.assertIn("architecture", health)
            self.assertIn("no agent directory restrictions", health["sftp"])
            stopped = call(stream, {"op": "kill", "service": service})
            self.assertEqual(stopped["pids"], [echo.pid])
            self.assertIsNotNone(echo.wait(timeout=5))
            self.assertIsNone(self.process.poll())
        finally:
            stream.close()
            if echo.poll() is None:
                echo.terminate()
                echo.wait(timeout=5)


if __name__ == "__main__":
    unittest.main()
