#!/usr/bin/env bash
# Subsets Noto Sans into site/public/fonts/ for the control centre drawn on the page. Needs
# fonttools' pyftsubset (PYFTSUBSET=… if it isn't on the path) and the full fonts (NOTO=…).
set -euo pipefail
out="$(dirname "$0")/../public/fonts"
noto=${NOTO:-/usr/share/fonts/noto}
mkdir -p "$out"
for weight in Light Regular Medium Bold; do
    # TTF, as the text shaper reads no woff2; the server's own compression does the rest.
    "${PYFTSUBSET:-pyftsubset}" "$noto/NotoSans-$weight.ttf" \
        --unicodes='U+0020-007E,U+00A0-017F,U+2010-2026,U+2030,U+2039,U+203A,U+20AC,U+2190-2193,U+2212,U+2264,U+2265,U+2713' \
        --layout-features='kern,liga,mark,mkmk,tnum,ccmp,locl' --no-hinting --desubroutinize \
        --output-file="$out/NotoSans-$weight.ttf"
done
ls -l "$out"
