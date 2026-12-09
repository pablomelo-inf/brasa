#!/usr/bin/env bash
# Puts the APT repository's files in the .deb being built (packaging/deb.sh runs this):
#   packaging/apt-stage.sh STAGE
#   /usr/share/keyrings/brasa-archive-keyring.gpg   the public key of the repository (replaced by updates,
#                                                   so a new key arrives with the package)
#   /etc/apt/sources.list.d/brasa.sources           the repository, a conffile: a change or a deletion by
#                                                   the user is kept, and purge removes it
# The key is packaging/apt/brasa-archive-keyring.gpg, or BRASA_APT_KEYRING (the tests use a throwaway one).
# Without a key file nothing is added and the package builds as before: a package must never carry a key
# nobody chose. The key file must hold exactly one public key and no secret key material.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ $# -eq 1 ] || { echo "Usage: packaging/apt-stage.sh STAGE" >&2; exit 1; }
stage=$1
[ -d "$stage/DEBIAN" ] || { echo "$stage is not a package folder (no DEBIAN)." >&2; exit 1; }
keyring=${BRASA_APT_KEYRING:-$REPO/packaging/apt/brasa-archive-keyring.gpg}
if [ ! -f "$keyring" ]; then
  echo "note: no APT keyring ($keyring): the package does not add the repository." >&2
  exit 0
fi
command -v gpg >/dev/null || { echo "gpg is needed to check the APT keyring." >&2; exit 1; }

# Read it in a throwaway home, never the builder's keyring.
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
chmod 700 "$home"
info=$(GNUPGHOME=$home gpg --batch --quiet --show-keys --with-colons "$keyring" 2>/dev/null) \
  || { echo "$keyring is not a readable keyring." >&2; exit 1; }
grep -qE '^(sec|ssb):' <<<"$info" && { echo "$keyring holds SECRET key material: refusing to package it." >&2; exit 1; }
[ "$(grep -c '^pub:' <<<"$info")" = 1 ] || { echo "$keyring must hold exactly one public key." >&2; exit 1; }

install -D -m 644 "$keyring" "$stage/usr/share/keyrings/brasa-archive-keyring.gpg"
install -D -m 644 "$REPO/packaging/apt/brasa.sources" "$stage/etc/apt/sources.list.d/brasa.sources"
echo /etc/apt/sources.list.d/brasa.sources >> "$stage/DEBIAN/conffiles"
chmod 644 "$stage/DEBIAN/conffiles"
echo "APT repository files added to the package (key $(awk -F: '$1 == "fpr" { print $10; exit }' <<<"$info"))."
