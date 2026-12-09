#!/usr/bin/env bash
# Tags and pushes release vVERSION, only when it is safe: you are on main, main is the same commit as
# origin/main (so the release PR is merged and pulled), no tracked file is changed, bin/tm, ui/Cargo.toml and
# CHANGELOG.md are at VERSION (what release.yml checks against the tag) and the tag exists nowhere yet.
# A tag does not move: made on the wrong commit it has to be deleted and made again, so nothing is made unless
# every check passes. "make release-tag VERSION=x.y.z", after "make release-prep" and the merge of its PR.
# RELEASE_ROOT points the script at another clone (the tests use it); by default it is this repository.
set -euo pipefail
ROOT=${RELEASE_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}
v=${1:-}
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Usage: make release-tag VERSION=x.y.z" >&2; exit 1; }
tag=v$v
git() { command git -C "$ROOT" "$@"; }
die() { echo "$*" >&2; exit 1; }

[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || die "Not on main: git checkout main && git pull --ff-only"
git fetch -q origin main --tags || die "Could not reach origin."
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] \
  || die "main is not the same commit as origin/main: is the release PR merged? git pull --ff-only"
git diff --quiet HEAD -- || die "A tracked file has changes: commit or undo them first."

tm=$(sed -n 's/^TM_VERSION=//p' "$ROOT/bin/tm")
ui=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/ui/Cargo.toml" | head -1)
[ "$tm" = "$v" ] || die "TM_VERSION is $tm in bin/tm, not $v: is the release PR merged?"
[ "$ui" = "$v" ] || die "version is $ui in ui/Cargo.toml, not $v."
grep -qx "## $v" "$ROOT/CHANGELOG.md" || die "No '## $v' section in CHANGELOG.md."

# The fetch above brought in the tags of origin too, so this sees a tag that exists only there as well.
git rev-parse -q --verify "refs/tags/$tag" >/dev/null && die "The tag $tag already exists (here or on origin)."

git tag "$tag"
git push -q origin "refs/tags/$tag"
echo "Tagged $tag at $(git rev-parse --short HEAD) and pushed it: the release workflow starts."
