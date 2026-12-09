#!/usr/bin/env bash
# Builds brasa's APT repository from the .deb files of the releases, signed:
#   packaging/apt.sh DEBS_DIR OUT_DIR KEY_ID
# DEBS_DIR holds brasa_VERSION_ARCH.deb files (amd64 and arm64); OUT_DIR gets the repository:
#   dists/stable/{Release,InRelease,Release.gpg} and dists/stable/main/binary-ARCH/Packages(.gz)
#   pool/main/b/brasa/*.deb (the KEEP newest versions of each architecture, 3 by default)
#   brasa-archive-keyring.gpg and brasa-archive-keyring.asc: the public key, to put in /usr/share/keyrings
# KEY_ID is the signing (sub)key; gpg finds it in GNUPGHOME. The private key never leaves gpg: this script
# only asks it to sign. No network. It is the same script the release workflow and the tests run.
set -euo pipefail
usage() { echo "Usage: packaging/apt.sh DEBS_DIR OUT_DIR KEY_ID" >&2; exit 1; }
[ $# -eq 3 ] || usage
debs=$1 out=$2 key=$3
[[ $key =~ ^[0-9A-Fa-f]{16,40}!?$ ]] || { echo "KEY_ID must be a hex key id or fingerprint (add ! to force a subkey)." >&2; exit 1; }
keep=${KEEP:-3}
[[ $keep =~ ^[1-9][0-9]*$ ]] || { echo "KEEP must be a positive number." >&2; exit 1; }
for tool in apt-ftparchive dpkg-deb gpg gzip; do
  command -v "$tool" >/dev/null || { echo "$tool is needed (apt-utils, dpkg, gnupg)." >&2; exit 1; }
done
[ -d "$debs" ] || { echo "No such folder: $debs" >&2; exit 1; }

archs=(amd64 arm64)
rm -rf "$out"
mkdir -p "$out/pool/main/b/brasa"

# Only plain files that really are brasa packages for a known architecture; the newest KEEP per architecture.
for arch in "${archs[@]}"; do
  list=()
  for f in "$debs"/brasa_*_"$arch".deb; do
    [ -e "$f" ] || continue
    [ -f "$f" ] && [ ! -L "$f" ] || { echo "$f is not a plain file." >&2; exit 1; }
    [ "$(dpkg-deb -f "$f" Package)" = brasa ] || { echo "$f is not the brasa package." >&2; exit 1; }
    [ "$(dpkg-deb -f "$f" Architecture)" = "$arch" ] || { echo "$f is not for $arch." >&2; exit 1; }
    list+=("$(dpkg-deb -f "$f" Version) $f")
  done
  [ "${#list[@]}" -gt 0 ] || { echo "No brasa .deb for $arch in $debs." >&2; exit 1; }
  while read -r _ f; do
    cp -- "$f" "$out/pool/main/b/brasa/"
  done < <(printf '%s\n' "${list[@]}" | sort -V | tail -n "$keep")
done

suite=$out/dists/stable
for arch in "${archs[@]}"; do
  dir=$suite/main/binary-$arch
  mkdir -p "$dir"
  # From OUT_DIR, so each Filename is relative to the repository's root, as apt wants.
  (cd "$out" && apt-ftparchive --arch "$arch" packages pool/main) > "$dir/Packages"
  # -n: no timestamp in the file, so the same input gives the same bytes.
  gzip -9n -c "$dir/Packages" > "$dir/Packages.gz"
done

(cd "$out" && apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=brasa \
  -o APT::FTPArchive::Release::Label=brasa \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="${archs[*]}" \
  -o APT::FTPArchive::Release::Components=main \
  -o APT::FTPArchive::Release::Description="brasa, a tmux session manager" \
  release dists/stable) > "$suite/Release"

# InRelease (signed inline) and Release.gpg (detached) both: old and new apt read one or the other.
gpg --batch --yes --pinentry-mode loopback --local-user "$key" --clearsign -o "$suite/InRelease" "$suite/Release"
gpg --batch --yes --pinentry-mode loopback --local-user "$key" --armor --detach-sign -o "$suite/Release.gpg" "$suite/Release"

# The public key, as a keyring (binary) for Signed-By and armored for people. Only the signing key's public part.
gpg --batch --export "$key" > "$out/brasa-archive-keyring.gpg"
gpg --batch --armor --export "$key" > "$out/brasa-archive-keyring.asc"
[ -s "$out/brasa-archive-keyring.gpg" ] || { echo "Could not export the public key $key." >&2; exit 1; }
echo "APT repository in $out: $(find "$out/pool" -name '*.deb' | wc -l) packages, signed by $key"
