#!/usr/bin/env bash
# Prepares the commit of release vVERSION: TM_VERSION in bin/tm, the window's version in ui/Cargo.toml and
# Cargo.lock, and the "## Unreleased" section of CHANGELOG.md renamed to "## VERSION" (a new empty
# Unreleased opens above it). These are exactly the three things release.yml checks against the tag.
# "make release-prep VERSION=x.y.z", then review (git diff), commit, open a PR; after its merge, "make release-tag".
# The pinned window (UI_VERSION and hashes) is NOT touched: "make ui-pin" does it once the release exists.
# RELEASE_ROOT points the script at another tree (the tests use it); by default it is this repository.
set -euo pipefail
ROOT=${RELEASE_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}
v=${1:-}
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Usage: make release-prep VERSION=x.y.z" >&2; exit 1; }

current=$(sed -n 's/^TM_VERSION=//p' "$ROOT/bin/tm")
[[ $current =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "TM_VERSION not found in bin/tm." >&2; exit 1; }
[ "$v" != "$current" ] && [ "$(printf '%s\n%s\n' "$current" "$v" | sort -V | tail -1)" = "$v" ] \
  || { echo "$v is not newer than the current $current." >&2; exit 1; }

# Something must be waiting to be released.
changes=$(awk '/^## Unreleased$/ { f = 1; next } /^## / { f = 0 } f' "$ROOT/CHANGELOG.md")
[ -n "$(tr -d '[:space:]' <<<"$changes")" ] || { echo "CHANGELOG.md has nothing under '## Unreleased'." >&2; exit 1; }

sed -i "s/^TM_VERSION=.*/TM_VERSION=$v/" "$ROOT/bin/tm"
# The first "version =" is the package's own (the dependencies come after [package]).
sed -i "0,/^version = \".*\"$/s//version = \"$v\"/" "$ROOT/ui/Cargo.toml"
# In Cargo.lock only the line right after name = "brasa".
sed -i "/^name = \"brasa\"$/{n;s/^version = \".*\"$/version = \"$v\"/}" "$ROOT/ui/Cargo.lock"
# Unreleased becomes the new version; a fresh empty Unreleased goes above it.
sed -i "s/^## Unreleased$/## Unreleased\n\n## $v/" "$ROOT/CHANGELOG.md"

echo "Prepared $v (was $current). Review with: git diff"
