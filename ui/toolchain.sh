#!/usr/bin/env bash
# Runs a command inside the brasa toolchain (ui/Dockerfile): nothing to install on the machine.
# E.g.: ui/toolchain.sh cargo test, ui/toolchain.sh ui/smoke.sh. The working folder is ui/.
# The registry and git caches live in ~/.cache/brasa-cargo, the build in ui/target (both reused).
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
command -v docker >/dev/null || { echo "docker is not installed." >&2; exit 1; }

IMAGE=brasa-ui-toolchain
docker build -q -t "$IMAGE" "$REPO/ui" >/dev/null
CACHE=${XDG_CACHE_HOME:-$HOME/.cache}/brasa-cargo
mkdir -p "$CACHE"

tty=()
[ -t 0 ] && [ -t 1 ] && tty=(-it)
# Own uid: files written to ui/target and Cargo.lock stay the user's, not root's.
exec docker run --rm "${tty[@]}" -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/cargo \
  -v "$REPO:/repo" -v "$CACHE:/cargo" -w /repo/ui "$IMAGE" "$@"
