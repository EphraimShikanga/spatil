#!/usr/bin/env bash
# Builds the W2 spike into site/spike/pkg: the wasm, a HUD frame of the card, and its fonts.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=site/spike/pkg
mkdir -p "$out/fonts"
bindgen=$(command -v wasm-bindgen || echo "${CARGO_HOME:-$HOME/.cargo}/bin/wasm-bindgen")

cargo build --target wasm32-unknown-unknown --profile web -p spatil-web
"$bindgen" --target web --no-typescript --out-dir "$out" target/wasm32-unknown-unknown/web/spatil_web.wasm

# The card as the compositor draws it, from the design fixture's sample data.
cargo build -p spatil
frames=$(mktemp -d)
trap 'rm -rf "$frames"' EXIT
./target/debug/spatil --hud-snapshot "$frames" --fixture design --screen Main --hud-frame >/dev/null
cp "$frames/main@2x.hudframe.json" "$out/main.hudframe.json"

for weight in Light Regular Medium; do
    cp "/usr/share/fonts/noto/NotoSans-$weight.ttf" "$out/fonts/"
done

gzip -9 -k -f "$out/spatil_web_bg.wasm"
ls -l "$out" "$out/fonts" | awk 'NF > 5 { print $5, $NF }'
