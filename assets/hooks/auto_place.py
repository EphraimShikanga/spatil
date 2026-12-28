#!/usr/bin/env python3
"""Auto-place hook: keep workspaces small, a few windows in each.

A ready-to-run example of a Spatil automation script. Spatil gives every window a
place by itself; this one decides which workspace, and starts the next one when the
others are full.

To have Spatil launch it for you, add it to the [autostart] table in
spatil.toml (it lives in ~/.config/spatil/hooks/ after first-run bootstrap):

    [autostart]
    exec = ["hooks/auto_place.py"]

Or run it by hand against a running Spatil:

    python3 auto_place.py            # uses socket "spatil-0"
    SPATIL_SOCKET=spatil-0 python3 auto_place.py

It only needs python3 (standard library). SPATIL_SOCKET is set for you when
launched via [autostart].
"""

import json
import os
import socket
import sys
from collections import Counter

WINDOWS = 3          # windows in a workspace before the next one starts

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


def addresses():
    """Where every window is: window id -> workspace number."""
    with connect() as sock:
        send(sock, {"command": "scene_state"})
        for line in sock.makefile():
            answer = json.loads(line)
            if answer.get("event") == "scene_state":
                windows = answer["data"]["windows"]
                return {w["window_id"]: w["address"]["workspace"] for w in windows if w["address"]}
    return {}


def workspace_for(window_id):
    """The workspace to move a window to, or None if it can stay."""
    where = addresses()
    mine = where.pop(window_id, None)
    windows = Counter(where.values())
    if mine and windows[mine] < WINDOWS:
        return None
    workspace = 1
    while windows[workspace] >= WINDOWS:
        workspace += 1
    return workspace


def main():
    sock = connect()
    print(f"auto_place connected to {SOCKET_NAME}")
    for line in sock.makefile():
        event = json.loads(line)
        if event.get("event") != "window_committed":
            continue
        window = event["window_id"]
        workspace = workspace_for(window)
        if workspace is not None:
            send(sock, {"command": "place", "window_id": window, "args": [workspace]})
            print(f"window {window} goes to workspace {workspace}")


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
