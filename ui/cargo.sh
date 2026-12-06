#!/usr/bin/env bash
# Runs cargo for brasa-ui inside the pinned Rust container: nothing to install on the machine.
# E.g.: ui/cargo.sh build --release, ui/cargo.sh test, ui/cargo.sh clippy --all-targets.
# The registry and git caches live in ~/.cache/brasa-cargo, the build in ui/target (both reused).
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
command -v docker >/dev/null || { echo "docker is not installed." >&2; exit 1; }

# ui/Dockerfile: the pinned Rust image plus clippy and rustfmt. Built once, then cached by docker.
IMAGE=brasa-ui-toolchain
docker build -q -t "$IMAGE" "$REPO/ui" >/dev/null
CACHE=${XDG_CACHE_HOME:-$HOME/.cache}/brasa-cargo
mkdir -p "$CACHE"

tty=()
[ -t 0 ] && [ -t 1 ] && tty=(-it)
# Own uid: files written to ui/target and Cargo.lock stay the user's, not root's.
exec docker run --rm "${tty[@]}" -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/cargo \
  -v "$REPO:/repo" -v "$CACHE:/cargo" -w /repo/ui "$IMAGE" cargo "$@"
