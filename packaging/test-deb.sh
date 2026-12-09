#!/usr/bin/env bash
# Installs the .deb in clean Ubuntu containers (as apt does for a user) and goes through what a person
# does: tm from /usr/bin, the setup, the plugins from the package with no git (not even installed),
# a saved session, update refused, removal. "make deb-test" (after "make deb").
# UBUNTU=24.04 tests one version. The images are the ones tests/Dockerfile pins.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
command -v docker >/dev/null || { echo "docker is not installed." >&2; exit 1; }
case $(uname -m) in aarch64 | arm64) deb_arch=arm64 ;; *) deb_arch=amd64 ;; esac
deb=$(printf '%s\n' "$REPO"/dist/brasa_*_"$deb_arch".deb | sort -V | tail -1)
[ -f "$deb" ] || { echo "No .deb in dist/. Build it: make deb" >&2; exit 1; }

# Runs as root inside the container; the person's commands run as an ordinary user.
read -r -d '' script <<'INNER' || true
set -u
fails=0
ok()   { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; fails=$((fails + 1)); }
as_user() { runuser -u tester -- env HOME=/home/tester TMUX_TMPDIR=/home/tester/.tmx GIT_ALLOW_PROTOCOL=file \
  PATH="/home/tester/stub:/usr/local/bin:/usr/bin:/bin" "$@"; }

export DEBIAN_FRONTEND=noninteractive
# Docker images tell dpkg to skip docs and man pages (a desktop installs them): undo it.
rm -f /etc/dpkg/dpkg.cfg.d/excludes
apt-get update -qq >/dev/null 2>&1
# Without the recommended packages: what the package needs, and nothing else (git among them).
apt-get install -y -qq --no-install-recommends /pkg/brasa.deb >/tmp/apt.log 2>&1 && ok "apt installs the package" || { fail "apt install: $(tail -5 /tmp/apt.log)"; exit 1; }
command -v tmux >/dev/null && ok "tmux came with it" || fail "tmux missing"
command -v git >/dev/null && fail "git is installed: the package should not need it" || ok "git is not installed, and none of what follows needs it"

[ "$(readlink -f /usr/bin/tm)" = /usr/share/brasa/bin/tm ] && ok "/usr/bin/tm is the packaged tm" || fail "tm link: $(readlink -f /usr/bin/tm)"
[ -f /usr/share/brasa/package-mode ] && ok "package-mode marker is there" || fail "no package-mode marker"
[ -x /usr/bin/brasa ] && /usr/bin/brasa --version | grep -q '^brasa ' && ok "brasa runs ($(/usr/bin/brasa --version))" || fail "brasa --version"
for f in /usr/share/applications/brasa.desktop /usr/share/icons/hicolor/scalable/apps/brasa.svg \
  /usr/share/icons/hicolor/256x256/apps/brasa.png /usr/share/doc/brasa/copyright /usr/share/doc/brasa/changelog.gz /usr/share/doc/brasa/CHANGELOG.md.gz /usr/share/man/man1/tm.1.gz /usr/share/man/man1/brasa.1.gz \
  /usr/share/bash-completion/completions/tm /usr/share/zsh/vendor-completions/_tm /usr/share/fish/vendor_completions.d/tm.fish; do
  [ -s "$f" ] || fail "missing or empty: $f"
done
ok "menu entry, icons, completions, copyright and changelog are installed"
tm completion bash | grep -q _tm && ok "tm completion reads the packaged completions" || fail "tm completion"
[ "$(stat -c '%U %a' /usr/bin/brasa)" = "root 755" ] && ok "brasa is root's, 755" || fail "brasa mode: $(stat -c '%U %a' /usr/bin/brasa)"
{ find /usr/share/brasa \( -type f -o -type d \) -perm /022 | grep -q .; } && fail "something in /usr/share/brasa is writable by others" || ok "nothing in the package is writable by others"

# The APT repository's files come only with a keyring (packaging/apt-stage.sh): when they are there, they are right.
if [ -e /etc/apt/sources.list.d/brasa.sources ]; then
  [ -s /usr/share/keyrings/brasa-archive-keyring.gpg ] && grep -q '^Signed-By: /usr/share/keyrings/brasa-archive-keyring.gpg$' /etc/apt/sources.list.d/brasa.sources \
    && ok "the package added its APT repository, trusted through Signed-By" || fail "APT files wrong"
  dpkg-query -W -f='${Conffiles}\n' brasa | grep -q '/etc/apt/sources.list.d/brasa.sources' && ok "the sources file is a conffile" || fail "sources file is not a conffile"
else
  ok "no APT repository files in this package (no keyring was used to build it)"
fi

useradd -m tester
mkdir -p /home/tester/stub /home/tester/.tmx
# No systemd in a container: the boot step only needs its commands to answer.
printf '#!/bin/sh\nexit 0\n' | tee /home/tester/stub/systemctl > /home/tester/stub/loginctl
chmod +x /home/tester/stub/*; chown -R tester /home/tester
as_user tm _configured && fail "tm _configured says yes before setup" || ok "before setup, tm _configured says no (the window shows its assistant)"
as_user tm update 2>&1 | grep -qi apt && ok "tm update points to APT" || fail "tm update message"
as_user tm setup >/tmp/setup.log 2>&1 && ok "tm setup runs with no git and no network" || fail "tm setup: $(tail -8 /tmp/setup.log)"
as_user tm _configured && ok "after setup, tm _configured says yes" || fail "tm _configured after setup"
for p in "tpm TPM" "tmux-resurrect RESURRECT" "tmux-continuum CONTINUUM"; do
  read -r dir var <<<"$p"
  want=$(sed -n "s/^${var}_SHA=//p" /usr/share/brasa/bin/tm)
  [ "$(cat "/home/tester/.tmux/plugins/$dir/.brasa-commit" 2>/dev/null)" = "$want" ] && ok "$dir is at its pinned commit" || fail "$dir not at $want"
done
as_user tm doctor >/tmp/doctor.log 2>&1 && ok "tm doctor is happy" || fail "tm doctor: $(cat /tmp/doctor.log)"

# A real tmux with the package's config: the plugins load and a save is written.
as_user tmux new-session -d -s packaged && ok "tmux starts with the packaged config and plugins" || fail "tmux did not start"
sleep 1
as_user tmux list-keys | grep -q 'resurrect/scripts/save.sh' && ok "tmux loaded the plugins from the package (resurrect's keys are bound)" || fail "the plugins were not loaded by tmux"
as_user tm save >/dev/null 2>&1; sleep 1
[ -e /home/tester/.local/share/tmux/resurrect/last ] && ok "tm save writes a save (resurrect from the package)" || fail "no save written"
as_user tmux -S "/home/tester/.tmx/tmux-$(id -u tester)/default" kill-server 2>/dev/null

apt-get remove -y -qq brasa >/dev/null 2>&1
{ [ ! -e /usr/share/brasa ] && [ ! -e /usr/bin/tm ] && [ ! -e /usr/bin/brasa ] && [ ! -e /usr/share/keyrings/brasa-archive-keyring.gpg ]; } && ok "removing the package removes its files" || fail "files left after removal"
[ "$fails" = 0 ] && echo "all passed" || echo "$fails failed"
exit $(( fails > 0 ))
INNER

status=0
for v in ${UBUNTU:-22.04 24.04}; do
  image=$(sed -n "s/^FROM \(ubuntu:$v@sha256:[0-9a-f]*\) AS.*/\1/p" "$REPO/tests/Dockerfile")
  [ -n "$image" ] || { echo "No pinned ubuntu:$v image in tests/Dockerfile." >&2; exit 1; }
  echo "== Ubuntu $v: $(basename "$deb") =="
  docker run --rm -v "$deb:/pkg/brasa.deb:ro" "$image" bash -c "$script" || status=1
done
exit $status
