#!/usr/bin/env bash
# Builds Spatil and runs it nested in a window, logging to ~/.local/state/spatil/logs/.
#
#   scripts/run-nested.sh [--devices touchpad,touchscreen,switches,power_button] [spatil args...]
#
# --devices sets SPATIL_NESTED_DEVICES for this run: the real devices nested Spatil opens
# itself. RUST_LOG defaults to info. The log goes to the terminal and, without colour
# codes, to logs/<date_time>.log, with logs/latest.log pointing at it. Bug bundles go to
# $SPATIL_BUGS_DIR, by default bugs/ next to the repo.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
devices=""
args=()
while (($#)); do
    case $1 in
        --devices) devices=${2:?--devices needs a list}; shift 2 ;;
        --devices=*) devices=${1#*=}; shift ;;
        -h|--help) sed -n '2,8s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"; exit 0 ;;
        *) args+=("$1"); shift ;;
    esac
done

if [[ -z ${WAYLAND_DISPLAY:-}${DISPLAY:-} ]]; then
    echo "run-nested.sh needs a graphical session; on a text console use run-tty.sh" >&2
    exit 1
fi

# The Settings button and recording start programs built beside spatil.
cargo build --release --manifest-path "$repo/Cargo.toml" -p spatil -p spatil-settings -p spatil-record

state=${XDG_STATE_HOME:-$HOME/.local/state}/spatil
bugs=${SPATIL_BUGS_DIR:-$(dirname "$repo")/bugs}
mkdir -p "$state/logs" "$bugs"
log=$state/logs/$(date +%F_%H-%M-%S).log
: > "$log"
ln -sfn "$(basename "$log")" "$state/logs/latest.log"

export SPATIL_BACKEND=winit
export SPATIL_BUGS_DIR=$bugs
export RUST_LOG=${RUST_LOG:-info}
if [[ -n $devices ]]; then
    export SPATIL_NESTED_DEVICES=$devices
fi

# Once Spatil is listening, say where everything is.
(
    for _ in $(seq 100); do
        sock=$(sed -n 's/.*IPC control socket listening at \(.*\)$/\1/p' "$log" | head -n1)
        [[ -n $sock ]] && break
        sleep 0.1
    done
    wayland=$(sed -n 's/.*Listening on WAYLAND_DISPLAY=\([^ ]*\).*/\1/p' "$log" | head -n1)
    {
        echo
        echo "== Spatil nested =="
        echo "   socket:   ${sock:-(not up yet; see the log)}"
        echo "   display:  WAYLAND_DISPLAY=${wayland:-?}"
        echo "   log:      $log  (also $state/logs/latest.log)"
        echo "   bugs:     $bugs/  (newest: $bugs/latest)"
        echo "   devices:  ${devices:-from [debug] nested_devices}"
        echo
    } >&2
) &
watcher=$!

set +e
"$repo/target/release/spatil" "${args[@]}" 2>&1 | tee >(sed -u $'s/\e\\[[0-9;]*m//g' >"$log")
status=${PIPESTATUS[0]}
set -e
kill "$watcher" 2>/dev/null || true
echo "Spatil exited ($status); log: $log" >&2
exit "$status"
