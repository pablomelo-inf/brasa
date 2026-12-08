#!/usr/bin/env bash
# The real brasa window, headless: opens it on a virtual display (Xvfb) against a throwaway tmux
# server and HOME, and checks it draws the sessions running there and that its terminal shows the
# selected one. "make ui-smoke" runs it in the
# toolchain container. BIN: the binary (default: the release build).
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
bin=${1:-$REPO/ui/target/release/brasa}
[ -x "$bin" ] || { echo "No brasa at $bin. Build it: make ui" >&2; exit 1; }

# Everything below runs against its own tmux socket and HOME: never the user's sessions or saves.
work=$(mktemp -d)
export HOME=$work/home TMUX_TMPDIR=$work XDG_CONFIG_HOME=$work/home/.config XDG_DATA_HOME=$work/home/.local/share
unset TMUX TMUX_PANE
# -S: only this script's own server, whatever $TMUX says.
trap 'tmux -S "$work/tmux-$(id -u)/default" kill-server 2>/dev/null; rm -rf "$work"' EXIT
mkdir -p "$HOME"

# Single quotes on purpose: the session's shell computes 40+2, not this script.
# shellcheck disable=SC2016
greet='echo smoke-greeting-$((40+2)); exec sh'
tmux new-session -d -s smoke-one -c "$HOME" "$greet"
tmux new-session -d -s 'smoke two' -c "$HOME" "$greet"
# Set up (in this HOME), so the window opens on the sessions, not on its setup assistant.
"$REPO/bin/tm" conf >/dev/null
# Software rendering: a virtual display has no GPU.
export LIBGL_ALWAYS_SOFTWARE=1
BRASA_TM="$REPO/bin/tm" BRASA_SMOKE_FILE="$work/drawn" timeout 90 xvfb-run -a "$bin" >"$work/log" 2>&1 \
  || { echo "brasa did not finish:"; cat "$work/log"; exit 1; } >&2

fail() { echo "FAIL - $1"; cat "$work/drawn" "$work/log"; exit 1; } >&2
# Order is tmux's (by name); compare the set.
expected=$(printf 'smoke-one\nsmoke two\n' | sort)
names=$(sed '/^--- terminal$/,$d' "$work/drawn" 2>/dev/null | sort)
[ "$names" = "$expected" ] || fail "brasa window drew other sessions"
echo "ok   - brasa window draws the running sessions"
# The greeting is computed by the shell (40+2): seen only if the session really ran in the terminal.
sed -n '/^--- terminal$/,$p' "$work/drawn" | grep -q 'smoke-greeting-42' || fail "the terminal did not show the session"
echo "ok   - its terminal shows the selected session"
