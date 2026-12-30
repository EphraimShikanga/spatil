#!/usr/bin/env bash
# Builds Spatil and runs it on the real screen, from a text console (Ctrl+Alt+F3, log in).
#
#   scripts/run-tty.sh [spatil args...]
#
# Logs like run-nested.sh to ~/.local/state/spatil/logs/ (latest.log points at it), and
# bug bundles go to $SPATIL_BUGS_DIR, by default bugs/ next to the repo. On
# exit it prints the log and any bug bundles made during the run. Super+Shift+q quits
# Spatil; Ctrl+Alt+F1 (or wherever Hyprland lives) switches back without quitting.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
if [[ ${1:-} == -h || ${1:-} == --help ]]; then
    sed -n '2,8s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"
    exit 0
fi

if [[ -n ${WAYLAND_DISPLAY:-}${DISPLAY:-} ]]; then
    echo "run-tty.sh is for a bare text console, not a graphical session; use run-nested.sh here" >&2
    exit 1
fi
if ! [[ $(tty) =~ ^/dev/tty[0-9]+$ ]]; then
    echo "run-tty.sh must run on a virtual terminal (/dev/ttyN), not $(tty)" >&2
    exit 1
fi

# The Settings button and recording start programs built beside spatil.
cargo build --release --manifest-path "$repo/Cargo.toml" -p spatil -p spatil-settings -p spatil-record

state=${XDG_STATE_HOME:-$HOME/.local/state}/spatil
pictures=${XDG_PICTURES_DIR:-$HOME/Pictures}/Spatil
bugs=${SPATIL_BUGS_DIR:-$(dirname "$repo")/bugs}
mkdir -p "$state/logs" "$bugs"
log=$state/logs/$(date +%F_%H-%M-%S).log
: > "$log"
ln -sfn "$(basename "$log")" "$state/logs/latest.log"
marker=$(mktemp)

export SPATIL_BACKEND=drm
export SPATIL_BUGS_DIR=$bugs
export RUST_LOG=${RUST_LOG:-info}

set +e
"$repo/target/release/spatil" "$@" 2>&1 | tee >(sed -u $'s/\e\\[[0-9;]*m//g' >"$log")
status=${PIPESTATUS[0]}
set -e

echo
echo "Spatil exited ($status)."
echo "  log:     $log"
mapfile -t bundles < <(find "$bugs" -mindepth 1 -maxdepth 1 -type d -newer "$marker" | sort)
if ((${#bundles[@]})); then
    echo "  bundles from this run:"
    printf '    %s\n' "${bundles[@]}"
else
    echo "  no bug bundles this run"
fi
mapfile -t shots < <(find "$pictures" -maxdepth 1 -name 'spatil-*.png' -newer "$marker" 2>/dev/null | sort)
if ((${#shots[@]})); then
    echo "  screenshots:"
    printf '    %s\n' "${shots[@]}"
fi
rm -f "$marker"
exit "$status"
