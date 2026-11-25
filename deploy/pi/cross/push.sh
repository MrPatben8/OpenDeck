#!/usr/bin/env bash
# Upload a cross-built binary to the deck and restart it there.
#
#   deploy/pi/cross/push.sh [user@host]          (default: $OPENDECK_HOST)
#
# Lays ~/OpenDeck out on the deck as the release tarball does (opendeck,
# pi/{autostart,usb-automount,rt-audio}, surfaces/, the demo track), so
# ~/OpenDeck/pi/autostart/install.sh there finds ~/OpenDeck/opendeck.
# rsync replaces the binary by rename, so it is safe while the deck runs;
# opendeck.service, when installed, is restarted onto the new one.
#
#   TARGET=…   triple to push (default x86_64-unknown-linux-gnu; build.sh's output)
#   DEST=…     folder in the deck user's home (default OpenDeck)
#   SSHPASS=…  password login through sshpass (also fed to sudo); without
#              it, key login and sudo -n (passwordless) for the restart.
set -euo pipefail
cd "$(dirname "$0")/../../.."
host=${1:-${OPENDECK_HOST:?usage: push.sh user@host (or set OPENDECK_HOST)}}
TARGET=${TARGET:-x86_64-unknown-linux-gnu}
DEST=${DEST:-OpenDeck}
bin="target/$TARGET/release/opendeck-stripped"
[ -x "$bin" ] || { echo "no $bin — run deploy/pi/cross/build.sh first" >&2; exit 1; }

ssh_cmd=(ssh -o ConnectTimeout=5)
[ -n "${SSHPASS:-}" ] && ssh_cmd=(sshpass -e "${ssh_cmd[@]}")
# Plain flags only: macOS ships openrsync (no --info / --chmod).
rsync_() { rsync -rlptz -e "${ssh_cmd[*]}" "$@"; }

"${ssh_cmd[@]}" "$host" "mkdir -p $DEST/pi $DEST/surfaces"
rsync_ "$bin" "$host:$DEST/opendeck"
rsync_ --delete deploy/pi/autostart deploy/pi/usb-automount deploy/pi/rt-audio "$host:$DEST/pi/"
rsync_ crates/app/surfaces/dj2go.toml docs/hardware/surfaces/generic-midi.toml "$host:$DEST/surfaces/"
rsync_ amplificate.mp3 "$host:$DEST/"

"${ssh_cmd[@]}" "$host" "$DEST/opendeck --version"
if "${ssh_cmd[@]}" "$host" "systemctl is-enabled --quiet opendeck.service 2>/dev/null"; then
    if [ -n "${SSHPASS:-}" ]; then
        printf '%s\n' "$SSHPASS" | "${ssh_cmd[@]}" "$host" 'sudo -S -p "" systemctl restart opendeck.service'
    else
        "${ssh_cmd[@]}" "$host" 'sudo -n systemctl restart opendeck.service'
    fi
    echo "restarted opendeck.service on $host (log: journalctl -u opendeck -f)"
else
    echo "pushed to $host:$DEST (no opendeck.service yet: ~/$DEST/pi/autostart/install.sh installs it)"
fi
