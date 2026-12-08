#!/usr/bin/env bash
# Opens the brasa window as on a machine not set up yet, to see its setup assistant (build it first:
# make ui). Everything runs in a throwaway HOME and tmux server, both removed when the window closes:
# real sessions, saves and ~/.tmux.conf are never touched.
# Uncheck "Bring the sessions back after a restart" before "Set up": that step talks to the real
# systemd user manager, whatever HOME is.
set -u
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ -x "$REPO/ui/target/release/brasa" ] || { echo "Build it first: make ui" >&2; exit 1; }
w=$(mktemp -d)
# -S: only this script's own server, whatever $TMUX says.
trap 'tmux -S "$w/tmux-$(id -u)/default" kill-server 2>/dev/null; rm -rf "$w"' EXIT
unset TMUX TMUX_PANE
env -u TMUX -u TMUX_PANE HOME="$w" TMUX_TMPDIR="$w" XDG_CONFIG_HOME="$w/.config" \
  XDG_DATA_HOME="$w/.local/share" BRASA_TM="$REPO/bin/tm" "$REPO/ui/target/release/brasa"
