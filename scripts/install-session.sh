#!/usr/bin/env bash
# Prints the commands that install Spatil as a login session, for a display manager
# (tuigreet, greetd, SDDM, GDM) or `spatil-session` from a text console.
#
#   scripts/install-session.sh               print the sudo commands; change nothing
#   scripts/install-session.sh --user-units  also copy spatil.service and
#                                            spatil-shutdown.target into
#                                            ~/.config/systemd/user (no sudo)
#
# Build first: cargo build --release -p spatil -p spatil-settings -p spatil-record
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
user_units=false
case ${1:-} in
    --user-units) user_units=true ;;
    "") ;;
    -h|--help) sed -n '2,10s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) echo "unknown argument: $1 (see --help)" >&2; exit 2 ;;
esac

for bin in spatil spatil-settings spatil-record; do
    if [[ ! -x $repo/target/release/$bin ]]; then
        echo "no $repo/target/release/$bin; build first:" >&2
        echo "  cargo build --release --manifest-path $repo/Cargo.toml -p spatil -p spatil-settings -p spatil-record" >&2
        exit 1
    fi
done

units=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user

cat <<EOF
# Run these yourself (they need root). The service starts \`spatil\` from systemd's PATH,
# and spatil-settings and spatil-record must sit beside it.
sudo install -Dm755 $repo/target/release/spatil /usr/local/bin/spatil
sudo install -Dm755 $repo/target/release/spatil-settings /usr/local/bin/spatil-settings
sudo install -Dm755 $repo/target/release/spatil-record /usr/local/bin/spatil-record
sudo install -Dm755 $repo/resources/spatil-session /usr/local/bin/spatil-session
sudo install -Dm644 $repo/resources/spatil.desktop /usr/share/wayland-sessions/spatil.desktop

# Sharing your screen from apps, through xdg-desktop-portal and xdg-desktop-portal-wlr. Without
# these two files apps in Spatil can't ask to see your screen.
sudo install -Dm644 $repo/resources/spatil-portals.conf /usr/share/xdg-desktop-portal/spatil-portals.conf
sudo install -Dm644 $repo/resources/xdg-desktop-portal-wlr.ini /etc/xdg/xdg-desktop-portal-wlr/spatil

EOF

if $user_units; then
    install -Dm644 "$repo/resources/spatil.service" "$units/spatil.service"
    install -Dm644 "$repo/resources/spatil-shutdown.target" "$units/spatil-shutdown.target"
    systemctl --user daemon-reload
    echo "# Installed the user units into $units and reloaded the user manager."
else
    cat <<EOF
# The user units (no root needed); or run this script with --user-units to do it:
install -Dm644 $repo/resources/spatil.service $units/spatil.service
install -Dm644 $repo/resources/spatil-shutdown.target $units/spatil-shutdown.target
systemctl --user daemon-reload
EOF
fi

cat <<EOF

# Then pick "Spatil" in your display manager, or from a text console run: spatil-session
# To remove it again:
#   sudo rm /usr/local/bin/spatil /usr/local/bin/spatil-settings /usr/local/bin/spatil-record /usr/local/bin/spatil-session /usr/share/wayland-sessions/spatil.desktop /usr/share/xdg-desktop-portal/spatil-portals.conf /etc/xdg/xdg-desktop-portal-wlr/spatil
#   rm $units/spatil.service $units/spatil-shutdown.target && systemctl --user daemon-reload
EOF
