#!/usr/bin/env bash
# Pins the brasa window of release vVERSION in bin/tm: UI_VERSION and each file's SHA256, read from the
# release's SHA256SUMS (downloaded, or the file given as the second argument: the release workflow gives it
# the one it just made). tm ui-install then downloads exactly those files, or refuses.
# "make ui-pin VERSION=x.y.z" pins a release already published, by hand. PIN_ROOT points at another tree (tests).
set -euo pipefail
REPO=${PIN_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}
v=${1:-}
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Usage: make ui-pin VERSION=x.y.z" >&2; exit 1; }
if [ -n "${2:-}" ]; then
  sums=$(cat "$2")
else
  base=$(sed -n 's/^UI_BASE=//p' "$REPO/bin/tm")
  sums=$(curl -fsSL --proto '=https' --proto-redir '=https' "$base/v$v/SHA256SUMS")
fi
sha() { awk -v f="$1" '$2 == f { print $1 }' <<<"$sums"; }
x86=$(sha brasa-x86_64-linux)
arm=$(sha brasa-aarch64-linux)
for h in "$x86" "$arm"; do
  [[ $h =~ ^[0-9a-f]{64}$ ]] || { echo "SHA256SUMS of v$v lacks a file or is malformed:" >&2; echo "$sums" >&2; exit 1; }
done
sed -i -e "s/^UI_VERSION=.*/UI_VERSION=$v/" -e "s/^UI_SHA256_X86_64=.*/UI_SHA256_X86_64=$x86/" \
  -e "s/^UI_SHA256_AARCH64=.*/UI_SHA256_AARCH64=$arm/" "$REPO/bin/tm"
echo "Pinned brasa $v in bin/tm. Review with: git diff bin/tm"
