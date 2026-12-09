#!/usr/bin/env bash
# Takes the pictures of the brasa window for the landing page: site/brasa-window-LANG.png, one per language,
# and the crop that social networks show as the page's preview, site/brasa-og-LANG.png (1100x576).
# For maintainers, run by hand after a visible change ("make site-shots"); the pictures are committed.
# Everything happens on a virtual display (Xvfb) against its own tmux server and a throwaway HOME, with
# made-up sessions: nothing of the real machine can be in the picture. Needs Xvfb (xvfb-run) and ImageMagick
# (import, convert), and the built window (make ui).
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
bin=${BRASA_BIN:-$REPO/ui/target/release/brasa}
[ -x "$bin" ] || { echo "No brasa at $bin. Build it: make ui" >&2; exit 1; }
for tool in xvfb-run import convert tmux python3; do
  command -v "$tool" >/dev/null || { echo "$tool is not installed." >&2; exit 1; }
done
out=${1:-$REPO/site}

work=$(mktemp -d)
trap 'tmux -S "$work/tmux-$(id -u)/default" kill-server 2>/dev/null; rm -rf "$work"' EXIT
mkdir -p "$work/home"

shoot() {
  lang=$1
  rm -rf "$work/tmux-$(id -u)" "$work/home/.config"
  mkdir -p "$work/home/.config/brasa"
  printf '%s\n' "$lang" > "$work/home/.config/brasa/language"
  # Only this script's own HOME, socket and server, whatever the caller's environment says.
  (
    # shellcheck disable=SC2030 # a throwaway HOME for this subshell only
    export HOME=$work/home TMUX_TMPDIR=$work XDG_CONFIG_HOME=$work/home/.config XDG_DATA_HOME=$work/home/.local/share
    export LIBGL_ALWAYS_SOFTWARE=1 BRASA_TM="$REPO/bin/tm"
    unset TMUX TMUX_PANE
    sock=$work/tmux-$(id -u)/default
    s() { tmux -f /dev/null new-session -d -s "$1" -x 100 -y 30 -c "$HOME" "$2"; }
    # Single quotes on purpose: each session's own shell expands what it prints, not this script.
    # shellcheck disable=SC2016
    s api "printf '\033[1;32m> api@1.4.2\033[0m dev\n\033[2mlistening on :3000\033[0m\n'; sleep 3; printf '\033[33mwarn\033[0m 2 routes are slow\n\nDeploy to staging? [y/N] '; read a; PS1='\$ ' exec bash --norc --noprofile -i"
    s notes "PS1='\$ ' exec bash --norc --noprofile -i"
    s deploy "printf 'deploying build 218...\n'; sleep 600"
    s docs "PS1='\$ ' exec bash --norc --noprofile -i"
    tmux set -g mouse on
    # The default status line carries this machine's name: leave it out of the picture.
    tmux set -g status-right ''
    # Set up (in this HOME), so the window opens on the sessions, not on its setup assistant.
    "$REPO/bin/tm" conf >/dev/null
    # The first session is the one shown in the terminal; give the list time to see it ask.
    # The inner script is single-quoted on purpose: the virtual display's shell expands $0 and $1.
    # shellcheck disable=SC2016
    xvfb-run -a -s "-screen 0 1180x740x24" bash -c '
      "$0" >/dev/null 2>&1 &
      pid=$!
      sleep 16
      import -window root -crop 1100x700+0+0 +repage -strip "$1"
      kill $pid 2>/dev/null || true
    ' "$bin" "$out/brasa-window-$lang.png"
    tmux -S "$sock" kill-server 2>/dev/null || true
  )
}

for lang in pt en es; do
  shoot "$lang"
  # A picture is pixels, but a PNG also carries text chunks: refuse the file if its metadata (everything but
  # the compressed pixels, where a short name matches by chance) holds this machine's name, user or HOME.
  # The caller's real HOME (the one the picture must not hold), not the throwaway one set in the subshell.
  # shellcheck disable=SC2031
  python3 -I - "$out/brasa-window-$lang.png" "$(hostname)" "$(id -un)" "${HOME:-}" <<'PY' \
    || { rm -f "$out/brasa-window-$lang.png"; echo "brasa-window-$lang.png carries personal data: not published." >&2; exit 1; }
import struct, sys
path, *secrets = sys.argv[1:]
data = open(path, "rb").read()
pos, meta = 8, b""
while pos + 8 <= len(data):
    size, kind = struct.unpack(">I4s", data[pos:pos + 8])
    if kind != b"IDAT":
        meta += data[pos + 8:pos + 8 + size]
    pos += 12 + size
bad = [s for s in secrets if len(s) >= 3 and s.encode() in meta]
sys.exit(1 if bad else 0)
PY
  convert "$out/brasa-window-$lang.png" -crop 1100x576+0+0 +repage -strip "$out/brasa-og-$lang.png"
  echo "Wrote $out/brasa-window-$lang.png and brasa-og-$lang.png"
done
