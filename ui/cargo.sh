#!/usr/bin/env bash
# cargo for the brasa window, inside the pinned toolchain (ui/toolchain.sh).
# E.g.: ui/cargo.sh build --release, ui/cargo.sh test, ui/cargo.sh clippy --all-targets.
exec "$(dirname "${BASH_SOURCE[0]}")/toolchain.sh" cargo "$@"
