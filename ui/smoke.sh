#!/usr/bin/env bash
# The real brasa window, headless: opens it on a virtual display (Xvfb) against a throwaway tmux
# server and HOME, and checks it draws the sessions running there. "make ui-smoke" runs it in the
# toolchain container. BIN: the binary (default: the release build).
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
bin=${1:-$REPO/ui/target/release/brasa}
[ -x "$bin" ] || { echo "No brasa at $bin. Build it: make ui" >&2; exit 1; }

# Everything below runs against its own tmux socket and HOME: never the user's sessions or saves.
work=$(mktemp -d)
export HOME=$work/home TMUX_TMPDIR=$work XDG_CONFIG_HOME=$work/home/.config XDG_DATA_HOME=$work/home/.local/share
unset TMUX TMUX_PANE
trap 'tmux kill-server 2>/dev/null; rm -rf "$work"' EXIT
mkdir -p "$HOME"

tmux new-session -d -s smoke-one -c "$HOME"
tmux new-session -d -s 'smoke two' -c "$HOME"
# Software rendering: a virtual display has no GPU.
export LIBGL_ALWAYS_SOFTWARE=1
BRASA_TM="$REPO/bin/tm" BRASA_SMOKE_FILE="$work/drawn" timeout 90 xvfb-run -a "$bin" >"$work/log" 2>&1 \
  || { echo "brasa did not finish:"; cat "$work/log"; exit 1; } >&2

# Order is tmux's (by name); compare the set.
expected=$(printf 'smoke-one\nsmoke two\n' | sort)
if [ "$(sort "$work/drawn" 2>/dev/null)" = "$expected" ]; then
  echo "ok   - brasa window draws the running sessions"
else
  echo "FAIL - brasa window drew: $(tr '\n' '|' < "$work/drawn" 2>/dev/null)" >&2
  cat "$work/log" >&2
  exit 1
fi
