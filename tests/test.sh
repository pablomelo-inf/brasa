#!/usr/bin/env bash
# Tests for bin/tm. Runs in a throwaway HOME and tmux socket directory,
# so it never touches the real sessions or dotfiles. Every fixed bug keeps a test here.
# Network tests (plugin install, pinned commits, save/restore): RUN_NETWORK=1 tests/test.sh
# `cond && ok ... || fail ...` is safe here: ok only echoes, so it never fails and trips the `||`.
# shellcheck disable=SC2015,SC2016,SC2088,SC2329 # &&/|| as above; literal $ in patterns; helpers run via eval/q
set -u

REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# No dots in the path: tmux rewrites "." and ":" inside session names.
WORK=$(mktemp -d /tmp/tmguiaXXXXXX)
export HOME="$WORK/home" TMUX_TMPDIR="$WORK/tmux" XDG_DATA_HOME="$WORK/home/.local/share" XDG_CONFIG_HOME="$WORK/home/.config"
mkdir -p "$HOME" "$TMUX_TMPDIR" "$WORK/bin"
# Ends the test's own tmux server through its socket (-S wins over any inherited $TMUX: never the real one).
kill_tmux() { tmux -S "${1:-$TMUX_TMPDIR}/tmux-$(id -u)/default" kill-server 2>/dev/null; }
# Nothing from the real terminal may leak in: tm open would pick it and open real windows.
# TMUX_PLUGIN_MANAGER_PATH too: run inside a real tmux, it points TPM at the real ~/.tmux/plugins.
unset TMUX TMUX_PANE TMUX_PLUGIN_MANAGER_PATH TM_TERMINAL KITTY_WINDOW_ID KITTY_LISTEN_ON WEZTERM_PANE KONSOLE_VERSION GNOME_TERMINAL_SCREEN
trap 'kill_tmux; rm -rf "$WORK"' EXIT

fails=0
ok()   { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; fails=$((fails + 1)); }
check() { # check "description" command...
  local d=$1; shift
  if "$@" >/dev/null 2>&1; then ok "$d"; else fail "$d"; fi
}
tm() { "$REPO/bin/tm" "$@"; }
q() { "$@" >/dev/null 2>&1; }  # quiet
wait_for() { # wait_for "shell condition" (up to 10 s)
  local _
  for _ in $(seq 100); do eval "$1" && return 0; sleep 0.1; done
  return 1
}
# A stub program that logs its arguments, one call per line, to $WORK/NAME.log.
stub() { printf '#!/bin/sh\necho "$*" >> "%s/%s.log"\n' "$WORK" "$1" > "$WORK/bin/$1"; chmod +x "$WORK/bin/$1"; }
# A real client on a session, so it counts as "in use". script gives it a terminal;
# the sleep keeps its stdin open (EOF would end it).
attach_client() { sleep 60 | script -qfc "tmux attach -t '=$1'" /dev/null >/dev/null 2>&1 & }
attached() { [ "$(tmux display -p -t "=$1:" '#{session_attached}' 2>/dev/null)" -gt 0 ] 2>/dev/null; }
# Runs tm as if typed inside a pane of SESSION (TMUX/TMUX_PANE set like tmux does).
tm_inside() { local s=$1; shift
  TMUX="$(tmux display -p -t "=$s:" '#{socket_path},0,#{session_id}')" TMUX_PANE="$(tmux display -p -t "=$s:" '#{pane_id}')" tm "$@"; }

# --- help and the command list ---------------------------------------------
check "help runs" tm help
check "version runs" tm version
commands=$(tm _commands)
[ -n "$commands" ] && ok "commands: $(echo "$commands" | tr '\n' ' ')" || fail "no commands listed"
# Every listed command is in the help and handled by the dispatcher (and the other way round).
for c in $commands; do
  tm help | grep -q "^  $c " || fail "help misses $c"
  grep -qE "^  ($c|$c\|[^)]*)\) " "$REPO/bin/tm" || fail "dispatcher misses $c"
done
handled=$(sed -n 's/^  \([a-z-]*\)[|)].*/\1/p' "$REPO/bin/tm" | grep -v '^_' | sort -u)
[ "$handled" = "$(echo "$commands" | sort -u)" ] && ok "help, completion and dispatcher list the same commands" \
  || fail "command lists differ: $(diff <(echo "$handled") <(echo "$commands" | sort -u) | tr '\n' ' ')"
q tm nope && fail "unknown command should fail" || ok "unknown command fails"
[ "$(tm </dev/null)" = "$(tm help)" ] && ok "tm with no arguments and no terminal shows the help" || fail "tm alone did not show the help"

# TPM must be pinned before anything executes it (source-file loads it).
body=$(sed -n '/^cmd_plugins()/,/^}/p' "$REPO/bin/tm")
pin_line=$(echo "$body" | grep -n 'pin "$PLUGINS/tpm"' | head -1 | cut -d: -f1)
run_line=$(echo "$body" | grep -n 'source-file' | head -1 | cut -d: -f1)
[ -n "$pin_line" ] && [ -n "$run_line" ] && [ "$pin_line" -lt "$run_line" ] \
  && ok "plugins: TPM is pinned before it runs" || fail "plugins: TPM runs before being pinned"

# --- the old make alias is pointed to the new tm ----------------------------
out=$(make --no-print-directory -C "$REPO" attach work 2>&1)
echo "$out" | grep -q 'now a command of bin/tm' && ok "make attach (old alias): explains the move" || fail "make attach: no hint"

# --- names are data: commands, spaces, ; and $() ------------------------------
q tm create clean; q tm create other
q tm kill clean
{ ! tmux has-session -t =clean 2>/dev/null && tmux has-session -t =other 2>/dev/null; } \
  && ok "kill clean: a session named like a command is just a name" || fail "kill clean: wrong result"
q tm kill other

q tm create "a b;touch $WORK/pwned"
[ ! -e "$WORK/pwned" ] && ok "create: ; in name is not executed" || fail "create: ; in name was executed"
tmux has-session -t "=a b;touch $WORK/pwned" 2>/dev/null && ok "create: odd name kept as is" || fail "create: odd name not kept"
# shellcheck disable=SC2016 # the literal $() is the point of the test
q tm rename "a b;touch $WORK/pwned" '$(touch '"$WORK"'/pwned2) x'
[ ! -e "$WORK/pwned2" ] && ok "rename: \$() in new name is not executed" || fail "rename: \$() in new name was executed"
q tm detach "x; touch $WORK/pwned3"
[ ! -e "$WORK/pwned3" ] && ok "detach: ; in name is not executed" || fail "detach: ; in name was executed"
q tm create -x
tmux has-session -t =-x 2>/dev/null && ok "create: a name starting with - is a name, not an option" || fail "create: -x not created"
kill_tmux

q tm create work
q tm create work && fail "create: a second create should fail" || ok "create: refuses an existing name"
q tm kill work
tmux has-session -t =work 2>/dev/null && fail "kill: session still alive" || ok "kill removes the session"
q tm kill && fail "kill without a name should fail" || ok "kill: missing name fails"

# tmux turns "." into "_": create reports the real name, and attach finds it.
out=$(tm create a.b 2>&1)
echo "$out" | grep -q "'a_b' created" && tmux has-session -t =a_b 2>/dev/null \
  && ok "create a.b: reports the name tmux used (a_b)" || fail "create a.b: $out"

# create/attach NAME DIR: the session starts in DIR.
mkdir -p "$WORK/proj dir"
q tm create proj "$WORK/proj dir"
[ "$(tmux display -p -t =proj: '#{pane_current_path}')" = "$WORK/proj dir" ] && ok "create NAME DIR: starts in DIR" || fail "create NAME DIR: wrong folder"
q tm create nodir "$WORK/missing" && fail "create with a missing DIR should fail" || ok "create: missing DIR fails"
kill_tmux

# --- exact targets: "pro" must never pick "projeto" by prefix ---------------
q tm create projeto
q tm kill pro; q tm rename pro x; q tm detach pro
tmux has-session -t =projeto 2>/dev/null && ok "kill/rename/detach: no prefix match" || fail "hit 'projeto' via prefix 'pro'"
kill_tmux

# --- clean, attach inside tmux (needs a real client) ------------------------
q tm create "a b"; q tm create busy
attach_client busy
if wait_for "attached busy"; then
  q tm clean
  ! tmux has-session -t "=a b" 2>/dev/null && ok "clean: kills a free session with a space in its name" || fail "clean: skipped 'a b'"
  tmux has-session -t =busy 2>/dev/null && ok "clean: keeps sessions in use" || fail "clean: killed a session in use"

  # Inside tmux, attach switches the current client instead of nesting one.
  q tm create other
  q tm_inside busy attach other
  attached other && ok "attach inside tmux: switches the client" || fail "attach inside tmux: did not switch"
  q tm_inside other attach brand-new "$WORK/proj dir"
  { attached brand-new && [ "$(tmux display -p -t =brand-new: '#{pane_current_path}')" = "$WORK/proj dir" ]; } \
    && ok "attach inside tmux: creates a missing session in DIR and switches" || fail "attach inside tmux: missing session not created"
else
  fail "could not attach a test client (is 'script' installed?)"
fi
kill_tmux

# --- open: terminals are stubbed and log their arguments --------------------
stub gnome-terminal; stub xfce4-terminal; stub xterm
q tm create oa; q tm create "o b"; q tm create busy
attach_client busy
wait_for "attached busy" || fail "open: test client did not attach"
TM_TERMINAL="$WORK/bin/gnome-terminal" q tm open
log=$WORK/gnome-terminal.log
# Order follows "tmux ls" (alphabetical): only the first call opens a window.
{ [ "$(wc -l < "$log")" = 2 ] && head -1 "$log" | grep -q -- '^--window ' && [ "$(grep -c -- '^--tab ' "$log")" = 1 ] \
  && grep -qx -- '--[a-z]* -- env -u TMUX -u TMUX_PANE tmux attach-session -t =oa' "$log" \
  && grep -qx -- '--[a-z]* -- env -u TMUX -u TMUX_PANE tmux attach-session -t =o b' "$log"; } \
  && ok "open: free sessions only, first in a window, the rest in tabs, TMUX unset" || fail "open: wrong calls: $(tr '\n' '|' < "$log")"
: > "$log"; TM_TERMINAL="$WORK/bin/gnome-terminal" q tm open --all
[ "$(wc -l < "$log")" = 3 ] && grep -q '=busy$' "$log" && ok "open --all: includes sessions in use" || fail "open --all: $(tr '\n' '|' < "$log")"
: > "$log"; TM_TERMINAL="$WORK/bin/gnome-terminal" q tm open "o b"
[ "$(cat "$log")" = "--window -- env -u TMUX -u TMUX_PANE tmux attach-session -t =o b" ] && ok "open NAME: only that session" || fail "open NAME: $(cat "$log")"
TM_TERMINAL="$WORK/bin/gnome-terminal" q tm open nope && fail "open: a missing session should fail" || ok "open: missing session fails"
TM_TERMINAL="$WORK/bin/xfce4-terminal" q tm open oa
grep -qx -- '--window -x env -u TMUX -u TMUX_PANE tmux attach-session -t =oa' "$WORK/xfce4-terminal.log" \
  && ok "open: xfce4-terminal" || fail "open: xfce4-terminal wrong call"
TM_TERMINAL="$WORK/bin/xterm" q tm open oa
wait_for "[ -s '$WORK/xterm.log' ]"
grep -qx -- '-e env -u TMUX -u TMUX_PANE tmux attach-session -t =oa' "$WORK/xterm.log" \
  && ok "open: any other terminal gets -e COMMAND" || fail "open: generic terminal wrong call"
TM_TERMINAL=no-such-terminal q tm open oa && fail "open: a missing terminal should fail" || ok "open: missing terminal fails"
kill_tmux

# --- kill-all asks first ----------------------------------------------------
q tm create keep
echo n | q tm kill-all
tmux has-session -t =keep 2>/dev/null && ok "kill-all: 'n' keeps everything" || fail "kill-all: killed without confirmation"
echo | q tm kill-all
tmux has-session -t =keep 2>/dev/null && ok "kill-all: Enter cancels" || fail "kill-all: Enter killed everything"
echo y | q tm kill-all
tmux has-session -t =keep 2>/dev/null && fail "kill-all: 'y' did not kill" || ok "kill-all: 'y' kills everything"

# --- conf: link, idempotent, never overwrites a backup ----------------------
# _configured tells the brasa window whether to open its setup assistant: yes until conf ran.
out=$(tm _configured 2>&1) && fail "_configured: yes before conf" \
  || { [ -z "$out" ] && ok "_configured: no before conf, silently" || fail "_configured: said $out"; }
q tm conf
tm _configured && ok "_configured: yes after conf" || fail "_configured: no after conf"
[ "$(readlink -f "$HOME/.tmux.conf")" = "$REPO/tmux.conf" ] && ok "conf links tmux.conf" || fail "conf link wrong"
q tm conf
[ ! -e "$HOME/.tmux.conf.bak" ] && ok "conf is idempotent (no .bak)" || fail "conf made a .bak on 2nd run"
rm "$HOME/.tmux.conf"; echo mine > "$HOME/.tmux.conf"; echo old-backup > "$HOME/.tmux.conf.bak"
q tm conf
{ [ "$(cat "$HOME/.tmux.conf.bak")" = old-backup ] && [ "$(cat "$HOME"/.tmux.conf.bak.* 2>/dev/null)" = mine ]; } \
  && ok "conf: keeps the older .bak, saves the new one aside" || fail "conf: overwrote an older .bak"
rm -f "$HOME"/.tmux.conf.bak.*

# --- link: tm in ~/.local/bin, completions, old alias removed ---------------
printf '%s\n' "export FOO=1" "alias tm='make --no-print-directory -C \"/old/place\"'" "alias ll='ls -l'" > "$HOME/.bashrc"
q tm link; q tm link
[ "$(readlink -f "$HOME/.local/bin/tm")" = "$REPO/bin/tm" ] && ok "link: ~/.local/bin/tm points to the repo" || fail "link: tm not linked"
[ "$(readlink -f "$XDG_DATA_HOME/bash-completion/completions/tm")" = "$REPO/completions/tm.bash" ] \
  && ok "link: bash completion installed" || fail "link: bash completion missing"
{ ! grep -q "^alias tm=" "$HOME/.bashrc" && grep -q "^export FOO=1$" "$HOME/.bashrc" && grep -q "^alias ll=" "$HOME/.bashrc"; } \
  && ok "link: removes only the old make alias from ~/.bashrc" || fail "link: ~/.bashrc edited wrongly"
grep -q "^alias tm='make" "$HOME/.bashrc.tm-backup" && ok "link: ~/.bashrc backup kept" || fail "link: no ~/.bashrc backup"
echo "not mine" > "$WORK/other"; rm "$HOME/.local/bin/tm"; cp "$WORK/other" "$HOME/.local/bin/tm"
q tm link && fail "link: should refuse to replace a real file" || ok "link: leaves a foreign ~/.local/bin/tm alone"
rm "$HOME/.local/bin/tm"; q tm link

# --- completion -------------------------------------------------------------
export PATH="$HOME/.local/bin:$PATH"
q tm create "a b"; q tm create abc
comp() { bash -c 'source "$1"; shift; COMP_WORDS=("$@"); COMP_CWORD=$(( $# - 1 )); _tm; printf "%s\n" "${COMPREPLY[@]}"' _ "$REPO/completions/tm.bash" "$@"; }
[ "$(comp tm att)" = attach ] && ok "bash completion: commands" || fail "bash completion: commands ($(comp tm att))"
[ "$(comp tm kill a | sort | tr '\n' ' ')" = 'a\ b abc ' ] && ok "bash completion: session names, spaces escaped" || fail "bash completion: sessions ($(comp tm kill a | tr '\n' ' '))"
[ "$(comp tm open --a)" = --all ] && ok "bash completion: open --all" || fail "bash completion: open flags"
for s in bash zsh fish; do [ -n "$(tm completion $s)" ] || fail "completion $s printed nothing"; done
q tm completion tcsh && fail "completion: unknown shell should fail" || ok "completion: prints bash/zsh/fish, refuses others"
if command -v zsh >/dev/null; then check "zsh completion parses" zsh -n "$REPO/completions/_tm"; fi
if command -v fish >/dev/null; then check "fish completion parses" fish -n "$REPO/completions/tm.fish"; fi
kill_tmux

# --- boot: a copy of the unit with this machine's tmux path ----------------
# systemctl/loginctl are stubbed: CI has no user systemd, and we only check what lands on disk.
printf '#!/bin/sh\nexit 0\n' | tee "$WORK/bin/systemctl" > "$WORK/bin/loginctl"
chmod +x "$WORK/bin/systemctl" "$WORK/bin/loginctl"
mkdir -p "$HOME/.tmux/plugins/tmux-resurrect"
unit="$HOME/.config/systemd/user/tmux.service"
mkdir -p "$(dirname "$unit")" && ln -s "$REPO/tmux.service" "$unit"   # an old install: a link to the repo
PATH="$WORK/bin:$PATH" q tm boot
{ [ -f "$unit" ] && [ ! -L "$unit" ] && grep -q "exec $(command -v tmux) new-session -d'$" "$unit" && ! grep -q @TMUX@ "$unit"; } \
  && ok "boot: unit is a plain copy with this tmux's path" || fail "boot: wrong unit"
[ "$(stat -c %a "$unit")" = 644 ] && ok "boot: unit is 644" || fail "boot: unit mode $(stat -c %a "$unit")"

# --- doctor -----------------------------------------------------------------
out=$(PATH="$WORK/bin:$PATH" tm doctor 2>&1)
{ echo "$out" | grep -q "ok    ~/.tmux.conf -> repo" && echo "$out" | grep -q "ok    ~/.local/bin/tm -> repo" \
  && echo "$out" | grep -q "FAIL  plugins not installed"; } \
  && ok "doctor: reports what is set up and what is not" || fail "doctor output: $out"
PATH="$WORK/bin:$PATH" q tm doctor && fail "doctor: should fail while something is wrong" || ok "doctor: exit status 1 on FAIL"
# Installed twice (package and repository): ~/.local/bin wins, and apt upgrade then seems to do nothing.
mkdir -p "$WORK/sys" && : > "$WORK/sys/package-mode"
out=$(PATH="$WORK/bin:$PATH" BRASA_SYSTEM_SHARE="$WORK/sys" tm doctor 2>&1)
echo "$out" | grep -q "warn  installed twice" && ok "doctor: warns that the package is also installed" || fail "doctor, two installs: $out"
out=$(PATH="$WORK/bin:$PATH" BRASA_SYSTEM_SHARE="$WORK/none" tm doctor 2>&1)
echo "$out" | grep -q "installed twice" && fail "doctor, one install: $out" || ok "doctor: one installation, no warning"

# --- uninstall undoes setup, keeps data -------------------------------------
echo old-conf > "$HOME/.tmux.conf.bak"
mkdir -p "$XDG_DATA_HOME/tmux/resurrect"; echo save > "$XDG_DATA_HOME/tmux/resurrect/last"
echo n | PATH="$WORK/bin:$PATH" q tm uninstall
[ -L "$HOME/.local/bin/tm" ] && ok "uninstall: 'n' cancels" || fail "uninstall: 'n' removed things"
echo y | PATH="$WORK/bin:$PATH" q tm uninstall
{ [ ! -e "$unit" ] && [ ! -e "$HOME/.local/bin/tm" ] && [ ! -e "$XDG_DATA_HOME/bash-completion/completions/tm" ] \
  && [ "$(cat "$HOME/.tmux.conf")" = old-conf ] && [ -f "$XDG_DATA_HOME/tmux/resurrect/last" ] && [ -d "$HOME/.tmux/plugins" ]; } \
  && ok "uninstall: removes unit and links, restores the old conf, keeps plugins and saves" || fail "uninstall: wrong result"
rm -rf "$HOME/.tmux" "$HOME/.tmux.conf" "$XDG_DATA_HOME/tmux"
q tm conf; q tm link

# --- ui-install: downloads the pinned brasa window, refuses a changed one -----
# A copy of tm pinned to a fake local release (file://), so no network. Its repo is not the one linked
# in ~/.local/bin, so its uninstall below leaves those links alone.
case $(uname -m) in aarch64 | arm64) ui_arch=aarch64 ;; *) ui_arch=x86_64 ;; esac
mkdir -p "$WORK/pin/bin" "$WORK/pin/ui/icons" "$WORK/rel/v9.9.9"
cp "$REPO/ui/icons/brasa.svg" "$WORK/pin/ui/icons/"
ui_file="$WORK/rel/v9.9.9/brasa-$ui_arch-linux"
printf '#!/bin/sh\necho fake brasa\n' > "$ui_file"
ui_sha=$(sha256sum < "$ui_file" | cut -d' ' -f1)
pin_tm() { # pin_tm VERSION SHA: writes the pinned copy
  sed -e "s|^UI_VERSION=.*|UI_VERSION=$1|" -e "s|^UI_SHA256_X86_64=.*|UI_SHA256_X86_64=$2|" \
    -e "s|^UI_SHA256_AARCH64=.*|UI_SHA256_AARCH64=$2|" -e "s|^UI_BASE=.*|UI_BASE=file://$WORK/rel|" \
    "$REPO/bin/tm" > "$WORK/pin/bin/tm"
  chmod +x "$WORK/pin/bin/tm"
}
pt() { "$WORK/pin/bin/tm" "$@"; }
ui_dest="$HOME/.local/bin/brasa"
ui_desktop="$HOME/.local/share/applications/brasa.desktop"
ui_icon="$HOME/.local/share/icons/hicolor/scalable/apps/brasa.svg"
leftovers() { find "$HOME/.local/bin" -name '.brasa.*' | grep -q .; }

pin_tm "" ""
out=$(pt ui-install 2>&1) && fail "ui-install: should refuse with nothing pinned" \
  || { echo "$out" | grep -q 'no prebuilt brasa pinned' && ok "ui-install: nothing pinned, says to build it" || fail "ui-install: message ($out)"; }
pin_tm 9.9.9 "$ui_sha"
# The terminal screen of 2.2 (brasa-ui) is replaced by the window: installing removes it.
printf '#!/bin/sh\n' > "$HOME/.local/bin/brasa-ui"
q pt ui-install && [ -x "$ui_dest" ] && cmp -s "$ui_file" "$ui_dest" && ! leftovers \
  && ok "ui-install: downloads the pinned brasa into ~/.local/bin" || fail "ui-install: not installed right"
[ ! -e "$HOME/.local/bin/brasa-ui" ] && ok "ui-install: removes the old terminal screen (brasa-ui)" || fail "ui-install: left brasa-ui"
grep -qx "Exec=\"$WORK/pin/bin/tm\" ui" "$ui_desktop" 2>/dev/null && grep -qx 'Icon=brasa' "$ui_desktop" \
  && grep -qx 'Type=Application' "$ui_desktop" && grep -qx 'Name=Brasa' "$ui_desktop" \
  && grep -qx 'StartupWMClass=brasa' "$ui_desktop" \
  && ok "ui-install: adds brasa to the applications menu, opening through this tm" || fail "ui-install: menu entry ($(cat "$ui_desktop" 2>&1))"
cmp -s "$REPO/ui/icons/brasa.svg" "$ui_icon" && ok "ui-install: installs the brasa icon" || fail "ui-install: icon missing"
pt ui-install | grep -q 'already installed' && ok "ui-install: second run sees it is up to date" || fail "ui-install: downloaded again"
pt doctor 2>/dev/null | grep -q "ok    brasa (tm ui): $ui_dest" && ok "doctor: brasa installed and pinned" || fail "doctor: brasa not reported ok"
echo '# changed' >> "$ui_dest"
pt doctor 2>/dev/null | grep -q 'brasa differs from the pinned 9.9.9' && ok "doctor: notices a brasa that differs from the pin" || fail "doctor: missed a changed brasa"
rm -f "$ui_dest"
echo '# tampered' >> "$ui_file"
out=$(pt ui-install 2>&1) && fail "ui-install: should refuse a file that does not match its SHA256" \
  || { echo "$out" | grep -q 'does not match its pinned SHA256' && [ ! -e "$ui_dest" ] && ! leftovers \
    && ok "ui-install: refuses a changed download, installs nothing, leaves no temp file" || fail "ui-install: tampered file ($out)"; }
rm -f "$ui_file"
out=$(pt ui-install 2>&1) && fail "ui-install: should fail when the download fails" \
  || { echo "$out" | grep -q 'Download failed' && ! leftovers && ok "ui-install: a failed download leaves nothing" || fail "ui-install: failed download ($out)"; }
printf '#!/bin/sh\necho riscv64\n' > "$WORK/bin/uname"; chmod +x "$WORK/bin/uname"
out=$(PATH="$WORK/bin:$PATH" pt ui-install 2>&1) && fail "ui-install: should refuse an unknown CPU" \
  || { echo "$out" | grep -q 'No prebuilt brasa for riscv64' && ok "ui-install: unknown CPU, says to build it" || fail "ui-install: unknown CPU ($out)"; }
rm -f "$WORK/bin/uname"
# uninstall removes the downloaded file and its menu entry, but never a link someone put there (to a build, say).
printf '#!/bin/sh\n' > "$ui_dest"
echo y | q pt uninstall
[ ! -e "$ui_dest" ] && [ ! -e "$ui_desktop" ] && [ ! -e "$ui_icon" ] \
  && ok "uninstall: removes brasa, its menu entry and icon" || fail "uninstall: kept brasa files"
ln -s "$WORK/bin/fake-ui" "$ui_dest"
echo y | q pt uninstall
[ -L "$ui_dest" ] && ok "uninstall: keeps a brasa link it did not make" || fail "uninstall: removed a link it did not make"
rm -f "$ui_dest"
[ -L "$HOME/.local/bin/tm" ] && ok "ui-install tests left the real tm link alone" || { fail "tm link lost"; q tm link; }

kill_tmux

# --- package mode: tm run from a .deb (/usr/share/brasa), nothing from the network ----------------
# A copy of the repo with the marker the package carries and the three plugins as the package has them:
# plain folders (fakes) with a .brasa-commit file naming the commit they are. git is only used here to make
# those commits; in tm's own runs it is replaced by a stub that logs any call and fails: package mode must
# need neither git nor the network. Its own HOME and tmux server.
if command -v git >/dev/null; then
  g() { git -c user.name=t -c user.email=t@t -c init.defaultBranch=main "$@"; }
  pkg="$WORK/pkg-share"; ph="$WORK/pkg-home"
  mkdir -p "$pkg/ui" "$pkg/plugins" "$ph"
  cp -r "$REPO/bin" "$REPO/completions" "$REPO/tmux.conf" "$REPO/tmux.service" "$pkg/"
  cp -r "$REPO/ui/icons" "$pkg/ui/"
  : > "$pkg/package-mode"
  for n in tpm tmux-resurrect tmux-continuum; do
    mkdir -p "$pkg/plugins/$n/bin"
    printf '#!/bin/sh\nexit 0\n' | tee "$pkg/plugins/$n/$n" > "$pkg/plugins/$n/tpm"
    # TPM's installer only counts a folder as installed when "git remote" works in it: it would try to clone.
    printf '#!/bin/sh\necho called >> "%s/tpm-install.log"\nexit 1\n' "$WORK" > "$pkg/plugins/$n/bin/install_plugins"
    chmod +x "$pkg/plugins/$n/$n" "$pkg/plugins/$n/bin/install_plugins" "$pkg/plugins/$n/tpm"
    q g -C "$pkg/plugins/$n" init; q g -C "$pkg/plugins/$n" add -A; q g -C "$pkg/plugins/$n" commit -m "$n"
  done
  mkdir -p "$pkg/plugins/tmux-resurrect/scripts"; printf '#!/bin/sh\n' > "$pkg/plugins/tmux-resurrect/scripts/save.sh"
  chmod +x "$pkg/plugins/tmux-resurrect/scripts/save.sh"; q g -C "$pkg/plugins/tmux-resurrect" add -A
  q g -C "$pkg/plugins/tmux-resurrect" commit -m scripts
  sha_of_plugin() { git -C "$pkg/plugins/$1" rev-parse HEAD; }
  sed -i -e "s/^TPM_SHA=.*/TPM_SHA=$(sha_of_plugin tpm)/" -e "s/^RESURRECT_SHA=.*/RESURRECT_SHA=$(sha_of_plugin tmux-resurrect)/" \
    -e "s/^CONTINUUM_SHA=.*/CONTINUUM_SHA=$(sha_of_plugin tmux-continuum)/" "$pkg/bin/tm"
  for n in tpm tmux-resurrect tmux-continuum; do
    sha_of_plugin "$n" > "$pkg/plugins/$n/.brasa-commit"; rm -rf "$pkg/plugins/$n/.git"
  done
  mkdir -p "$WORK/nogit"
  printf '#!/bin/sh\necho "$*" >> "%s/nogit.log"\nexit 1\n' "$WORK" > "$WORK/nogit/git"; chmod +x "$WORK/nogit/git"
  pk() { env HOME="$ph" XDG_DATA_HOME="$ph/.local/share" XDG_CONFIG_HOME="$ph/.config" TMUX_TMPDIR="$WORK/pkg-tmux" \
    PATH="$WORK/nogit:$WORK/bin:$PATH" "$pkg/bin/tm" "$@"; }
  mkdir -p "$WORK/pkg-tmux"

  out=$(pk update 2>&1) && fail "package: update should refuse" \
    || { echo "$out" | grep -qi 'apt' && ok "package: update says updates come through APT" || fail "package: update message ($out)"; }
  out=$(pk ui-install 2>&1) && echo "$out" | grep -qi 'package' && [ ! -e "$ph/.local/bin/brasa" ] \
    && ok "package: ui-install has nothing to download (brasa comes with it)" || fail "package: ui-install ($out)"
  out=$(pk link 2>&1) && echo "$out" | grep -qi 'package' && [ ! -e "$ph/.local/bin/tm" ] \
    && ok "package: link leaves ~/.local/bin alone (tm is in /usr/bin)" || fail "package: link ($out)"
  out=$(pk setup 2>&1) && ok "package: setup runs with no network" || fail "package: setup ($out)"
  [ "$(readlink "$ph/.tmux.conf")" = "$pkg/tmux.conf" ] && pk _configured && ok "package: ~/.tmux.conf points into the package, _configured says yes" \
    || fail "package: conf link ($(readlink "$ph/.tmux.conf"))"
  for n in tpm:TPM tmux-resurrect:RESURRECT tmux-continuum:CONTINUUM; do
    want=$(sed -n "s/^${n#*:}_SHA=//p" "$pkg/bin/tm")
    [ "$(cat "$ph/.tmux/plugins/${n%%:*}/.brasa-commit" 2>/dev/null)" = "$want" ] && [ -x "$ph/.tmux/plugins/${n%%:*}/tpm" ] \
      && ok "package: ${n%%:*} copied from the package at its pinned commit" || fail "package: ${n%%:*} not at $want"
  done
  [ "$(stat -c %a "$ph/.local/share/tmux/resurrect")" = 700 ] && ok "package: saves folder is 700" || fail "package: saves folder mode"
  # After an APT upgrade the pinned commits change: a copy on an older commit is replaced by the package's, and
  # so is a folder from an earlier clone install (a git repo, with no marker).
  want=$(sed -n 's/^RESURRECT_SHA=//p' "$pkg/bin/tm"); res="$ph/.tmux/plugins/tmux-resurrect"
  echo 0000000000000000000000000000000000000000 > "$res/.brasa-commit"
  q pk plugins && [ "$(cat "$res/.brasa-commit")" = "$want" ] \
    && ok "package: a copy on an older commit is replaced by the package's" || fail "package: stale plugin copy kept"
  rm -rf "$res"; q g -C "$ph/.tmux/plugins" init tmux-resurrect; q g -C "$res" commit --allow-empty -m earlier-clone
  q pk plugins && [ "$(cat "$res/.brasa-commit")" = "$want" ] && [ ! -e "$res/.git" ] \
    && ok "package: a folder from an earlier clone install is replaced too" || fail "package: earlier clone kept"
  out=$(pk doctor 2>&1)
  { echo "$out" | grep -q "ok    plugins on the pinned commits" && ! echo "$out" | grep -q "FAIL  tm is not installed in ~/.local/bin" \
    && echo "$out" | grep -q "ok    tm from the package"; } \
    && ok "package: doctor is happy without ~/.local/bin/tm" || fail "package: doctor ($out)"
  mkdir -p "$ph/.local/bin" && : > "$ph/.local/bin/brasa" && chmod +x "$ph/.local/bin/brasa"
  out=$(pk doctor 2>&1); rm "$ph/.local/bin/brasa"
  echo "$out" | grep -q "warn  installed twice.*$ph/.local/bin/brasa" && ok "package: doctor warns about a brasa of ~/.local/bin that hides the package's" || fail "package: doctor, two installs ($out)"
  printf '#!/bin/sh\necho another program\n' > "$ph/.local/bin/tm"; chmod +x "$ph/.local/bin/tm"
  out=$(pk doctor 2>&1)
  echo "$out" | grep -q "installed twice" && fail "package: doctor calls another program's tm a second Brasa ($out)" || ok "package: doctor leaves another program called tm alone"
  cp "$pkg/bin/tm" "$ph/.local/bin/tm"; out=$(pk doctor 2>&1); rm "$ph/.local/bin/tm"
  echo "$out" | grep -q "warn  installed twice.*$ph/.local/bin/tm" && ok "package: doctor warns about a tm of ~/.local/bin that hides the package's" || fail "package: doctor, second tm ($out)"
  [ ! -e "$WORK/tpm-install.log" ] && ok "package: TPM's installer is not run (the plugins are already in place)" || fail "package: TPM's installer ran"
  [ ! -e "$WORK/nogit.log" ] && ok "package: git was never run" || fail "package: git was run: $(cat "$WORK/nogit.log")"
  echo y | q pk uninstall
  [ ! -e "$ph/.tmux.conf" ] && [ -d "$ph/.tmux/plugins/tpm" ] && ok "package: uninstall removes the conf link, keeps the plugins" || fail "package: uninstall"
  kill_tmux "$WORK/pkg-tmux"
fi

# --- pre-push hook: no personal data or secrets in a push -------------------
if command -v git >/dev/null; then
  g() { git -c user.name=t -c user.email=hook-test@example.org -c init.defaultBranch=main "$@"; }
  q g init -q --bare "$WORK/hook-remote.git"
  q g init -q "$WORK/hook"
  q git -C "$WORK/hook" config core.hooksPath "$REPO/.githooks"
  q git -C "$WORK/hook" remote add origin "$WORK/hook-remote.git"
  hook_push() { # hook_push FILE-CONTENT: commits it and pushes; status of the push
    printf '%s\n' "$1" > "$WORK/hook/f"; q g -C "$WORK/hook" add f; q g -C "$WORK/hook" commit -qm change
    git -C "$WORK/hook" push -q origin HEAD:main >/dev/null 2>&1
  }
  hook_push "nothing personal here" && ok "pre-push: a clean push goes through" || fail "pre-push: blocked a clean push"
  hook_push "log at $HOME/notes.txt" && fail "pre-push: let the home path through" || ok "pre-push: blocks this machine's home path"
  q git -C "$WORK/hook" reset -q --hard origin/main
  hook_push "see https://claude"".ai/artifact/abc" && fail "pre-push: let a claude.ai link through" || ok "pre-push: blocks claude.ai links"
  q git -C "$WORK/hook" reset -q --hard origin/main
  q tm create hookprivatesess
  hook_push "worked on hookprivatesess today" && fail "pre-push: let a running session's name through" || ok "pre-push: blocks names of the sessions running here"
  q tm kill hookprivatesess
  q git -C "$WORK/hook" reset -q --hard origin/main
  q tm create obs
  hook_push "jobs: the word obs inside jobs is fine" && ok "pre-push: whole words only (short names ignored)" || fail "pre-push: false positive on a common word"
  q tm kill obs
fi

# --- update: pulls and runs the new version -------------------------------
if command -v git >/dev/null; then
  g() { git -c user.name=t -c user.email=t@t -c init.defaultBranch=main -c advice.detachedHead=false "$@"; }
  mkdir -p "$WORK/up"
  cp -r "$REPO/bin" "$REPO/completions" "$REPO/tmux.conf" "$REPO/tmux.service" "$WORK/up/"
  q g -C "$WORK/up" init; q g -C "$WORK/up" add -A; q g -C "$WORK/up" commit -m one
  q g clone "$WORK/up" "$WORK/clone"
  echo "# new" >> "$WORK/up/tmux.conf"; q g -C "$WORK/up" commit -am two
  q "$WORK/clone/bin/tm" update
  [ "$(git -C "$WORK/clone" rev-parse HEAD)" = "$(git -C "$WORK/up" rev-parse HEAD)" ] && ok "update: pulls the repo" || fail "update: did not pull"
  echo "# local" >> "$WORK/clone/tmux.conf"; q g -C "$WORK/clone" commit -am local
  echo "# diverged" >> "$WORK/up/tmux.service"; q g -C "$WORK/up" commit -am three
  q "$WORK/clone/bin/tm" update && fail "update: a diverged repo should fail" || ok "update: refuses to merge (fast-forward only)"
fi

# --- save hook: claude panes get their own conversation, a missing folder is kept ------------
# A fake "claude" (not exec'd, so ps shows it as the pane's command) logs how it was started and,
# when $WORK/claude-id exists, writes the per-process file real claude keeps (~/.claude/sessions/PID.json).
mkdir -p "$WORK/fakebin" "$WORK/saves"
cat > "$WORK/fakebin/claude" <<EOS
#!/bin/sh
if [ -f "$WORK/claude-id" ]; then
  mkdir -p "\$HOME/.claude/sessions"
  printf '{"pid":%s,"sessionId":"%s","cwd":"/x"}' \$\$ "\$(cat "$WORK/claude-id")" > "\$HOME/.claude/sessions/\$\$.json"
fi
# Logged last: once the line is there, the session file is written too (the tests wait on it).
echo "argc:\$#" >> "$WORK/claude.log"
echo "args:\$*" >> "$WORK/claude.log"
sleep 600
EOS
chmod +x "$WORK/fakebin/claude"
kill_tmux
id_a=aaaaaaaa-1111-2222-3333-444444444444
echo "$id_a" > "$WORK/claude-id"
tmux new-session -d -s c1 -c "$WORK"
tmux send-keys -t =c1: "PATH='$WORK/fakebin':\$PATH claude --continue --model x" Enter
wait_for "grep -qx 'args:--continue --model x' '$WORK/claude.log' 2>/dev/null" || fail "save hook: fake claude 1 did not start"
# An ID that is not a plain UUID is never written into the save (it is typed into a shell on restore).
echo "x; touch $WORK/pwned4" > "$WORK/claude-id"
tmux new-session -d -s c2 -c "$WORK"
tmux send-keys -t =c2: "PATH='$WORK/fakebin':\$PATH claude" Enter
wait_for "grep -qx 'args:' '$WORK/claude.log' 2>/dev/null" || fail "save hook: fake claude 2 did not start"
wait_for "[ \$(ls '$HOME/.claude/sessions' | wc -l) = 2 ]"
rm -f "$WORK/claude-id"
# c8: resurrect reads its fields with IFS=tab, and bash merges runs of tabs: an empty pane title
# shifts every later field one place left (folder "1", command the pane's PID, full command empty).
id_c=cccccccc-1111-2222-3333-444444444444
echo "$id_c" > "$WORK/claude-id"
tmux new-session -d -s c8 -c "$WORK"
tmux send-keys -t =c8: "PATH='$WORK/fakebin':\$PATH claude --model y" Enter
wait_for "grep -qx 'args:--model y' '$WORK/claude.log' 2>/dev/null" || fail "save hook: fake claude 8 did not start"
rm -f "$WORK/claude-id"
wi() { tmux display -p -t "=$1:" '#{window_index} #{pane_index}'; }
T=$'\t'
printf '%s\n' "pane${T}c3${T}1${T}1${T}:*${T}1${T}t${T}:$WORK/gone\\ dir${T}1${T}bash${T}:" \
  "pane${T}c4${T}1${T}1${T}:*${T}1${T}t${T}:$WORK/gone2${T}1${T}bash${T}:" \
  "pane${T}c5${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}bash${T}:" \
  "pane${T}c9${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}claude${T}:claude --model z --resume $id_c" \
  "pane${T}c11${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}vim${T}:vim notes" > "$WORK/saves/old.txt"
ln -s old.txt "$WORK/saves/last"
read -r w1 p1 <<<"$(wi c1)"; read -r w2 p2 <<<"$(wi c2)"; read -r w8 p8 <<<"$(wi c8)"
printf '%s\n' "pane${T}c1${T}${w1}${T}1${T}:*${T}${p1}${T}${T}:$WORK${T}1${T}claude${T}:claude --continue --model x" \
  "pane${T}c2${T}${w2}${T}1${T}:*${T}${p2}${T}t${T}:$WORK${T}1${T}claude${T}:claude" \
  "pane${T}c3${T}1${T}1${T}:*${T}1${T}t${T}:$HOME${T}1${T}bash${T}:" \
  "pane${T}c4${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}bash${T}:" \
  "pane${T}c5${T}1${T}1${T}:*${T}1${T}t${T}:$HOME${T}1${T}bash${T}:" \
  "pane${T}c6${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}sh${T}:/bin/sh /opt/x/claude -c --resume=old" \
  "pane${T}c7${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}vim${T}:vim claude" \
  "pane${T}c8${T}${w8}${T}1${T}:*${T}${p8}${T}:$WORK${T}1${T}claude${T}$(tmux display -p -t =c8: '#{pane_pid}')${T}:" \
  "pane${T}c9${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}claude${T}:[claude] <defunct>" \
  "pane${T}c10${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}claude${T}:[claude] <defunct>" \
  "pane${T}c11${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}vim${T}:[vim] <defunct>" \
  "window${T}c1${T}1${T}:claude${T}1${T}:*${T}layout${T}:" "state${T}c1${T}" > "$WORK/saves/new.txt"
cp "$WORK/saves/new.txt" "$WORK/saves/orig.txt"
q tm _save-hook "$WORK/saves/new.txt"
line() { grep -P "^pane\t$1\t" "$WORK/saves/new.txt"; }
[ "$(line c1 | cut -f11)" = ":claude --model x --resume $id_a" ] && ok "save hook: claude saved as --resume ID, other args kept" \
  || fail "save hook: c1 is '$(line c1 | cut -f11)'"
[ "$(line c2 | cut -f11)" = ":claude --continue" ] && [ ! -e "$WORK/pwned4" ] \
  && ok "save hook: an ID that is not a UUID falls back to --continue" || fail "save hook: c2 is '$(line c2 | cut -f11)'"
# restore.sh reads the save the same way, so an empty title would shift the line there: it gets one.
[ -n "$(line c1 | cut -f7)" ] && [ "$(line c1 | cut -f8)" = ":$WORK" ] && [ "$(line c1 | awk -F'\t' '{print NF}')" = 11 ] \
  && ok "save hook: an empty pane title is filled in, fields in place" || fail "save hook: c1 is '$(line c1)'"
[ "$(line c8 | awk -F'\t' '{print NF}')" = 11 ] && [ -n "$(line c8 | cut -f7)" ] && [ "$(line c8 | cut -f8)" = ":$WORK" ] \
  && [ "$(line c8 | cut -f9)" = 1 ] && [ "$(line c8 | cut -f10)" = claude ] \
  && ok "save hook: a line shifted by an empty pane title is put back in place" || fail "save hook: c8 is '$(line c8)'"
[ "$(line c8 | cut -f11)" = ":claude --model y --resume $id_c" ] \
  && ok "save hook: the shifted line's command comes back from its PID (claude --resume ID)" || fail "save hook: c8 command is '$(line c8 | cut -f11)'"
[ "$(line c3 | cut -f8)" = ":$WORK/gone\\ dir" ] && ok "save hook: a pane that fell back to ~ keeps its missing folder" \
  || fail "save hook: c3 folder is '$(line c3 | cut -f8)'"
[ "$(line c4 | cut -f8)" = ":$WORK" ] && ok "save hook: a real change of folder is saved" || fail "save hook: c4 folder is '$(line c4 | cut -f8)'"
[ "$(line c5 | cut -f8)" = ":$HOME" ] && ok "save hook: moving to ~ is saved when the old folder still exists" \
  || fail "save hook: c5 folder is '$(line c5 | cut -f8)'"
[ "$(line c6 | cut -f11)" = ":claude --resume=old" ] && ok "save hook: claude run by an interpreter; a --resume without a known ID is kept" \
  || fail "save hook: c6 is '$(line c6 | cut -f11)'"
[ "$(line c7 | cut -f11)" = ":vim claude" ] && ok "save hook: 'vim claude' is not a claude pane" || fail "save hook: c7 is '$(line c7 | cut -f11)'"
# On shutdown claude can die before the save: ps shows it as "[claude] <defunct>" and the pane came back
# as a bare shell. It is still a claude pane; the previous save has its command (and its conversation).
[ "$(line c9 | cut -f11)" = ":claude --model z --resume $id_c" ] \
  && ok "save hook: a claude that died before the save keeps the previous save's command" || fail "save hook: c9 is '$(line c9 | cut -f11)'"
[ "$(line c10 | cut -f11)" = ":claude --continue" ] \
  && ok "save hook: a dead claude with no previous save comes back as claude --continue" || fail "save hook: c10 is '$(line c10 | cut -f11)'"
[ "$(line c11 | cut -f11)" = ":[vim] <defunct>" ] \
  && ok "save hook: a dead process that is not claude is left alone" || fail "save hook: c11 is '$(line c11 | cut -f11)'"
diff <(grep -v '^pane' "$WORK/saves/orig.txt") <(grep -v '^pane' "$WORK/saves/new.txt") >/dev/null \
  && ok "save hook: window and state lines untouched" || fail "save hook: changed other lines"
# What claude was given is typed into a shell on restore, and ps lost its quotes: only the options it starts with,
# from a known list and with plain values, may come back. A prompt, and anything after it, is dropped.
args_case() { # args_case "claude as ps shows it" "what the save must hold after claude"
  printf '%s\n' "pane${T}a1${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}claude${T}:$1" "state${T}a1${T}" > "$WORK/saves/args.txt"
  q tm _save-hook "$WORK/saves/args.txt"
  local got; got=$(head -n 1 "$WORK/saves/args.txt" | cut -f11)
  [ "$got" = ":claude $2" ] && ok "save hook: '$1' comes back as 'claude $2'" || fail "save hook: '$1' came back as '$got'"
}
args_case 'claude fix the build; touch pwned' '--continue'
args_case 'claude --model opus why does $(touch pwned) fail `id` > x' '--model opus --continue'
args_case 'claude explain the flag --dangerously-skip-permissions' '--continue'
args_case 'claude --model x;touch pwned' '--continue'
args_case 'claude --append-system-prompt be nice; touch pwned' '--continue'
args_case 'claude --dangerously-skip-permissions --permission-mode=plan --add-dir /srv/a do it' \
  '--dangerously-skip-permissions --permission-mode=plan --add-dir /srv/a --continue'
args_case 'claude -r --verbose' '-r --verbose'
args_case 'claude --resume a;touch pwned' '--continue'
args_case 'claude --resume=$(id)' '--continue'
args_case 'claude -c --model claude-opus-5-5[1m]' "--model 'claude-opus-5-5[1m]' --continue"
# --add-dir and --mcp-config take several values. ps does not show where they end and a prompt begins, so a further
# word comes back only if it names what the option takes: a folder or a file, seen from the pane's folder.
mkdir -p "$WORK/apps" "$WORK/lib"; : > "$WORK/a.json"; : > "$WORK/b.json"
args_case "claude --add-dir apps $WORK/lib --model opus" "--add-dir apps $WORK/lib --model opus --continue"
args_case 'claude --mcp-config a.json b.json --model opus' '--mcp-config a.json b.json --model opus --continue'
args_case 'claude --add-dir apps lib fix the build; touch pwned' '--add-dir apps lib --continue'
args_case 'claude --add-dir apps a.json --model opus' '--add-dir apps --continue'
args_case 'claude --mcp-config a.json lib' '--mcp-config a.json --continue'
args_case 'claude --add-dir=apps lib' '--add-dir=apps --continue'
args_case 'claude --model opus lib' '--model opus --continue'
# --debug takes its filter only with "=", and -d is its short form.
args_case 'claude --debug=mcp,startup --model opus' '--debug=mcp,startup --model opus --continue'
args_case 'claude -d --model opus' '-d --model opus --continue'
args_case 'claude --debug=$(touch pwned) --model opus' '--continue'
args_case 'claude --debug fix the build' '--debug --continue'
# With claude running, the hook reads its arguments one by one (/proc/PID/cmdline): nothing to guess. What needs it
# is quoted for the shell that types the line back; what quotes cannot hold safely in every shell is dropped.
mkdir -p "$WORK/my dir"
live_case() { # live_case 'arguments as typed in a shell' "what the save must hold after claude"
  tmux new-session -d -s live -c "$WORK"
  : > "$WORK/claude.log"
  tmux send-keys -t =live: "PATH='$WORK/fakebin':\$PATH claude $1" Enter
  wait_for "grep -q '^args:' '$WORK/claude.log'" || fail "live claude did not start: $1"
  local w p full got
  read -r w p <<<"$(wi live)"
  full=$(ps -o args= --ppid "$(tmux display -p -t =live: '#{pane_pid}')" | head -n 1)
  printf '%s\n' "pane${T}live${T}$w${T}1${T}:*${T}$p${T}t${T}:$WORK${T}1${T}claude${T}:$full" "state${T}live${T}" > "$WORK/saves/live.txt"
  q tm _save-hook "$WORK/saves/live.txt"
  got=$(head -n 1 "$WORK/saves/live.txt" | cut -f11)
  [ "$got" = ":claude $2" ] && ok "save hook, running: '$1' comes back as 'claude $2'" || fail "save hook, running: '$1' came back as '$got'"
  tmux kill-session -t =live
}
live_case "--add-dir 'my dir' lib --model opus" "--add-dir 'my dir' lib --model opus --continue"
live_case "--add-dir gone lib --verbose" "--add-dir gone lib --verbose --continue"
live_case "--model 'claude-opus-5-5[1m]'" "--model 'claude-opus-5-5[1m]' --continue"
live_case "--verbose 'fix the build; touch pwned'" "--verbose --continue"
live_case "--model 'x;touch pwned'" "--model 'x;touch pwned' --continue"
live_case "--debug='!mcp,!hooks' --model opus" "'--debug=!mcp,!hooks' --model opus --continue"
live_case "--add-dir=\"my dir\"" "'--add-dir=my dir' --continue"
live_case "--model \"it's\" --verbose" "--continue"
live_case "--model 'a\\b' --verbose" "--continue"
live_case "--model \$'a\\tb' --verbose" "--continue"
# A claude that died before the save gets the previous save's line, quotes and all.
mkdir -p "$WORK/defq"
dq="pane${T}d1${T}1${T}1${T}:*${T}1${T}t${T}:$WORK${T}1${T}claude${T}"
printf '%s\n' "$dq:claude --add-dir 'my dir' --model 'x;y' --continue" "state${T}d1${T}" > "$WORK/defq/last"
printf '%s\n' "$dq:[claude] <defunct>" "state${T}d1${T}" > "$WORK/defq/new.txt"
q tm _save-hook "$WORK/defq/new.txt"
[ "$(head -n 1 "$WORK/defq/new.txt" | cut -f11)" = ":claude --add-dir 'my dir' --model 'x;y' --continue" ] \
  && ok "save hook: a dead claude keeps the quoted line of the previous save" \
  || fail "save hook, defunct quoted: '$(head -n 1 "$WORK/defq/new.txt" | cut -f11)'"
q tm _save-hook "$WORK/saves/missing.txt" && ok "save hook: a missing file is a no-op" || fail "save hook: failed on a missing file"
# resurrect drops a save equal to the last one and leaves "last" alone: its date then says when the sessions
# last CHANGED, not when the last save ran, and the window showed "last save 3 h ago" after a save. Every save
# runs this hook (before that comparison), so the hook renews the date of what "last" points to.
mkdir -p "$WORK/fresh"; cp "$WORK/saves/orig.txt" "$WORK/fresh/old.txt"; cp "$WORK/saves/orig.txt" "$WORK/fresh/new.txt"
touch -d '3 hours ago' "$WORK/fresh/old.txt"; ln -sf old.txt "$WORK/fresh/last"
q tm _save-hook "$WORK/fresh/new.txt"
[ $(( $(date +%s) - $(stat -L -c %Y "$WORK/fresh/last") )) -lt 60 ] && [ "$(readlink "$WORK/fresh/last")" = old.txt ] \
  && ok "save hook: renews the date of the last save (a save equal to it is dropped)" || fail "save hook: last is $(( $(date +%s) - $(stat -L -c %Y "$WORK/fresh/last") ))s old"
# A full disk: resurrect writes an empty or cut off save and points "last" at it anyway, and a restore then
# brings nothing back. The hook runs before that: the broken file becomes the last good one, so it is dropped.
full=$WORK/full; mkdir -p "$full"
for kind in empty cut; do
  rm -f "$full/new.txt"
  cp "$WORK/saves/orig.txt" "$full/good.txt"; ln -sfn good.txt "$full/last"; touch -d '3 hours ago' "$full/good.txt"
  if [ $kind = empty ]; then : > "$full/new.txt"; else head -n 2 "$full/good.txt" > "$full/new.txt"; fi
  q tm _save-hook "$full/new.txt"
  cmp -s "$full/new.txt" "$full/good.txt" && [ "$(readlink "$full/last")" = good.txt ] \
    && [ $(( $(date +%s) - $(stat -c %Y "$full/good.txt") )) -gt 3600 ] \
    && ok "save hook, $kind save: the last good one stays, and its date is not renewed" || fail "save hook, $kind save"
done
rm -f "$full/new.txt"; : > "$full/good.txt"; : > "$full/new.txt"
tm _save-hook "$full/new.txt" >/dev/null 2>&1 && [ ! -L "$full/new.txt" ] && ok "save hook: with no good save to fall back to, it changes nothing" || fail "save hook, no good save"
rm -f "$full/new.txt"; cp "$WORK/saves/orig.txt" "$full/new.txt"; ln -sfn /dev/full "$full/new.txt.tm"
q tm _save-hook "$full/new.txt"
[ ! -L "$full/new.txt" ] && cmp -s "$full/new.txt" "$WORK/saves/orig.txt" \
  && ok "save hook: a rewrite that cannot be written does not replace the save" || fail "save hook: the failed rewrite replaced the save"
rm -f "$full/new.txt.tm"

# doctor: little room for the saves, and a "last" that is already broken.
dr=$WORK/dr; saves=$dr/home/.local/share/tmux/resurrect; mkdir -p "$saves" "$dr/bin"; chmod 700 "$saves"
fake_df() { printf '#!/bin/sh\necho "Filesystem 1024-blocks Used Available Capacity Mounted"\necho "d %s %s %s 1%% /"\n' "$(($1 + $2))" "$1" "$2" > "$dr/bin/df"; chmod +x "$dr/bin/df"; }
dr_doctor() { HOME="$dr/home" XDG_DATA_HOME="$dr/home/.local/share" PATH="$dr/bin:$WORK/bin:$PATH" tm doctor 2>&1; }
fake_df 10000000 500000; dr_doctor | grep -q "warn  little disk space for the saves: 488 MB free" && ok "doctor: warns under 1 GB free" || fail "doctor, 488 MB: $(dr_doctor)"
fake_df 96000000 4000000; dr_doctor | grep -q "warn  little disk space" && ok "doctor: warns under 5% free" || fail "doctor, 4%: $(dr_doctor)"
fake_df 50000000 50000000; dr_doctor | grep -q "little disk space" && fail "doctor: warned with plenty of room" || ok "doctor: no warning with plenty of room"
cp "$WORK/saves/orig.txt" "$saves/tmux_resurrect_20260101T000000.txt"; : > "$saves/tmux_resurrect_20260102T000000.txt"
ln -sfn tmux_resurrect_20260102T000000.txt "$saves/last"
dr_doctor | grep -q "FAIL  the last save is empty or cut off.*ln -sfn tmux_resurrect_20260101T000000.txt" \
  && ok "doctor: a broken last save, with the command to go back to the good one" || fail "doctor, broken save: $(dr_doctor)"
ln -sfn tmux_resurrect_20260101T000000.txt "$saves/last"
dr_doctor | grep -q "last save is empty" && fail "doctor: a good save reported broken" || ok "doctor: a good last save says nothing"

# The hook of tmux.conf: loaded by a tmux server, read back and run as resurrect runs it (show-option, then
# eval with the save file appended). Reading the file proves nothing: tmux 3.4 returns every $ of an option
# as \$. The tm it picks must run with the caller's PATH: the save hook calls tmux, wherever it is installed.
mkdir -p "$WORK/hk/home" "$WORK/hk/pkg" "$WORK/hk/elsewhere"
printf '#!/bin/sh\n' > "$WORK/hk/elsewhere/brasa-marker"; chmod +x "$WORK/hk/elsewhere/brasa-marker"
stub() { printf '#!/bin/sh\ncommand -v brasa-marker >/dev/null || echo "PATH lost" >> "%s/calls"\necho "%s $*" >> "%s/calls"\n' "$WORK/hk" "$2" "$WORK/hk" > "$1"; chmod +x "$1"; }
sed -n '/^# The tm of ~\/.local\/bin/,/^# Per-machine/p' "$REPO/tmux.conf" | sed "s|/usr/bin/tm|$WORK/hk/pkg/tm|g" > "$WORK/hk/hook.conf"
load_hook() {
  HOME="$WORK/hk/home" tmux -S "$WORK/hk/sock" -f /dev/null new-session -d && tmux -S "$WORK/hk/sock" source-file "$WORK/hk/hook.conf"
  hook=$(tmux -S "$WORK/hk/sock" show-option -gqv @resurrect-hook-post-save-layout)
  tmux -S "$WORK/hk/sock" kill-server
  : > "$WORK/hk/calls"
  [ -z "$hook" ] || HOME="$WORK/hk/home" PATH="$WORK/hk/elsewhere:$PATH" bash -c 'eval "$0 save.txt"' "$hook" > "$WORK/hk/out" 2>&1
}
load_hook; [ -z "$hook" ] && ok "save hook line: with no tm at all there is no hook" || fail "save hook line, no tm: '$hook'"
stub "$WORK/hk/pkg/tm" pkg
load_hook; [ "$(cat "$WORK/hk/calls")" = "pkg _save-hook save.txt" ] \
  && ok "save hook line: without ~/.local/bin/tm it runs the package's tm, with the caller's PATH" || fail "save hook line, package: '$(cat "$WORK/hk/calls")'"
mkdir -p "$WORK/hk/home/.local/bin"; stub "$WORK/hk/home/.local/bin/tm" own
load_hook; [ "$(cat "$WORK/hk/calls")" = "own _save-hook save.txt" ] \
  && ok "save hook line: ~/.local/bin/tm comes first, and only it runs, with the caller's PATH" || fail "save hook line, own: '$(cat "$WORK/hk/calls")'"
kill_tmux
: > "$WORK/claude.log"; rm -rf "$HOME/.claude"

# --- ls shows the folder, create warns about ~ ------------------------------
mkdir -p "$WORK/lsdir"
q tm create lsd "$WORK/lsdir"
tm ls | grep -q "lsd: 1 window(s), free, $WORK/lsdir$" && ok "ls: shows each session's folder" || fail "ls: $(tm ls)"
out=$(cd "$HOME" && tm create inhome 2>&1)
echo "$out" | grep -q "starts in ~" && ok "create without DIR in ~: warns" || fail "create in ~: no warning ($out)"
tm ls | grep -q "inhome: .*, ~$" && ok "ls: shows ~ for the home folder" || fail "ls: home not shown as ~"
out=$(cd "$WORK" && tm create elsewhere 2>&1)
echo "$out" | grep -q "starts in ~" && fail "create outside ~: warned anyway" || ok "create without DIR outside ~: no warning"
kill_tmux

# --- ui: the brasa window opens through this tm, on a desktop ---------------
# A fake brasa logs what it got. tm ui starts it detached and returns: no terminal needed.
printf '#!/bin/sh\necho "BRASA_TM=$BRASA_TM args=$#" > "%s/ui.log"\n' "$WORK" > "$WORK/bin/fake-ui"
chmod +x "$WORK/bin/fake-ui"
out=$(env -u DISPLAY -u WAYLAND_DISPLAY BRASA_UI="$WORK/bin/fake-ui" tm ui 2>&1) && fail "ui: should refuse without a desktop" \
  || { echo "$out" | grep -q 'needs a desktop' && [ ! -e "$WORK/ui.log" ] && ok "ui: refuses without a desktop (over SSH, say)" || fail "ui: no-desktop message ($out)"; }
DISPLAY=:99 BRASA_UI="$WORK/bin/fake-ui" tm ui </dev/null >/dev/null 2>&1 && ok "ui: returns at once, with no terminal" || fail "ui: failed with a desktop"
wait_for "grep -qx 'BRASA_TM=$REPO/bin/tm args=0' '$WORK/ui.log' 2>/dev/null" && ok "ui: starts brasa with BRASA_TM set to this tm" \
  || fail "ui: fake brasa not run right ($(cat "$WORK/ui.log" 2>/dev/null))"
out=$(DISPLAY=:99 BRASA_UI="$WORK/nope" tm ui 2>&1)
echo "$out" | grep -q 'brasa is not installed' && ok "ui: explains how to get brasa when missing" || fail "ui: missing binary message ($out)"
# Installed, missing or outdated: whichever it is here, doctor has a line about it.
tm doctor 2>/dev/null | grep -qE 'brasa (\(tm ui\)|not installed|differs)' && ok "doctor: reports brasa" || fail "doctor: no brasa line"
# The real window is tested by "make ui-smoke" (ui/smoke.sh): it needs a display (Xvfb) and OpenGL,
# which the test containers do not have.

# --- tmux.conf ---------------------------------------------------------------
grep -q "^set -g @continuum-boot 'on'" "$REPO/tmux.conf" \
  && ok "tmux.conf sets @continuum-boot on" || fail "tmux.conf lost @continuum-boot on"
cfg_err=$(tmux -L cfgcheck -f /dev/null new-session -d \; source-file "$REPO/tmux.conf" 2>&1)
cfg_rc=$?
[ "$cfg_rc" = 0 ] && [ -z "$cfg_err" ] && ok "tmux.conf loads on $(tmux -V)" || fail "tmux.conf errors on $(tmux -V): $cfg_err"
[ "$(tmux -L cfgcheck show -gv base-index)" = 1 ] && ok "tmux.conf: windows start at 1" || fail "tmux.conf: base-index not 1"
tmux -L cfgcheck kill-server 2>/dev/null
# The per-machine file is loaded.
echo "set -g @tm-local-test yes" > "$HOME/.tmux.local.conf"
# Its own socket: a server killed on the line above may still be shutting down, and starting a new one on the
# same socket right away failed now and then ("server exited unexpectedly", about 1 run in 300).
tmux -L cfglocal -f "$REPO/tmux.conf" new-session -d
[ "$(tmux -L cfglocal show -gv @tm-local-test 2>/dev/null)" = yes ] && ok "tmux.conf loads ~/.tmux.local.conf" || fail "\$HOME/.tmux.local.conf not loaded"
tmux -L cfglocal kill-server 2>/dev/null
rm "$HOME/.tmux.local.conf"

# --- network: plugins, pinned commits, save and restore ---------------------
if [ "${RUN_NETWORK:-0}" = 1 ]; then
  q tm plugins && ok "plugins install" || fail "plugins install"
  for p in "tpm TPM" "tmux-resurrect RESURRECT" "tmux-continuum CONTINUUM"; do
    read -r dir var <<<"$p"
    want=$(sed -n "s/^${var}_SHA=//p" "$REPO/bin/tm")
    got=$(git -C "$HOME/.tmux/plugins/$dir" rev-parse HEAD 2>/dev/null)
    [ -n "$want" ] && [ "$want" = "$got" ] && ok "$dir pinned to $want" || fail "$dir not on pinned commit"
  done
  [ "$(stat -c %a "$XDG_DATA_HOME/tmux/resurrect")" = 700 ] && ok "resurrect dir is 700" || fail "resurrect dir not 700"
  out=$(PATH="$WORK/bin:$PATH" tm doctor 2>&1)
  echo "$out" | grep -q "ok    plugins on the pinned commits" && ok "doctor: plugins ok after tm plugins" || fail "doctor after plugins: $out"

  # The fake "claude" from the save hook tests, without an ID file first: saved and relaunched as --continue.
  # The boot service's own commands, run with no locale at all (as under a systemd without LANG):
  # tmux then prints tabs as "_" and resurrect used to write empty saves. %h and $$ as systemd expands them.
  unit_cmd() { tm _unit | sed -n "s/^$1=//p" | sed "s|%h|$HOME|g; s/\$\$/\$/g"; }
  nolocale() { env -u LANG -u LC_ALL -u LC_CTYPE PATH="$WORK/fakebin:$PATH" "$@"; }
  saved() { grep -qP "^pane\twork\t" "$XDG_DATA_HOME/tmux/resurrect/last" 2>/dev/null; }
  # No pause before it: saves in the same second are handled by "tm save", which the service stops through (a
  # loaded runner used to delete "last" between the steps below; the test after the first one is on purpose).
  stop_save() { nolocale sh -c "$(unit_cmd ExecStop)"; }
  # continuum skips the restore when any other tmux process is around (it counts them),
  # so a server that is still exiting would make a restore test flaky: wait for it to be gone.
  no_tmux() { kill_tmux; wait_for "! pgrep -u $(id -u) '^tmux' >/dev/null"; }
  no_tmux
  nolocale sh -c "$(unit_cmd ExecStart)"
  tmux rename-session -t =0 work && tmux send-keys -t =work: "cd '$WORK' && claude" Enter
  wait_for "grep -qx 'args:' '$WORK/claude.log' 2>/dev/null" || fail "fake claude did not start"
  stop_save
  saved && ok "boot service save (ExecStop) works without a locale" || fail "ExecStop wrote an empty save"
  # Saves in the same second, as when one by hand comes right before the boot service stops: resurrect names a
  # save by the second, compares the second one with itself, finds it "unchanged" and removes it, so "last"
  # pointed to nothing and the next boot restored nothing. Back to back, as fast as they go: "last" must hold.
  burst=ok
  for _ in 1 2 3 4; do
    tm save >/dev/null 2>&1
    nolocale sh -c "$(unit_cmd ExecStop)" >/dev/null 2>&1
    [ -s "$XDG_DATA_HOME/tmux/resurrect/last" ] || burst="last gone: $(readlink "$XDG_DATA_HOME/tmux/resurrect/last")"
  done
  [ "$burst" = ok ] && saved && ok "saves in the same second keep 'last' on a real save" || fail "same-second saves: $burst"
  kill_tmux
  # The boot service start: a bare server, continuum restores the save into it.
  nolocale sh -c "$(unit_cmd ExecStart)"
  wait_for "tmux has-session -t =work 2>/dev/null" && ok "restore at server start (continuum, no locale)" || fail "work not restored at start"
  wait_for "grep -qx 'args:--continue' '$WORK/claude.log'" && ok "restore: claude relaunched as 'claude --continue'" \
    || fail "claude not relaunched with --continue: $(tr '\n' '|' < "$WORK/claude.log")"
  { tmux has-session -t =work 2>/dev/null && wait_for "! tmux has-session -t =0 2>/dev/null"; } \
    && ok "restore: the boot service's unnamed session is removed" || fail "session 0 left behind"
  # With the ID file claude keeps per process, the save has "--resume ID" and that is what comes back.
  id_b=bbbbbbbb-1111-2222-3333-444444444444
  echo "$id_b" > "$WORK/claude-id"
  # Wait on this claude's own log line (written after its session file), not on the sessions folder:
  # files left there by earlier tests made that wait pass before this claude had started.
  rm -rf "$HOME/.claude/sessions"; : > "$WORK/claude.log"
  tmux respawn-pane -k -t =work: -c "$WORK"
  tmux send-keys -t =work: "PATH='$WORK/fakebin':\$PATH claude" Enter
  wait_for "grep -qx 'args:' '$WORK/claude.log'" || fail "fake claude (--resume) did not start"
  rm -f "$WORK/claude-id"
  stop_save
  grep -qP "^pane\twork\t.*\t:claude --resume $id_b$" "$XDG_DATA_HOME/tmux/resurrect/last" \
    && ok "save (resurrect + hook): claude saved as --resume ID" || fail "save: $(grep -P '^pane' "$XDG_DATA_HOME/tmux/resurrect/last")"
  no_tmux
  nolocale sh -c "$(unit_cmd ExecStart)"
  wait_for "grep -qx 'args:--resume $id_b' '$WORK/claude.log'" && ok "restore: claude relaunched with its own conversation (--resume ID)" \
    || fail "claude not relaunched with --resume: $(tr '\n' '|' < "$WORK/claude.log")"
  wait_for "! tmux has-session -t =0 2>/dev/null"
  # The line in the save is typed as it is. resurrect's "->" form rebuilds it with a sed that cuts up to the last
  # "claude" in the line, so an option whose value has it ("--model claude-...") was lost.
  mkdir -p "$WORK/my dir"
  opts="--model claude-opus-5-5 --add-dir $WORK/my dir"
  echo "$id_b" > "$WORK/claude-id"
  rm -rf "$HOME/.claude/sessions"; : > "$WORK/claude.log"
  tmux respawn-pane -k -t =work: -c "$WORK"
  tmux send-keys -t =work: "PATH='$WORK/fakebin':\$PATH claude --model claude-opus-5-5 --add-dir '$WORK/my dir'" Enter
  wait_for "grep -qx 'args:$opts' '$WORK/claude.log'" || fail "fake claude (options) did not start"
  rm -f "$WORK/claude-id"
  stop_save
  no_tmux; : > "$WORK/claude.log"
  nolocale sh -c "$(unit_cmd ExecStart)"
  wait_for "grep -qx 'args:$opts --resume $id_b' '$WORK/claude.log'" && grep -qx 'argc:6' "$WORK/claude.log" && ok "restore: claude gets its options back, a folder with a space as one argument" \
    || fail "claude restored with other options: $(tr '\n' '|' < "$WORK/claude.log")"
  wait_for "! tmux has-session -t =0 2>/dev/null"
  # A pane with an empty title (claude leaves it so at times): resurrect shifted its line and the
  # restore opened it in ~ with a bare shell. It must come back in its folder, with claude.
  mkdir -p "$WORK/notitle"
  tmux respawn-pane -k -t =work: -c "$WORK/notitle"
  tmux select-pane -t =work: -T ''
  : > "$WORK/claude.log"
  tmux send-keys -t =work: "PATH='$WORK/fakebin':\$PATH claude" Enter
  wait_for "grep -qx 'args:' '$WORK/claude.log'" || fail "fake claude (empty title) did not start"
  : > "$WORK/claude.log"
  stop_save
  no_tmux
  nolocale sh -c "$(unit_cmd ExecStart)"
  wait_for "[ \"\$(tmux display -p -t =work: '#{pane_current_path}' 2>/dev/null)\" = '$WORK/notitle' ]" \
    && ok "restore: a pane with an empty title comes back in its folder" \
    || fail "empty title: restored in '$(tmux display -p -t =work: '#{pane_current_path}' 2>/dev/null)'; save: $(grep -P '^pane' "$XDG_DATA_HOME/tmux/resurrect/last")"
  wait_for "grep -qx 'args:--continue' '$WORK/claude.log'" && ok "restore: a pane with an empty title gets claude back" \
    || fail "empty title: claude not relaunched: $(tr '\n' '|' < "$WORK/claude.log")"
  wait_for "! tmux has-session -t =0 2>/dev/null"
  rm -f "$XDG_DATA_HOME/tmux/resurrect/last"
  sleep 1; nolocale "$REPO/bin/tm" save >/dev/null 2>&1; saved && ok "tm save works without a locale" || fail "tm save wrote an empty save"
  no_tmux; nolocale "$REPO/bin/tm" restore >/dev/null 2>&1
  wait_for "tmux has-session -t =work 2>/dev/null" && ok "tm restore: brings back a killed session" || fail "tm restore failed"
  # tm restore keeps continuum out with its halt file (both restoring at once killed the server): gone after.
  [ ! -e "$HOME/tmux_no_auto_restore" ] && ok "tm restore: removes continuum's halt file" || fail "tm restore left ~/tmux_no_auto_restore"
  { tmux has-session -t =work 2>/dev/null && wait_for "! tmux has-session -t =0 2>/dev/null"; } \
    && ok "tm restore: the starting session is removed" || fail "tm restore: session 0 left behind"
  echo mine > "$HOME/tmux_no_auto_restore"
  no_tmux; nolocale "$REPO/bin/tm" restore >/dev/null 2>&1
  { wait_for "tmux has-session -t =work 2>/dev/null" && [ "$(cat "$HOME/tmux_no_auto_restore")" = mine ]; } \
    && ok "tm restore: a halt file the user made stays" || fail "tm restore: user's halt file removed or restore failed"
  rm -f "$HOME/tmux_no_auto_restore"
  # systemd runs ExecStop also when the server dies by itself (crash, OOM, kill-server). Saving then wrote an
  # empty file and moved "last" to it, so the next boot restored nothing. With no server it must not save.
  good_last=$(readlink "$XDG_DATA_HOME/tmux/resurrect/last")
  no_tmux
  stop_save
  [ "$(readlink "$XDG_DATA_HOME/tmux/resurrect/last")" = "$good_last" ] && saved \
    && [ -z "$(find "$XDG_DATA_HOME/tmux/resurrect" -maxdepth 1 -name 'tmux_resurrect_*.txt' -empty)" ] \
    && ok "boot service stop with no server: no empty save, last kept" \
    || fail "ExecStop with no server: last -> $(readlink "$XDG_DATA_HOME/tmux/resurrect/last") (was $good_last)"
  kill_tmux
fi

# --- release workflow: the push of the pin to main needs the parent of the release commit ---
# The publish job checks out the release commit and pushes the pin on top of it to main. A checkout of depth 1 has
# no parent, so git cannot tell the push is a fast-forward and refuses it ("fetch first"): it did, in the first
# real release. Depth 2 has the parent. This shows both and checks the workflow asks for 2.
shp="$WORK/shallow"; rm -rf "$shp"; mkdir -p "$shp"
( cd "$shp" && git init -q --bare remote.git && git clone -q remote.git w 2>/dev/null && cd w \
  && git config user.email t@t && git config user.name t && echo 1 > f && git add f && git commit -qm base \
  && git push -q origin HEAD:main && echo 2 > f && git commit -qam release && git push -q origin HEAD:refs/heads/release ) >/dev/null 2>&1
shallow_push() { # shallow_push DEPTH: push a commit on top of "release" to main from a clone of that depth
  local d="$shp/c$1"; rm -rf "$d"
  git clone -q --depth "$1" --branch release "file://$shp/remote.git" "$d" 2>/dev/null || return 2
  ( cd "$d" && git config user.email t@t && git config user.name t && echo 3 > f && git commit -qam pin \
    && git push -q origin HEAD:refs/heads/main ) >/dev/null 2>&1
}
! shallow_push 1 && shallow_push 2 \
  && ok "release push: depth 1 cannot push on top of the release commit, depth 2 can" || fail "release push: the shallow clone check changed"
publish_depth=$(awk '/environment: apt-release/ { f = 1 } f && /actions\/checkout/ { c = 1 } c && /fetch-depth:/ { print $2; exit }' "$REPO/.github/workflows/release.yml")
[ "$publish_depth" = 2 ] \
  && ok "release workflow: the publish job checks out depth 2 (the parent of the release commit)" || fail "release workflow: the publish job checkout depth is '${publish_depth:-1}'"
# --- release preparation (packaging/prepare-release.sh): the bump the release workflow then checks ---
rel="$WORK/rel"; mkdir -p "$rel/bin" "$rel/ui"
printf 'TM_VERSION=3.0.1\nUI_VERSION=3.0.0\n' > "$rel/bin/tm"
printf '[package]\nname = "brasa"\nversion = "3.0.0"\n\n[dependencies]\negui = "0.38.0"\n' > "$rel/ui/Cargo.toml"
printf '[[package]]\nname = "egui"\nversion = "0.38.0"\n\n[[package]]\nname = "brasa"\nversion = "3.0.0"\n' > "$rel/ui/Cargo.lock"
printf '# Changelog\n\n## Unreleased\n\n- A thing.\n\n## 3.0.1\n\n- Old.\n' > "$rel/CHANGELOG.md"
prep() { RELEASE_ROOT="$rel" "$REPO/packaging/prepare-release.sh" "$@"; }
! q prep && ok "release prep: no version is refused" || fail "release prep: no version was accepted"
! q prep 3.1 && ok "release prep: 3.1 is not a version" || fail "release prep: 3.1 was accepted"
! q prep 3.0.1 && ok "release prep: the same version is refused" || fail "release prep: the same version was accepted"
! q prep 2.9.0 && ok "release prep: an older version is refused" || fail "release prep: an older version was accepted"
cp "$rel/CHANGELOG.md" "$WORK/cl.bak"
printf '# Changelog\n\n## Unreleased\n\n## 3.0.1\n' > "$rel/CHANGELOG.md"
! q prep 3.1.0 && ok "release prep: an empty Unreleased is refused" || fail "release prep: released with nothing in Unreleased"
cp "$WORK/cl.bak" "$rel/CHANGELOG.md"
# The version can be a keyword: the next patch, minor or major of TM_VERSION.
nextv() { # nextv KEYWORD: the version a release prepared with KEYWORD gets, in a copy of the tree
  local d="$WORK/rel-$1"; rm -rf "$d"; cp -r "$rel" "$d"
  RELEASE_ROOT="$d" "$REPO/packaging/prepare-release.sh" "$1" >/dev/null 2>&1 && sed -n 's/^TM_VERSION=//p' "$d/bin/tm"
}
[ "$(nextv patch)" = 3.0.2 ] && [ "$(nextv minor)" = 3.1.0 ] && [ "$(nextv major)" = 4.0.0 ] \
  && ok "release prep: patch, minor and major work out the next version" || fail "release prep keywords: $(nextv patch) $(nextv minor) $(nextv major)"
# "auto" reads Unreleased: BREAKING is a major, an "### Added" section a minor, anything else a patch.
autov() { # autov 'text of Unreleased': the version "auto" gives
  local d="$WORK/rel-auto"; rm -rf "$d"; cp -r "$rel" "$d"
  printf '# Changelog\n\n## Unreleased\n\n%s\n\n## 3.0.1\n\n- Old.\n' "$1" > "$d/CHANGELOG.md"
  RELEASE_ROOT="$d" "$REPO/packaging/prepare-release.sh" auto >/dev/null 2>&1 && sed -n 's/^TM_VERSION=//p' "$d/bin/tm"
}
[ "$(autov '- A fix.')" = 3.0.2 ] && [ "$(autov $'### Fixed\n\n- A fix.')" = 3.0.2 ] && [ "$(autov $'### Changed\n\n- A change.')" = 3.0.2 ] \
  && ok "release prep auto: fixes and changes make a patch" || fail "release prep auto, patch: $(autov '- A fix.') $(autov $'### Changed\n\n- x')"
[ "$(autov $'### Added\n\n- A thing.\n\n### Fixed\n\n- A fix.')" = 3.1.0 ] \
  && ok "release prep auto: an Added section makes a minor" || fail "release prep auto, minor: $(autov $'### Added\n\n- A thing.')"
[ "$(autov $'### Added\n\n- A thing.\n\n- BREAKING: gone.')" = 4.0.0 ] \
  && ok "release prep auto: an item that starts with BREAKING makes a major" || fail "release prep auto, major: $(autov $'- BREAKING: gone.')"
# The word in the middle of a sentence (a note explaining the rule) must not make a major: it did, once.
[ "$(autov $'- A note: BREAKING in Unreleased is a major.')" = 3.0.2 ] \
  && ok "release prep auto: the word BREAKING inside a sentence stays a patch" || fail "release prep auto, word inside a sentence: $(autov $'- A note: BREAKING in Unreleased is a major.')"
! q prep bump && ok "release prep: another word is refused" || fail "release prep: a word was accepted"
q prep 3.1.0 && ok "release prep 3.1.0 runs" || fail "release prep 3.1.0 failed"
grep -qx 'TM_VERSION=3.1.0' "$rel/bin/tm" && grep -qx 'UI_VERSION=3.0.0' "$rel/bin/tm" \
  && ok "release prep: TM_VERSION bumped, the pinned window untouched" || fail "release prep: bin/tm wrong: $(cat "$rel/bin/tm")"
[ "$(sed -n 's/^version = "\(.*\)"$/\1/p' "$rel/ui/Cargo.toml" | head -1)" = 3.1.0 ] \
  && grep -qx 'egui = "0.38.0"' "$rel/ui/Cargo.toml" \
  && ok "release prep: the window's version bumped, dependencies untouched" || fail "release prep: Cargo.toml wrong"
grep -A1 'name = "brasa"' "$rel/ui/Cargo.lock" | grep -qx 'version = "3.1.0"' \
  && grep -A1 'name = "egui"' "$rel/ui/Cargo.lock" | grep -qx 'version = "0.38.0"' \
  && ok "release prep: Cargo.lock follows, only for brasa" || fail "release prep: Cargo.lock wrong"
[ "$(grep -c '^## ' "$rel/CHANGELOG.md")" = 3 ] && grep -qx '## 3.1.0' "$rel/CHANGELOG.md" && grep -qx '## Unreleased' "$rel/CHANGELOG.md" \
  && [ "$(awk '/^## 3.1.0$/ { f = 1; next } /^## / { f = 0 } f' "$rel/CHANGELOG.md" | grep -c 'A thing')" = 1 ] \
  && ok "release prep: Unreleased became 3.1.0 and a new empty Unreleased opens" || fail "release prep: CHANGELOG wrong: $(cat "$rel/CHANGELOG.md")"

# --- pinning a release (ui/pin.sh): the version and hashes of a SHA256SUMS in bin/tm ---
pinroot="$WORK/pin"; mkdir -p "$pinroot/bin"
printf 'UI_VERSION=3.0.0\nUI_SHA256_X86_64=old\nUI_SHA256_AARCH64=old\nUI_BASE=https://example.invalid\n' > "$pinroot/bin/tm"
x=$(printf 'x%.0s' {1..64} | tr x a); y=$(printf 'y%.0s' {1..64} | tr y b)
printf '%s  brasa-x86_64-linux\n%s  brasa-aarch64-linux\n' "$x" "$y" > "$WORK/sums"
pin() { PIN_ROOT="$pinroot" "$REPO/ui/pin.sh" "$@"; }
! q pin && ok "pin: no version is refused" || fail "pin: no version was accepted"
q pin 3.1.0 "$WORK/sums" \
  && grep -qx 'UI_VERSION=3.1.0' "$pinroot/bin/tm" && grep -qx "UI_SHA256_X86_64=$x" "$pinroot/bin/tm" && grep -qx "UI_SHA256_AARCH64=$y" "$pinroot/bin/tm" \
  && ok "pin: the version and both hashes come from a local SHA256SUMS" || fail "pin: bin/tm wrong: $(cat "$pinroot/bin/tm")"
printf '%s  brasa-x86_64-linux\n' "$x" > "$WORK/sums-short"
cp "$pinroot/bin/tm" "$WORK/tm-before"
! q pin 3.2.0 "$WORK/sums-short" && cmp -s "$pinroot/bin/tm" "$WORK/tm-before" \
  && ok "pin: a SHA256SUMS that lacks a file is refused and bin/tm stays" || fail "pin: a short SHA256SUMS was accepted"

echo
[ "$fails" = 0 ] && echo "all passed" || echo "$fails failed"
# Not "exit $fails": 256 failures would wrap around to 0 (success).
exit $(( fails > 0 ))
