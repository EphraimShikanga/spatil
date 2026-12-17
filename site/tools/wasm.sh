#!/usr/bin/env bash
# Builds spatil-web twice into site/public/wasm: webgpu/ (WebGPU only) and webgl/ (WebGPU and WebGL2).
set -euo pipefail
cd "$(dirname "$0")/../.."
bindgen=$(command -v wasm-bindgen || echo "${CARGO_HOME:-$HOME/.cargo}/bin/wasm-bindgen")
wasm=target/wasm32-unknown-unknown/web/spatil_web.wasm

build() {
    local name=$1; shift
    cargo build -q --target wasm32-unknown-unknown --profile web -p spatil-web "$@"
    rm -rf "site/public/wasm/$name"
    "$bindgen" --target web --no-typescript --out-dir "site/public/wasm/$name" "$wasm"
}

build webgpu --no-default-features
build webgl
ls -l site/public/wasm/*/ | awk 'NF > 5 { print $5, $NF }'
