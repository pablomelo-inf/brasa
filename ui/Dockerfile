# Toolchain for brasa-ui, used by ui/cargo.sh: the pinned Rust image plus clippy, rustfmt and the
# musl targets, for the static release binaries ("make ui-release") that run on any Linux.
# Base image pinned by digest (a tag can be moved to other content); Dependabot bumps it.
FROM rust:1-slim-bookworm@sha256:e7e97f5b70b6b2ddad4aa07a235d2cf56863618ea254483aebf9e93fbac6f3bc
RUN rustup component add clippy rustfmt \
 && rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
# cargo.sh runs it as the calling user (-u); this is the default for anything else.
USER 10001
