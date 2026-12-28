#!/usr/bin/env python3
"""One-shot hook: put the NEXT window you open in a workspace of your choice, then exit.

The counterpart to auto_place.py — a one-shot hook meant for a keybinding rather
than [autostart]. It connects, waits for a single window to open, places it, and
exits (that final exit is what makes it "one-shot"; a daemon would loop).

Bind it to a key in spatil.toml, with the workspace's number:

    [keybindings]
    "Super+g" = "hook place_next.py 2"

Then press the key and open a window — it goes to workspace 2, or starts it.
Needs only python3; SPATIL_SOCKET is set for you when launched via a keybinding.
"""

import json
import os
import socket
import sys

SOCKET_NAME = os.environ.get("SPATIL_SOCKET", "spatil-0")


def connect():
    base = os.environ.get("XDG_RUNTIME_DIR") or "/tmp"
    path = os.path.join(base, f"{SOCKET_NAME}.sock")
    if not os.path.exists(path):
        sys.exit(f"{path} not found — is Spatil running?")
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.connect(path)
    return sock


def send(sock, command):
    sock.sendall((json.dumps(command) + "\n").encode())


def main():
    if len(sys.argv) != 2 or not sys.argv[1].isdigit():
        sys.exit("usage: place_next.py <workspace number>")
    workspace = int(sys.argv[1])
    sock = connect()
    for line in sock.makefile():
        event = json.loads(line)
        if event.get("event") == "window_committed":
            send(sock, {"command": "place", "window_id": event["window_id"], "args": [workspace]})
            return


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
