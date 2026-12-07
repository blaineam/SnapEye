#!/usr/bin/env python3
"""CI only: runs the test computer (remote_host) and passes the emulator tests' commands to it.

A pairing code lasts two minutes, far less than a CI job takes to reach a test, so the test asks for
one when it needs it. Listens on this machine only (an emulator reaches it at 10.0.2.2). One line in
(a remote_host command: code, devices, revoke <id>, reset), one line out.

Usage: studio-control.py <remote_host binary> <demo-studio folder> <state folder>
"""
import socket
import subprocess
import sys

host = subprocess.Popen(sys.argv[1:4], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)


def line():
    out = host.stdout.readline()
    if not out:
        sys.exit("the test computer stopped")
    return out.strip()


port = line()  # PORT=n
line()  # the first LINK=, long expired by the time a test runs
server = socket.create_server(("127.0.0.1", 0))
print(port)
print(f"CONTROL={server.getsockname()[1]}", flush=True)
while True:
    client, _ = server.accept()
    with client, client.makefile("rw") as stream:
        client.settimeout(10)
        command = stream.readline().strip()
        if command.split(" ")[0] not in ("code", "devices", "revoke", "reset"):
            continue
        host.stdin.write(command + "\n")
        host.stdin.flush()
        stream.write(line() + "\n")
        stream.flush()
