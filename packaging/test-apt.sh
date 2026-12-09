#!/usr/bin/env bash
# Tests packaging/apt.sh: builds a repository from made-up brasa packages with a throwaway key, checks its
# layout and signatures, then uses it with apt in clean Ubuntu containers (install, upgrade, and the
# refusals: a tampered file, a key that did not sign it). "make apt-test". UBUNTU=24.04 tests one version.
# Nothing here touches the real keyring, the network or the user's sessions.
# shellcheck disable=SC2015 # "A && ok || fail" is the test idiom: ok and fail only print and count
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
for tool in docker dpkg-deb gpg apt-ftparchive; do
  command -v "$tool" >/dev/null || { echo "$tool is needed." >&2; exit 1; }
done
work=$(mktemp -d)
trap 'gpgconf --homedir "$work/gnupg" --kill gpg-agent 2>/dev/null; rm -rf "$work"' EXIT
fails=0
ok()   { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; fails=$((fails + 1)); }

# A throwaway key (no passphrase, like the one the CI holds) and another that never signs anything.
export GNUPGHOME=$work/gnupg
mkdir -m 700 "$GNUPGHOME"
# Like the real one: a primary key that only certifies, and a signing subkey (the only part the CI holds).
gpg --batch --quiet --passphrase '' --quick-gen-key "brasa test repository" ed25519 cert never 2>/dev/null
key=$(gpg --batch --list-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')
gpg --batch --quiet --passphrase '' --quick-add-key "$key" ed25519 sign 2y 2>/dev/null
sub=$(gpg --batch --list-keys --with-colons --with-subkey-fingerprints | awk -F: '$1 == "fpr" { n++; if (n == 2) { print $10; exit } }')
other=$work/other
mkdir -m 700 "$other"
GNUPGHOME=$other gpg --batch --quiet --passphrase '' --quick-gen-key "someone else" ed25519 sign never 2>/dev/null
GNUPGHOME=$other gpg --batch --export > "$work/other.gpg"

# Made-up packages: brasa 1.0.0 to 1.4.0 for both architectures, plus one that is not brasa.
mkdeb() { # name version arch [depends]
  local d=$work/build/$1_$2_$3
  mkdir -p "$d/DEBIAN" "$d/usr/share/$1"
  printf 'Package: %s\nVersion: %s\nArchitecture: %s\nMaintainer: test <test@example.invalid>\nDescription: test package\n' "$1" "$2" "$3" > "$d/DEBIAN/control"
  # Like the real package, the release one needs what only the distribution's own sources have.
  [ -z "${4:-}" ] || printf 'Depends: %s\n' "$4" >> "$d/DEBIAN/control"
  echo "$2" > "$d/usr/share/$1/version"
  dpkg-deb --root-owner-group --build "$d" "$work/debs/$1_$2_$3.deb" >/dev/null
}
mkdir -p "$work/debs"
for v in 1.0.0 1.1.0 1.2.0 1.3.0 1.4.0; do for a in amd64 arm64; do mkdeb brasa $v "$a"; done; done

repo=$work/repo
KEEP=3 "$REPO/packaging/apt.sh" "$work/debs" "$repo" "$key" >/dev/null && ok "apt.sh builds the repository" || { fail "apt.sh failed"; exit 1; }

# --- layout ---
suite=$repo/dists/stable
for f in Release InRelease Release.gpg main/binary-amd64/Packages main/binary-amd64/Packages.gz main/binary-arm64/Packages.gz; do
  [ -s "$suite/$f" ] || fail "missing $f"
done
[ -s "$repo/brasa-archive-keyring.gpg" ] && [ -s "$repo/brasa-archive-keyring.asc" ] && ok "layout: Release, InRelease, Release.gpg, Packages per architecture, the public key" || fail "layout incomplete"
pool=$(cd "$repo/pool/main/b/brasa" && printf '%s ' *.deb)
[ "$pool" = "brasa_1.2.0_amd64.deb brasa_1.2.0_arm64.deb brasa_1.3.0_amd64.deb brasa_1.3.0_arm64.deb brasa_1.4.0_amd64.deb brasa_1.4.0_arm64.deb " ] \
  && ok "only the 3 newest versions of each architecture are kept" || fail "pool: $pool"
grep -q '^Filename: pool/main/b/brasa/brasa_1.4.0_amd64.deb$' "$suite/main/binary-amd64/Packages" && ok "Filename is relative to the repository root" || fail "Filename wrong"
grep -q '^Architecture: arm64' "$suite/main/binary-amd64/Packages" && fail "arm64 package in the amd64 index" || ok "each index holds its own architecture"
grep -qE '^(Suite: stable|Codename: stable|Origin: brasa)$' "$suite/Release" && ! grep -q '^Valid-Until' "$suite/Release" && ok "Release names the suite and has no expiry" || fail "Release fields"

# --- signatures (checked by gpg itself, with only the exported public key) ---
v=$work/verify
mkdir -m 700 "$v"
GNUPGHOME=$v gpg --batch --quiet --import "$repo/brasa-archive-keyring.asc" 2>/dev/null
GNUPGHOME=$v gpg --batch --verify "$suite/InRelease" 2>/dev/null && ok "InRelease verifies with the exported key" || fail "InRelease does not verify"
GNUPGHOME=$v gpg --batch --verify "$suite/Release.gpg" "$suite/Release" 2>/dev/null && ok "Release.gpg verifies with the exported key" || fail "Release.gpg does not verify"
cp "$suite/Release" "$work/Release.bad"; echo x >> "$work/Release.bad"
GNUPGHOME=$v gpg --batch --verify "$suite/Release.gpg" "$work/Release.bad" 2>/dev/null && fail "a changed Release still verifies" || ok "a changed Release does not verify"

# --- arguments are refused when wrong ---
"$REPO/packaging/apt.sh" "$work/debs" "$work/x" 'not a key' >/dev/null 2>&1 && fail "a bad key id was accepted" || ok "a malformed key id is refused"
mkdir "$work/empty"
"$REPO/packaging/apt.sh" "$work/empty" "$work/x" "$key" >/dev/null 2>&1 && fail "an empty folder was accepted" || ok "no packages: refused"
mkdeb other 1.0.0 amd64
cp "$work/debs/other_1.0.0_amd64.deb" "$work/debs/brasa_9.9.9_amd64.deb"
"$REPO/packaging/apt.sh" "$work/debs" "$work/x" "$key" >/dev/null 2>&1 && fail "another package named like brasa was accepted" || ok "a file that is not the brasa package is refused"
rm -f "$work/debs/brasa_9.9.9_amd64.deb"

# --- the files the .deb carries (packaging/apt-stage.sh) ---
stagedir() { rm -rf "$work/stage"; mkdir -p "$work/stage/DEBIAN"; }
stagedir
env -u BRASA_APT_KEYRING BRASA_APT_KEYRING="$work/none.gpg" "$REPO/packaging/apt-stage.sh" "$work/stage" >/dev/null 2>&1
{ [ ! -e "$work/stage/etc" ] && [ ! -e "$work/stage/usr" ] && [ ! -e "$work/stage/DEBIAN/conffiles" ]; } \
  && ok "without a key file the package gets nothing (it builds as before)" || fail "files staged with no key"
BRASA_APT_KEYRING="$repo/brasa-archive-keyring.gpg" "$REPO/packaging/apt-stage.sh" "$work/stage" >/dev/null 2>&1 && ok "a public key file is staged" || fail "staging the public key failed"
[ "$(stat -c %a "$work/stage/usr/share/keyrings/brasa-archive-keyring.gpg")" = 644 ] && [ "$(stat -c %a "$work/stage/etc/apt/sources.list.d/brasa.sources")" = 644 ] \
  && cmp -s "$work/stage/usr/share/keyrings/brasa-archive-keyring.gpg" "$repo/brasa-archive-keyring.gpg" && ok "the key and the sources file are staged, 644" || fail "staged files wrong"
[ "$(cat "$work/stage/DEBIAN/conffiles")" = /etc/apt/sources.list.d/brasa.sources ] && ok "the sources file is a conffile (a change or a deletion by the user is kept)" || fail "conffiles: $(cat "$work/stage/DEBIAN/conffiles" 2>/dev/null)"
src=$work/stage/etc/apt/sources.list.d/brasa.sources
grep -q '^Signed-By: /usr/share/keyrings/brasa-archive-keyring.gpg$' "$src" && grep -q '^URIs: https://' "$src" && ! grep -rqi 'apt-key\|trusted.gpg\|trusted=yes' "$src" \
  && ok "the key is trusted for this repository only (Signed-By, https, no trusted=yes)" || fail "sources file: $(cat "$src")"
# A private key must never be packaged, nor a keyring of several keys.
secret=$work/secret.gpg
gpg --batch --export-secret-keys "$key" > "$secret"
stagedir; BRASA_APT_KEYRING="$secret" "$REPO/packaging/apt-stage.sh" "$work/stage" >/dev/null 2>&1 \
  && fail "a keyring with a SECRET key was accepted" || ok "a keyring holding secret key material is refused"
cat "$repo/brasa-archive-keyring.gpg" "$work/other.gpg" > "$work/two.gpg"
stagedir; BRASA_APT_KEYRING="$work/two.gpg" "$REPO/packaging/apt-stage.sh" "$work/stage" >/dev/null 2>&1 \
  && fail "a keyring of two keys was accepted" || ok "a keyring of more than one key is refused"
echo "not a keyring" > "$work/junk.gpg"
stagedir; BRASA_APT_KEYRING="$work/junk.gpg" "$REPO/packaging/apt-stage.sh" "$work/stage" >/dev/null 2>&1 \
  && fail "junk was accepted as a keyring" || ok "a file that is not a keyring is refused"
# A tiny package with those files, installed in the containers below.
stagedir
BRASA_APT_KEYRING="$repo/brasa-archive-keyring.gpg" "$REPO/packaging/apt-stage.sh" "$work/stage" >/dev/null 2>&1
printf 'Package: brasa-aptfiles\nVersion: 1\nArchitecture: all\nMaintainer: test <test@example.invalid>\nDescription: the files of the apt repository\n' > "$work/stage/DEBIAN/control"
dpkg-deb --root-owner-group --build "$work/stage" "$work/aptfiles.deb" >/dev/null

# --- the release script (packaging/apt-release.sh), with the signing subkey only, as the CI has it ---
pubkey=$work/pub.gpg
gpg --batch --export "$key" > "$pubkey"
secret_b64=$(gpg --batch --export-secret-subkeys "$key" | base64 -w0)
mkdir -p "$work/new"
for a in amd64 arm64; do mkdeb brasa 1.5.0 "$a" "tmux (>= 3.2)"; mv "$work/debs/brasa_1.5.0_$a.deb" "$work/new/"; done
release() { APT_SIGNING_KEY=$secret_b64 APT_SIGNING_KEY_ID=$sub BRASA_APT_KEYRING=$pubkey "$REPO/packaging/apt-release.sh" "$@"; }
rel=$work/rel
release "$work/new" "$repo" "$rel" >/dev/null 2>&1 && ok "apt-release.sh signs with the subkey and verifies with the shipped key" || { fail "apt-release.sh failed"; rel=$repo; }
cmp -s "$rel/brasa.sources" "$REPO/packaging/apt/brasa.sources" && ok "the sources file the instructions download is the packaged one" || fail "brasa.sources not published"
pool=$(cd "$rel/pool/main/b/brasa" && printf '%s ' *.deb)
[ "$pool" = "brasa_1.3.0_amd64.deb brasa_1.3.0_arm64.deb brasa_1.4.0_amd64.deb brasa_1.4.0_arm64.deb brasa_1.5.0_amd64.deb brasa_1.5.0_arm64.deb " ] \
  && ok "the new release joins the published ones, the oldest leaves" || fail "pool after release: $pool"
release "$work/new" "$work/nothing-published-yet" "$work/first" >/dev/null 2>&1 && [ "$(find "$work/first/pool/main/b/brasa" -name '*.deb' | wc -l)" = 2 ] \
  && ok "the first release works with nothing published before" || fail "first release"
APT_SIGNING_KEY=$secret_b64 APT_SIGNING_KEY_ID=$sub BRASA_APT_KEYRING="$work/other.gpg" "$REPO/packaging/apt-release.sh" "$work/new" "$repo" "$work/bad1" >/dev/null 2>&1 \
  && fail "a repository the shipped key cannot verify was accepted" || { [ ! -e "$work/bad1" ] && ok "a signature the key in the package does not verify is refused, nothing left behind"; } || fail "bad1 left behind"
APT_SIGNING_KEY=$secret_b64 APT_SIGNING_KEY_ID=0000000000000000000000000000000000000000 BRASA_APT_KEYRING=$pubkey "$REPO/packaging/apt-release.sh" "$work/new" "$repo" "$work/bad2" >/dev/null 2>&1 \
  && fail "a key id not in the key was accepted" || ok "a signing key id that is not in the key is refused"
APT_SIGNING_KEY=$(printf "not a key" | base64 -w0) APT_SIGNING_KEY_ID=$sub BRASA_APT_KEYRING=$pubkey "$REPO/packaging/apt-release.sh" "$work/new" "$repo" "$work/bad3" >/dev/null 2>&1 \
  && fail "junk was accepted as the key" || ok "something that is not a key is refused"
env -u APT_SIGNING_KEY BRASA_APT_KEYRING="$pubkey" APT_SIGNING_KEY_ID="$sub" "$REPO/packaging/apt-release.sh" "$work/new" "$repo" "$work/bad4" >/dev/null 2>&1 \
  && fail "no key was accepted" || ok "without the key in the environment it stops"
# The subkey's end: the key users hold stops verifying the day it expires, so a release warns long before and
# refuses an expired one. APT_NOW moves the script's clock.
ends=$(gpg --batch --list-secret-keys --with-colons --with-subkey-fingerprints "$key" 2>/dev/null \
  | awk -F: '$1 == "ssb" { e = $7 } $1 == "fpr" && toupper($10) == toupper(want) && last == "ssb" { print e } { last = $1 }' want="$sub")
[[ $ends =~ ^[0-9]+$ ]] || fail "the test subkey has no expiry date: [$ends]"
warn=$(APT_NOW=$((ends - 10 * 86400)) release "$work/new" "$repo" "$work/near" 2>&1 >/dev/null)
[ -d "$work/near" ] && grep -q 'expires in 10 days' <<<"$warn" \
  && ok "a subkey that ends in 10 days still signs, with a warning that says so" || fail "near expiry: [$warn]"
release "$work/new" "$repo" "$work/far" 2>&1 >/dev/null | grep -q expires \
  && fail "a warning two years before the end" || ok "no warning while the subkey has time"
APT_NOW=$((ends + 86400)) release "$work/new" "$repo" "$work/expired" >/dev/null 2>&1 \
  && fail "an expired subkey signed" || { [ ! -e "$work/expired" ] && ok "an expired subkey is refused, nothing left behind"; } || fail "expired left behind"

# --- apt, in clean Ubuntu containers ---
read -r -d '' script <<'INNER' || true
set -u
fails=0
ok()   { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; fails=$((fails + 1)); }
export DEBIAN_FRONTEND=noninteractive
rm -rf /etc/apt/sources.list.d/* /etc/apt/sources.list
cp /repo/brasa-archive-keyring.gpg /usr/share/keyrings/brasa-archive-keyring.gpg
cat > /etc/apt/sources.list.d/brasa.sources <<SRC
Types: deb
URIs: file:///repo
Suites: stable
Components: main
Signed-By: /usr/share/keyrings/brasa-archive-keyring.gpg
SRC
apt-get update >/tmp/up.log 2>&1 && ok "apt update reads the signed repository" || { fail "apt update: $(tail -4 /tmp/up.log)"; exit 1; }
[ "$(apt-cache policy brasa | sed -n 's/.*Candidate: //p')" = 1.4.0 ] && ok "the candidate is the newest version" || fail "candidate: $(apt-cache policy brasa | head -3)"
apt-get install -y -qq brasa=1.2.0 >/tmp/in.log 2>&1 && [ "$(cat /usr/share/brasa/version)" = 1.2.0 ] && ok "apt installs an old version" || fail "install 1.2.0: $(tail -3 /tmp/in.log)"
apt-get upgrade -y -qq >/tmp/upg.log 2>&1; [ "$(cat /usr/share/brasa/version)" = 1.4.0 ] && ok "apt upgrade brings the newest" || fail "upgrade left $(cat /usr/share/brasa/version)"
apt-get remove -y -qq brasa >/dev/null 2>&1; [ ! -e /usr/share/brasa ] && ok "apt remove removes it" || fail "left behind"

# The way the README tells users to start: the very same sources file is already there, so dpkg asks nothing.
cp /aptsrc /etc/apt/sources.list.d/brasa.sources
dpkg -i /aptfiles.deb </dev/null >/tmp/same.log 2>&1 && ok "a sources file identical to the package's is accepted with no question" || fail "conffile question or error: $(tail -3 /tmp/same.log)"
dpkg -P brasa-aptfiles >/dev/null 2>&1; rm -f /etc/apt/sources.list.d/brasa.sources
# The package's own files: installed, a user's change survives removal, purge takes everything.
dpkg -i /aptfiles.deb >/dev/null 2>&1; [ -f /etc/apt/sources.list.d/brasa.sources ] && [ -f /usr/share/keyrings/brasa-archive-keyring.gpg ] \
  && ok "installing the package adds the sources file and the key" || fail "package files missing"
echo "# changed by the user" >> /etc/apt/sources.list.d/brasa.sources
dpkg -r brasa-aptfiles >/dev/null 2>&1
{ [ -f /etc/apt/sources.list.d/brasa.sources ] && [ ! -e /usr/share/keyrings/brasa-archive-keyring.gpg ]; } \
  && ok "removing it removes the key but keeps the sources file the user changed" || fail "remove left the wrong files"
dpkg -P brasa-aptfiles >/dev/null 2>&1
[ ! -e /etc/apt/sources.list.d/brasa.sources ] && ok "purging removes the sources file too" || fail "purge left the sources file"
# The repository under test again: the key and the sources the way the tests above wrote them.
rm -rf /etc/apt/sources.list.d/*
cp /repo/brasa-archive-keyring.gpg /usr/share/keyrings/brasa-archive-keyring.gpg
cat > /etc/apt/sources.list.d/brasa.sources <<SRC
Types: deb
URIs: file:///repo
Suites: stable
Components: main
Signed-By: /usr/share/keyrings/brasa-archive-keyring.gpg
SRC
# A tampered copy: the index changes under the signature.
rm -rf /tmp/bad; cp -r /repo /tmp/bad
echo "# tampered" >> /tmp/bad/dists/stable/main/binary-amd64/Packages
gzip -9nc /tmp/bad/dists/stable/main/binary-amd64/Packages > /tmp/bad/dists/stable/main/binary-amd64/Packages.gz
sed -i 's#file:///repo#file:///tmp/bad#' /etc/apt/sources.list.d/brasa.sources
rm -rf /var/lib/apt/lists/*
apt-get update >/tmp/bad.log 2>&1
echo "--- tampered: $(grep -E '^(E|W|Err):' /tmp/bad.log | head -3 | tr '\n' '|')"
{ grep -qiE 'hash sum mismatch|unexpected size|failed to fetch' /tmp/bad.log && ! apt-get install -y -qq brasa >/dev/null 2>&1; } \
  && ok "a tampered index is refused (hash does not match the signed Release)" || fail "tampered: $(tail -3 /tmp/bad.log)"

# A repository signed by a key the user did not trust.
sed -i 's#file:///tmp/bad#file:///repo#' /etc/apt/sources.list.d/brasa.sources
cp /other.gpg /usr/share/keyrings/brasa-archive-keyring.gpg
rm -rf /var/lib/apt/lists/*
apt-get update >/tmp/key.log 2>&1
echo "--- wrong key: $(grep -E '^(E|W|Err):' /tmp/key.log | head -3 | tr '\n' '|')"
{ grep -qE 'NO_PUBKEY|not signed|BADSIG|signature' /tmp/key.log && ! apt-get install -y -qq brasa >/dev/null 2>&1; } \
  && ok "a repository signed by another key is refused" || fail "the wrong key was accepted: $(tail -3 /tmp/key.log)"
[ "$fails" = 0 ] && echo "all passed" || echo "$fails failed"
exit $(( fails > 0 ))
INNER

status=0
for ubuntu in ${UBUNTU:-22.04 24.04}; do
  image=$(sed -n "s/^FROM \(ubuntu:$ubuntu@sha256:[0-9a-f]*\) AS.*/\1/p" "$REPO/tests/Dockerfile")
  [ -n "$image" ] || { echo "No pinned ubuntu:$ubuntu image in tests/Dockerfile." >&2; exit 1; }
  echo "== Ubuntu $ubuntu: apt uses the repository =="
  # The repository the release script made, used with the packaging's own sources file.
  UBUNTU=$ubuntu BRASA_APT_KEYRING=$pubkey "$REPO/packaging/apt-verify.sh" "$rel" 1.5.0 || status=1
  docker run --rm -v "$repo:/repo:ro" -v "$work/other.gpg:/other.gpg:ro" -v "$work/aptfiles.deb:/aptfiles.deb:ro" -v "$work/stage/etc/apt/sources.list.d/brasa.sources:/aptsrc:ro" "$image" bash -c "$script" || status=1
done
[ "$fails" = 0 ] && [ "$status" = 0 ]
