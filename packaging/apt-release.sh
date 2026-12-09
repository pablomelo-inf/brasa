#!/usr/bin/env bash
# What the release workflow does to publish the APT repository, as a script so the tests run the same code:
#   packaging/apt-release.sh NEW_DEBS PREVIOUS_REPO OUT
# NEW_DEBS holds the .deb files of the release; PREVIOUS_REPO is the repository published before (a folder
# that may not exist: the first release); OUT gets the new repository, with the newest versions of both.
# The signing subkey comes in the environment, never in a file:
#   APT_SIGNING_KEY      the secret subkey, base64 (what the "apt-release" environment holds)
#   APT_SIGNING_KEY_ID   the fingerprint of that subkey
# It imports the key in a throwaway home, builds and signs with packaging/apt.sh, then checks the result
# against the public key shipped in the .deb (packaging/apt/brasa-archive-keyring.gpg, or BRASA_APT_KEYRING):
# a repository that the key in the package does not verify would break "apt update" for every user, so it is
# refused here and nothing is published.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ $# -eq 3 ] || { echo "Usage: packaging/apt-release.sh NEW_DEBS PREVIOUS_REPO OUT" >&2; exit 1; }
new=$1 prev=$2 out=$3
: "${APT_SIGNING_KEY:?APT_SIGNING_KEY is not set}" "${APT_SIGNING_KEY_ID:?APT_SIGNING_KEY_ID is not set}"
[[ $APT_SIGNING_KEY_ID =~ ^[0-9A-Fa-f]{40}$ ]] || { echo "APT_SIGNING_KEY_ID must be a 40-digit fingerprint." >&2; exit 1; }
shipped=${BRASA_APT_KEYRING:-$REPO/packaging/apt/brasa-archive-keyring.gpg}
[ -f "$shipped" ] || { echo "No public key to check against: $shipped" >&2; exit 1; }
for tool in gpg gpgv base64; do command -v "$tool" >/dev/null || { echo "$tool is needed." >&2; exit 1; }; done
[ -d "$new" ] || { echo "No such folder: $new" >&2; exit 1; }

work=$(mktemp -d)
trap 'gpgconf --homedir "$work/gnupg" --kill gpg-agent 2>/dev/null; rm -rf "$work"' EXIT
mkdir -m 700 "$work/gnupg"
export GNUPGHOME=$work/gnupg
base64 -d <<<"$APT_SIGNING_KEY" | gpg --batch --quiet --import 2>/dev/null \
  || { echo "APT_SIGNING_KEY is not a key (base64 of gpg --export-secret-subkeys)." >&2; exit 1; }
# The signing subkey must be in the keyring, and secret: the id names it, and gpg lists it among the secret subkeys.
gpg --batch --list-secret-keys --with-colons --with-subkey-fingerprints 2>/dev/null \
  | awk -F: -v want="${APT_SIGNING_KEY_ID^^}" '$1 == "fpr" && toupper($10) == want { found = 1 } END { exit !found }' \
  || { echo "APT_SIGNING_KEY has no secret subkey $APT_SIGNING_KEY_ID." >&2; exit 1; }

# The subkey's end. The key users hold stops verifying the day it expires, and they only get a renewed one with a
# release (the package ships it), so this refuses an expired subkey and warns well before the end:
# APT_KEY_WARN_DAYS before it (90 by default). See docs/apt-key.md. APT_NOW moves the clock (the tests use it).
ends=$(gpg --batch --list-secret-keys --with-colons --with-subkey-fingerprints 2>/dev/null \
  | awk -F: -v want="${APT_SIGNING_KEY_ID^^}" '$1 == "ssb" { e = $7 } $1 == "fpr" && toupper($10) == want && last == "ssb" { print e } { last = $1 }')
if [ -n "$ends" ]; then
  now=${APT_NOW:-$(date +%s)}
  [ "$ends" -gt "$now" ] || { echo "The signing subkey has expired: renew it first (docs/apt-key.md)." >&2; exit 1; }
  left=$(( (ends - now) / 86400 ))
  if [ "$left" -lt "${APT_KEY_WARN_DAYS:-90}" ]; then
    echo "::warning::The APT signing subkey expires in $left days: renew it and release the new keyring before then (docs/apt-key.md)." >&2
  fi
fi

# The newest versions of what was published and what is new, together (apt.sh keeps the newest few).
debs=$work/debs
mkdir "$debs"
if [ -d "$prev/pool/main/b/brasa" ]; then
  find "$prev/pool/main/b/brasa" -maxdepth 1 -type f -name 'brasa_*.deb' -exec cp -t "$debs" {} +
fi
find "$new" -maxdepth 1 -type f -name 'brasa_*.deb' -exec cp -t "$debs" {} +

"$REPO/packaging/apt.sh" "$debs" "$out" "$APT_SIGNING_KEY_ID!"

# The check that matters: the key users have verifies what was just signed (gpgv trusts only that keyring).
suite=$out/dists/stable
gpgv --keyring "$shipped" "$suite/InRelease" >/dev/null 2>&1 \
  || { echo "The key shipped in the package does not verify InRelease: not published." >&2; rm -rf "$out"; exit 1; }
gpgv --keyring "$shipped" "$suite/Release.gpg" "$suite/Release" >/dev/null 2>&1 \
  || { echo "The key shipped in the package does not verify Release.gpg: not published." >&2; rm -rf "$out"; exit 1; }
# The sources file the instructions download is the one the package ships.
cp "$REPO/packaging/apt/brasa.sources" "$out/brasa.sources"
echo "Verified with the key shipped in the package."
