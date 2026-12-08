#!/usr/bin/env bash
# Opens the brasa window on five made-up sessions, to see which ones wait for you (build it first: make ui).
# Everything runs in a throwaway HOME and tmux server, both removed when the window closes: your real
# sessions, saves and ~/.tmux.conf are never touched. Only the desktop notification reaches the real desktop.
#
# What happens, counted from the moment the sessions start (the window opens a few seconds later):
#   b-quiet     prints at 10 s and stops                 -> "quiet" about 10 s later
#   c-asking    prints "Install 3 packages? [Y/n]" at 10 s  -> "asking" about 10 s later
#   d-bell      rings the bell at 12 s                   -> "bell" at once
#   e-finished  runs a program for 14 s, then it ends    -> "finished"
#   a-calm      does nothing (it is the selected one: the one on screen never waits)
# To see the notification, put another window in front of brasa while you wait. Click a session that
# waits (or answer the question) to end its wait.
# BRASA_TRY_NO_WINDOW=1 only lists what tmux says about the sessions after 30 s (a check, no window).
set -u
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
bin=$REPO/ui/target/release/brasa
[ -x "$bin" ] || { echo "Build it first: make ui" >&2; exit 1; }
if [ -n "$(find "$REPO/ui/src" -newer "$bin" -print -quit)" ]; then
  echo "Note: ui/src is newer than the built window; run make ui to see the latest." >&2
fi
w=$(mktemp -d)
# -S: only this script's own server, whatever $TMUX says.
trap 'tmux -S "$w/tmux-$(id -u)/default" kill-server 2>/dev/null; rm -rf "$w"' EXIT
export TMUX_TMPDIR=$w
unset TMUX TMUX_PANE
# The window opens on its list (not on the setup assistant) when ~/.tmux.conf is the project's, and in Portuguese.
mkdir -p "$w/.config/brasa"
ln -s "$REPO/tmux.conf" "$w/.tmux.conf"
echo pt > "$w/.config/brasa/language"

session() { # session NAME SCRIPT
  tmux -f /dev/null new-session -d -s "$1" -x 110 -y 30 -c "$w" "$2"
}
# a-calm runs bash, with history and line editing (the others run plain sh): try the Up arrow here.
session a-calm "PS1='\$ ' exec bash --norc --noprofile -i"
session b-quiet "sleep 10; echo 'build finished'; PS1='\$ ' exec sh"
session c-asking "sleep 10; printf 'Install 3 packages? [Y/n] '; read answer; echo \"ok: \$answer\"; PS1='\$ ' exec sh"
session d-bell "sleep 12; printf '\\a'; echo 'come here'; PS1='\$ ' exec sh"
session e-finished "echo 'long job'; sleep 14; echo 'job done'; PS1='\$ ' exec sh"

# As in the project's tmux.conf (the window scrolls either way, but this is the usual case).
tmux set -g mouse on

if [ -n "${BRASA_TRY_NO_WINDOW:-}" ]; then
  sleep 30
  tmux list-windows -a -F '#{session_name} activity=#{window_activity} bell=#{window_bell_flag} cmd=#{pane_current_command}'
  exit 0
fi
env HOME="$w" XDG_CONFIG_HOME="$w/.config" XDG_DATA_HOME="$w/.local/share" BRASA_TM="$REPO/bin/tm" "$bin"
