#!/usr/bin/env bash
# Uses the repository in clean Ubuntu 22.04 and 24.04 containers, the way a user does, with the sources file
# and the key the .deb ships (the sources file with its address changed to the folder):
#   packaging/apt-verify.sh REPO_DIR VERSION
# apt update, apt install brasa, and the installed version must be VERSION. The release workflow runs it before
# publishing, so a broken repository never reaches the site. UBUNTU=24.04 tests one version.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ $# -eq 2 ] || { echo "Usage: packaging/apt-verify.sh REPO_DIR VERSION" >&2; exit 1; }
dir=$(cd "$1" && pwd) version=$2
shipped=${BRASA_APT_KEYRING:-$REPO/packaging/apt/brasa-archive-keyring.gpg}
command -v docker >/dev/null || { echo "docker is not installed." >&2; exit 1; }
[ -f "$shipped" ] || { echo "No keyring: $shipped" >&2; exit 1; }
sources=$(mktemp)
trap 'rm -f "$sources"' EXIT
sed 's#^URIs: .*#URIs: file:///repo#' "$REPO/packaging/apt/brasa.sources" > "$sources"
grep -q '^URIs: file:///repo$' "$sources" || { echo "packaging/apt/brasa.sources has no URIs line." >&2; exit 1; }

read -r -d '' script <<'INNER' || true
set -e
export DEBIAN_FRONTEND=noninteractive
# The distribution's own sources stay: the package depends on tmux and libc6, which only they have.
cp /keyring.gpg /usr/share/keyrings/brasa-archive-keyring.gpg
cp /brasa.sources /etc/apt/sources.list.d/brasa.sources
apt-get update -qq
# The sources file here has another address than the one in the package (the folder), so dpkg would ask
# which version to keep, and nobody can answer: keep this one. A user who followed the README has the very
# same file as the package, and dpkg asks nothing (packaging/test-apt.sh checks that case).
apt-get install -y --no-install-recommends -o Dpkg::Options::=--force-confold brasa >/tmp/install.log 2>&1 \
  || { tail -20 /tmp/install.log >&2; exit 1; }
got=$(dpkg-query -W -f='${Version}' brasa)
[ "$got" = "$VERSION" ] || { echo "installed $got, expected $VERSION" >&2; exit 1; }
echo "ok   - apt update and install from the repository give brasa $got"
INNER

status=0
for ubuntu in ${UBUNTU:-22.04 24.04}; do
  image=$(sed -n "s/^FROM \(ubuntu:$ubuntu@sha256:[0-9a-f]*\) AS.*/\1/p" "$REPO/tests/Dockerfile")
  [ -n "$image" ] || { echo "No pinned ubuntu:$ubuntu image in tests/Dockerfile." >&2; exit 1; }
  echo "== Ubuntu $ubuntu =="
  docker run --rm -e VERSION="$version" -v "$dir:/repo:ro" -v "$shipped:/keyring.gpg:ro" -v "$sources:/brasa.sources:ro" \
    "$image" bash -c "$script" || status=1
done
exit $status
