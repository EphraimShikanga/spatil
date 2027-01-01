#!/bin/sh
# The way back if the screen stays black while a fullscreen film plays. Made to be typed blind, from
# a text console: copy it to your home folder as `back` first.
#
#   sh back        Spatil draws fullscreen films itself again; applies at once, without a restart
#   sh back out    ends Spatil
#   sh back undo   films may go straight to the screen again

config="${XDG_CONFIG_HOME:-$HOME/.config}/spatil/spatil.toml"

case "${1:-}" in
    out)
        if systemctl --user -q is-active spatil.service; then
            systemctl --user stop spatil.service
        else
            pkill -x spatil
        fi
        echo "Spatil has ended."
        exit
        ;;
    undo) say="Films may go straight to the screen again." ;;
    "") say="Spatil draws films itself now. Go back to its console." ;;
    *) sed -n '2,8s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac

mkdir -p "$(dirname "$config")" && touch "$config" || exit 1
sed -i --follow-symlinks '/^[[:space:]]*direct_scanout[[:space:]]*=/d' "$config" || exit 1
if [ -z "${1:-}" ]; then
    if grep -q '^[[:space:]]*\[debug\]' "$config"; then
        sed -i --follow-symlinks '0,/^[[:space:]]*\[debug\]/s//&\ndirect_scanout = false/' "$config"
    else
        printf '\n[debug]\ndirect_scanout = false\n' >> "$config"
    fi || exit 1
fi
echo "$say"
