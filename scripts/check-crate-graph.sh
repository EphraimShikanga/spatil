#!/usr/bin/env bash
# Checks which crates each workspace member may depend on. Dev-dependencies don't count.
set -euo pipefail
cd "$(dirname "$0")/.."

members=$(cargo metadata --format-version 1 --no-deps | grep -oE '"name":"spatil[a-z-]*","version"' | cut -d'"' -f4 | sort -u)
failed=0

forbid() {
    local crate=$1 dep tree
    shift
    tree=$(cargo tree -p "$crate" -e normal,build --all-features --prefix none --format '{lib}')
    for dep in "$@"; do
        if grep -qx "${dep//-/_}" <<<"$tree"; then
            echo "FAIL: $crate depends on $dep:" >&2
            cargo tree -p "$crate" -e normal,build --all-features -i "$dep" >&2 || true
            failed=1
        fi
    done
}

expected="spatil spatil-config spatil-familiar spatil-find spatil-hud spatil-ipc spatil-record spatil-services spatil-settings spatil-web spatil-world"
if [[ $(xargs <<<"$members") != "$expected" ]]; then
    echo "FAIL: the workspace members are: $(xargs <<<"$members"); give a new one its rules here" >&2
    failed=1
fi

forbid spatil-config   smithay wgpu winit calloop zbus spatil spatil-hud spatil-familiar spatil-ipc spatil-services spatil-settings spatil-world
forbid spatil-find     smithay wgpu winit calloop zbus tracing serde spatil spatil-config spatil-hud spatil-familiar spatil-ipc spatil-services spatil-settings spatil-web spatil-world
forbid spatil-ipc      smithay wgpu winit calloop zbus tracing spatil spatil-config spatil-hud spatil-familiar spatil-services spatil-settings spatil-world
forbid spatil-world    smithay wgpu winit calloop zbus hecs spatil spatil-hud spatil-familiar spatil-ipc spatil-services spatil-settings spatil-web
forbid spatil-hud      smithay winit calloop zbus spatil spatil-familiar spatil-ipc spatil-services spatil-settings
forbid spatil-familiar smithay winit calloop zbus spatil spatil-ipc spatil-services spatil-settings
forbid spatil-services smithay wgpu winit spatil spatil-config spatil-hud spatil-familiar spatil-ipc spatil-settings spatil-world
forbid spatil-settings smithay zbus spatil spatil-familiar spatil-services
# Only the recorder links ffmpeg's libraries and PipeWire's, and it knows nothing of Spatil's.
forbid spatil-record   smithay wgpu winit zbus spatil spatil-config spatil-hud spatil-familiar spatil-find spatil-ipc spatil-services spatil-settings spatil-web spatil-world
forbid spatil          spatil-settings spatil-record pipewire
forbid spatil-web      smithay winit calloop zbus spatil spatil-services spatil-settings
forbid xtask           smithay wgpu winit calloop zbus spatil spatil-hud spatil-familiar spatil-services spatil-settings

xkb=$(cargo tree -p spatil -e normal --prefix none --format '{p}' | grep -E '^xkbcommon v' | awk '{print $1, $2}' | sort -u)
if [[ $(wc -l <<<"$xkb") != 1 ]]; then
    echo "FAIL: more than one xkbcommon: $(xargs <<<"$xkb")" >&2
    failed=1
fi

# ffmpeg's libraries come in through a build script, which the tree above doesn't show.
users=$(grep -lE 'libav|libsw|ffmpeg' crates/*/build.rs xtask/build.rs 2>/dev/null | xargs || true)
if [[ $users != crates/spatil-record/build.rs ]]; then
    echo "FAIL: ffmpeg's libraries are linked by: $users" >&2
    failed=1
fi

((failed)) || echo "crate graph ok"
exit "$failed"
