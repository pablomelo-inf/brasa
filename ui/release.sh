#!/usr/bin/env bash
# Builds the brasa window for this machine's CPU, as the release ships it: dist/brasa-ARCH-linux.
# "make ui-release"; the release workflow runs it on an x86_64 and an aarch64 runner.
# Built in the Ubuntu 22.04 toolchain, so it runs there and on every newer distro. Self-contained:
# it links only the C library; X11/Wayland and OpenGL are opened at run time, from the desktop.
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
case $(uname -m) in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "No release build for $(uname -m)." >&2; exit 1 ;;
esac
"$REPO/ui/cargo.sh" build --release --locked
mkdir -p "$REPO/dist"
out=$REPO/dist/brasa-$arch-linux
cp "$REPO/ui/target/release/brasa" "$out"
# A symbol from a newer glibc than Ubuntu 22.04's (2.35) would break there: refuse it.
newest=$("$REPO/ui/toolchain.sh" objdump -T "/repo/dist/brasa-$arch-linux" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
if [ "$(printf '%s\n' "$newest" GLIBC_2.35 | sort -V | tail -1)" != GLIBC_2.35 ]; then
  echo "$out needs $newest, newer than Ubuntu 22.04's GLIBC_2.35." >&2
  exit 1
fi
# Self-contained: any library beyond the C library's own would have to be installed first. Refuse it.
extra=$("$REPO/ui/toolchain.sh" objdump -p "/repo/dist/brasa-$arch-linux" | awk '$1 == "NEEDED" { print $2 }' \
  | grep -vxE 'libc\.so\.6|libm\.so\.6|libgcc_s\.so\.1|libdl\.so\.2|libpthread\.so\.0|librt\.so\.1|ld-linux.*' || true)
if [ -n "$extra" ]; then
  echo "$out links libraries a desktop may lack: $(echo "$extra" | tr '\n' ' ')" >&2
  exit 1
fi
echo "Built: $out (needs up to $newest, links only the C library)"
