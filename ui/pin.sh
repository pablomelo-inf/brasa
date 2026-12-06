#!/usr/bin/env bash
# Pins the brasa-ui of release vVERSION in bin/tm: UI_VERSION and each file's SHA256, read from the
# release's SHA256SUMS. Run it once the release workflow has published the release, review, commit.
# "make ui-pin VERSION=x.y.z". tm ui-install then downloads exactly those files, or refuses.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
v=${1:-}
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Usage: make ui-pin VERSION=x.y.z" >&2; exit 1; }
base=$(sed -n 's/^UI_BASE=//p' "$REPO/bin/tm")
sums=$(curl -fsSL --proto '=https' --proto-redir '=https' "$base/v$v/SHA256SUMS")
sha() { awk -v f="$1" '$2 == f { print $1 }' <<<"$sums"; }
x86=$(sha brasa-ui-x86_64-linux)
arm=$(sha brasa-ui-aarch64-linux)
for h in "$x86" "$arm"; do
  [[ $h =~ ^[0-9a-f]{64}$ ]] || { echo "SHA256SUMS of v$v lacks a file or is malformed:" >&2; echo "$sums" >&2; exit 1; }
done
sed -i -e "s/^UI_VERSION=.*/UI_VERSION=$v/" -e "s/^UI_SHA256_X86_64=.*/UI_SHA256_X86_64=$x86/" \
  -e "s/^UI_SHA256_AARCH64=.*/UI_SHA256_AARCH64=$arm/" "$REPO/bin/tm"
echo "Pinned brasa-ui $v in bin/tm. Review with: git diff bin/tm"
