#!/usr/bin/env bash
# Builds the static brasa-ui for this machine's CPU, as the release ships it: dist/brasa-ui-ARCH-linux.
# "make ui-release"; the release workflow runs it on an x86_64 and an aarch64 runner.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
case $(uname -m) in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "No release build for $(uname -m)." >&2; exit 1 ;;
esac
target=$arch-unknown-linux-musl
"$REPO/ui/cargo.sh" build --release --locked --target "$target"
mkdir -p "$REPO/dist"
out=$REPO/dist/brasa-ui-$arch-linux
cp "$REPO/ui/target/$target/release/brasa-ui" "$out"
# A dynamic binary here would break on distros with an older libc: refuse it.
if command -v file >/dev/null && ! file "$out" | grep -qE 'static(-pie)?(ally)? linked'; then
  echo "Not a static binary: $(file "$out")" >&2
  exit 1
fi
echo "Built: $out"
