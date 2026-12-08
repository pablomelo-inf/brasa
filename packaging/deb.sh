#!/usr/bin/env bash
# Builds the .deb for this machine's CPU from the release binary: dist/brasa_VERSION_ARCH.deb.
# "make deb" (after "make ui-release"); the release workflow runs it on each runner.
#
# The package carries everything, so installing it downloads nothing and "tm" needs no clone:
#   /usr/bin/brasa                      the window
#   /usr/bin/tm                         a link to /usr/share/brasa/bin/tm
#   /usr/share/brasa/                   tm, tmux.conf, tmux.service, the completions, the icon, a
#                                       "package-mode" file (tm then updates through APT) and the
#                                       three plugins on the commits pinned in bin/tm: plain folders,
#                                       each with a .brasa-commit file, so git is not needed
#   menu entry, icons, shell completions, copyright and changelog in the usual places
# The plugins are fetched here, at build time, by their pinned commit and checked against it.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
case $(uname -m) in
  x86_64 | amd64) arch=x86_64 deb_arch=amd64 ;;
  aarch64 | arm64) arch=aarch64 deb_arch=arm64 ;;
  *) echo "No package for $(uname -m)." >&2; exit 1 ;;
esac
for tool in dpkg-deb git gzip; do command -v "$tool" >/dev/null || { echo "$tool is needed to build the package." >&2; exit 1; }; done
bin=$REPO/dist/brasa-$arch-linux
[ -x "$bin" ] || { echo "No $bin. Build it first: make ui-release" >&2; exit 1; }
version=$(sed -n 's/^TM_VERSION=//p' "$REPO/bin/tm")
[ -n "$version" ] || { echo "No TM_VERSION in bin/tm." >&2; exit 1; }
# A real address, but not a personal one: GitHub's no-reply address for the repository owner.
maintainer='pablomelo-inf <11925687+pablomelo-inf@users.noreply.github.com>'

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
share=$stage/usr/share/brasa
install -d "$stage/DEBIAN" "$stage/usr/bin" "$share/bin" "$share/ui/icons" "$share/completions" "$share/plugins"

install -m 755 "$bin" "$stage/usr/bin/brasa"
install -m 755 "$REPO/bin/tm" "$share/bin/tm"
install -m 644 "$REPO/tmux.conf" "$REPO/tmux.service" "$share/"
install -m 644 "$REPO"/completions/* "$share/completions/"
install -m 644 "$REPO/ui/icons/brasa.svg" "$share/ui/icons/"
: > "$share/package-mode"
ln -s ../share/brasa/bin/tm "$stage/usr/bin/tm"

# System places: the completions point into the share (one copy), the menu entry and icons are real files.
link() { install -d "$(dirname "$stage/$2")" && ln -s "$1" "$stage/$2"; }
link ../../brasa/completions/tm.bash usr/share/bash-completion/completions/tm
link ../../brasa/completions/_tm usr/share/zsh/vendor-completions/_tm
link ../../brasa/completions/tm.fish usr/share/fish/vendor_completions.d/tm.fish
install -D -m 644 "$REPO/packaging/brasa.desktop" "$stage/usr/share/applications/brasa.desktop"
install -D -m 644 "$REPO/ui/icons/brasa.svg" "$stage/usr/share/icons/hicolor/scalable/apps/brasa.svg"
install -D -m 644 "$REPO/ui/icons/256x256.png" "$stage/usr/share/icons/hicolor/256x256/apps/brasa.png"

# Plugins: each at the commit bin/tm pins, from GitHub (git is needed here, to build, not to install). Only the
# files are kept, with the commit in .brasa-commit: tm reads it to know which commit the folder is.
for p in tpm:TPM tmux-resurrect:RESURRECT tmux-continuum:CONTINUUM; do
  name=${p%%:*}
  sha=$(sed -n "s/^${p#*:}_SHA=//p" "$REPO/bin/tm")
  [[ $sha =~ ^[0-9a-f]{40}$ ]] || { echo "No pinned commit for $name in bin/tm." >&2; exit 1; }
  dir=$share/plugins/$name
  git init -q "$dir"
  git -C "$dir" fetch -q --depth 1 "https://github.com/tmux-plugins/$name" "$sha"
  git -C "$dir" -c advice.detachedHead=false checkout -q FETCH_HEAD
  [ "$(git -C "$dir" rev-parse HEAD)" = "$sha" ] || { echo "$name is not at $sha." >&2; exit 1; }
  printf '%s\n' "$sha" > "$dir/.brasa-commit"
  rm -rf "$dir/.git"
done

install -d "$stage/usr/share/doc/brasa"
cp "$REPO/LICENSE" "$stage/usr/share/doc/brasa/LICENSE"
cat > "$stage/usr/share/doc/brasa/copyright" <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: brasa
Source: https://github.com/pablomelo-inf/brasa

Files: *
Copyright: 2026 pablomelo-inf
License: Apache-2.0

Files: usr/share/brasa/plugins/*
Copyright: their authors (tmux-plugins)
License: MIT
 The plugins are copies of github.com/tmux-plugins/tpm, tmux-resurrect and tmux-continuum on the
 commits pinned in /usr/share/brasa/bin/tm; each folder holds its own LICENSE.

License: Apache-2.0
 On Debian systems, the full text is in /usr/share/common-licenses/Apache-2.0
 and in /usr/share/doc/brasa/LICENSE.
COPYRIGHT
gzip -9n -c "$REPO/CHANGELOG.md" > "$stage/usr/share/doc/brasa/CHANGELOG.md.gz"
# A native package wants a changelog in Debian's format: the real history is CHANGELOG.md.gz.
epoch=${SOURCE_DATE_EPOCH:-$(git -C "$REPO" log -1 --format=%ct 2>/dev/null || date +%s)}
gzip -9n > "$stage/usr/share/doc/brasa/changelog.gz" <<CHANGELOG
brasa ($version) unstable; urgency=medium

  * Release $version. The full history is in /usr/share/doc/brasa/CHANGELOG.md.gz
    and at https://github.com/pablomelo-inf/brasa/blob/main/CHANGELOG.md

 -- $maintainer  $(date -u -R -d "@$epoch")
CHANGELOG
install -D -m 644 "$REPO/packaging/lintian-overrides" "$stage/usr/share/lintian/overrides/brasa"

# Manual pages: tm's lists its commands as "tm help" prints them, so it cannot drift from the script.
install -d "$stage/usr/share/man/man1"
{
  cat <<MAN
.TH TM 1 "" "brasa $version" "User Commands"
.SH NAME
tm \- tmux session shortcuts
.SH SYNOPSIS
.B tm
[\fICOMMAND\fR [\fIARGUMENT\fR...]]
.SH DESCRIPTION
Lists, opens, saves and restores tmux sessions, and sets tmux up (a shared configuration, the tmux\-resurrect
and tmux\-continuum plugins, and a service that starts tmux at login and brings the last save back).
A session name is always taken as plain data, never run as code.
With no command, \fBtm\fR picks a session with fzf (when installed) and attaches to it.
.SH COMMANDS
.nf
MAN
  "$REPO/bin/tm" help | sed -e 's/\\/\\\\/g' -e 's/-/\\-/g' -e '/^\./s/^/\\\&/' | sed -n '/^  [a-z]/p'
  cat <<MAN
.fi
.SH FILES
.TP
.I ~/.tmux.conf
Links to /usr/share/brasa/tmux.conf (\fBtm conf\fR). Machine\-specific settings go in ~/.tmux.local.conf.
.TP
.I ~/.local/share/tmux/resurrect
The saved sessions.
.SH SEE ALSO
.BR brasa (1),
.BR tmux (1)
MAN
} | gzip -9n > "$stage/usr/share/man/man1/tm.1.gz"
cat <<MAN | gzip -9n > "$stage/usr/share/man/man1/brasa.1.gz"
.TH BRASA 1 "" "brasa $version" "User Commands"
.SH NAME
brasa \- a window to manage tmux sessions
.SH SYNOPSIS
.B brasa
[\fB\-\-version\fR]
.SH DESCRIPTION
Lists the running tmux sessions, shows the selected one in a real terminal, and opens, renames, detaches,
saves and kills sessions in a click. Every action runs through \fBtm\fR(1). On a machine that is not set up
yet it opens on a setup assistant. Usually started from the applications menu or with \fBtm ui\fR.
.SH SEE ALSO
.BR tm (1),
.BR tmux (1)
MAN

# The APT repository's key and sources, when the repository's key is in the tree (otherwise nothing is added).
"$REPO/packaging/apt-stage.sh" "$stage"

# Modes: folders 755, files 644 (755 where they were executable); owner root (dpkg-deb --root-owner-group).
find "$stage" -type d -exec chmod 755 {} +
find "$stage" -type f ! -perm -u+x -exec chmod 644 {} +
find "$stage" -type f -perm -u+x -exec chmod 755 {} +
# Every file dated at the commit being built.
find "$stage" -exec touch -h -d "@$epoch" {} +

dirs=(usr)
[ -d "$stage/etc" ] && dirs+=(etc)
(cd "$stage" && find "${dirs[@]}" -type f -exec md5sum {} + | sort -k2) > "$stage/DEBIAN/md5sums"
cat > "$stage/DEBIAN/control" <<CONTROL
Package: brasa
Version: $version
Architecture: $deb_arch
Maintainer: $maintainer
Installed-Size: $(du -sk --exclude=DEBIAN "$stage" | cut -f1)
Depends: libc6 (>= 2.35), tmux (>= 3.2)
Recommends: git, libnotify-bin, fonts-noto-color-emoji, libgl1, libegl1, libx11-6, libxcursor1, libxrandr2, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0
Section: utils
Priority: optional
Homepage: https://github.com/pablomelo-inf/brasa
Description: window and commands to manage tmux sessions
 brasa lists your tmux sessions in a window, with a real terminal for the
 one selected, and opens, renames, saves and kills them in a click. "tm" does
 the same from the terminal. Sessions are saved every 15 minutes and come back
 after a restart (tmux-resurrect and tmux-continuum, included).
CONTROL
chmod 644 "$stage/DEBIAN/control" "$stage/DEBIAN/md5sums"

mkdir -p "$REPO/dist"
out=$REPO/dist/brasa_${version}_${deb_arch}.deb
dpkg-deb --root-owner-group --build "$stage" "$out" >/dev/null
echo "Built: $out ($(du -h "$out" | cut -f1))"
