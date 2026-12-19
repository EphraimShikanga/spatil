#!/usr/bin/env bash
# Host-side capture for nested Spatil under Hyprland, for when Spatil cannot capture itself.
#
#   scripts/spatil-capture.sh          ask Spatil for a bug bundle (2 s); if it does not
#                                      answer, make one here: grim of its window, the tail
#                                      of logs/latest.log and a note.txt
#   scripts/spatil-capture.sh record   start recording the Spatil window with wf-recorder,
#                                      or stop the recording running
#
# Bundles go to $SPATIL_BUGS_DIR, by default bugs/ next to the repo (where run-nested.sh
# points Spatil too), with `latest` pointing at the newest. The socket is $SPATIL_SOCKET, else the one
# in logs/latest.log, else general.socket_name from ~/.config/spatil/spatil.toml, else spatil-0. Needs hyprctl, jq, grim, python3, notify-send.
set -uo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
state=${XDG_STATE_HOME:-$HOME/.local/state}/spatil
bugs=${SPATIL_BUGS_DIR:-$(dirname "$repo")/bugs}
runtime=${XDG_RUNTIME_DIR:-/tmp}

notify() {
    notify-send -a Spatil "$@" 2>/dev/null || true
}

socket_name() {
    if [[ -n ${SPATIL_SOCKET:-} ]]; then
        echo "$SPATIL_SOCKET"
        return
    fi
    local config=${XDG_CONFIG_HOME:-$HOME/.config}/spatil/spatil.toml name=""
    # The newest run's own line, since a second Spatil moves on to spatil-N.
    if [[ -r $state/logs/latest.log ]]; then
        name=$(sed -n 's/.*IPC control socket listening at .*\/\([^/]*\)\.sock$/\1/p' "$state/logs/latest.log" | tail -n1)
    fi
    if [[ -z $name && -f $config ]]; then
        name=$(sed -n 's/^[[:space:]]*socket_name[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$config" | head -n1)
    fi
    echo "${name:-spatil-0}"
}

# The nested window as `x,y wxh` for grim and wf-recorder; empty when there is none.
window_geometry() {
    hyprctl clients -j 2>/dev/null | jq -r '
        map(select(.class == "spatil-nested")) | first
        | select(. != null) | "\(.at[0]),\(.at[1]) \(.size[0])x\(.size[1])"' 2>/dev/null
}

point_latest() {
    local name
    name=$(basename "$1")
    ln -sfn "$name" "$bugs/.latest-$$" && mv -Tf "$bugs/.latest-$$" "$bugs/latest"
}

# Prints the bundle path Spatil wrote, or exits non-zero (its error on stderr).
ask_spatil() {
    python3 -I - "$runtime/$(socket_name).sock" <<'PY'
import json, socket, sys, time

deadline = time.time() + 2.0
sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.settimeout(2.0)
try:
    sock.connect(sys.argv[1])
    # Spatil drops the request if it only reads it after this, so a late answer cannot
    # replace the host bundle made meanwhile.
    command = {"command": "bug_bundle", "text": str(int(deadline * 1000))}
    sock.sendall(json.dumps(command).encode() + b"\n")
except OSError as err:
    print(f"no answer on {sys.argv[1]}: {err}", file=sys.stderr)
    sys.exit(1)
buf = b""
while time.time() < deadline:
    sock.settimeout(max(0.01, deadline - time.time()))
    try:
        chunk = sock.recv(65536)
    except (socket.timeout, OSError):
        break
    if not chunk:
        break
    buf += chunk
    while b"\n" in buf:
        line, buf = buf.split(b"\n", 1)
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if event.get("event") == "bug_bundle":
            data = event.get("data") or {}
            if "path" in data:
                print(data["path"])
                sys.exit(0)
            print(f"Spatil answered: {data.get('error', 'an error')}", file=sys.stderr)
            sys.exit(2)
print("Spatil did not answer within 2 s", file=sys.stderr)
sys.exit(1)
PY
}

host_bundle() {
    local reason=$1 stamp dir n=2 geometry
    stamp=$(date +%F_%H-%M-%S)
    dir=$bugs/$stamp
    while [[ -e $dir ]]; do
        dir=$bugs/$stamp-$n
        n=$((n + 1))
    done
    mkdir -p "$dir" || return 1

    geometry=$(window_geometry)
    if [[ -n $geometry ]]; then
        grim -g "$geometry" "$dir/frame.png" 2>"$dir/grim.err" && rm -f "$dir/grim.err"
    else
        grim "$dir/frame.png" 2>"$dir/grim.err" && rm -f "$dir/grim.err"
    fi
    if [[ -f $state/logs/latest.log ]]; then
        tail -n 2000 "$state/logs/latest.log" >"$dir/log.txt"
    fi
    {
        echo "Spatil did not answer; host capture"
        echo
        echo "reason:   $reason"
        echo "time:     $(date --iso-8601=seconds)"
        echo "socket:   $runtime/$(socket_name).sock"
        echo "geometry: ${geometry:-none (no spatil-nested window; frame.png is the whole screen)}"
        echo "log:      $(readlink -f "$state/logs/latest.log" 2>/dev/null || echo none)"
        echo
        echo "spatil processes (pid, state, elapsed, command):"
        ps -o pid=,stat=,etime=,args= -C spatil 2>/dev/null || echo "  none"
        echo
        echo "hyprctl client:"
        hyprctl clients -j 2>/dev/null | jq 'map(select(.class == "spatil-nested"))' 2>/dev/null
    } >"$dir/note.txt"
    point_latest "$dir"
    echo "$dir"
}

record() {
    local pidfile=$runtime/spatil-record.pid pathfile=$runtime/spatil-record.path pid out dir geometry
    if [[ -f $pidfile ]] && pid=$(cat "$pidfile") && kill -0 "$pid" 2>/dev/null; then
        kill -INT "$pid"
        out=$(cat "$pathfile" 2>/dev/null)
        rm -f "$pidfile" "$pathfile"
        notify "Recording saved" "$out"
        echo "$out"
        return 0
    fi
    geometry=$(window_geometry)
    if [[ -z $geometry ]]; then
        notify "Nothing to record" "No spatil-nested window is open"
        echo "no spatil-nested window to record" >&2
        return 1
    fi
    if [[ -d $bugs/latest ]]; then
        dir=$(readlink -f "$bugs/latest")
    else
        dir=$HOME/Videos/Spatil
    fi
    mkdir -p "$dir"
    out=$dir/recording-$(date +%F_%H-%M-%S).mp4
    nohup wf-recorder -g "$geometry" -f "$out" >"$runtime/spatil-record.log" 2>&1 &
    echo $! >"$pidfile"
    echo "$out" >"$pathfile"
    disown
    notify "Recording Spatil" "$out (Super+Alt+F5 stops)"
    echo "$out"
}

case ${1:-} in
    record)
        record
        ;;
    "")
        if path=$(ask_spatil 2>"$runtime/spatil-capture.err"); then
            notify "Bug bundle saved" "$path"
            echo "$path"
            exit 0
        fi
        reason=$(cat "$runtime/spatil-capture.err" 2>/dev/null)
        if dir=$(host_bundle "${reason:-no answer}"); then
            notify "Host capture saved" "Spatil did not answer. $dir"
            echo "$dir"
        else
            notify "Capture failed" "Could not write to $bugs"
            exit 1
        fi
        ;;
    -h|--help)
        sed -n '2,13s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"
        ;;
    *)
        echo "usage: spatil-capture.sh [record]" >&2
        exit 2
        ;;
esac
