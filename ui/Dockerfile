# Toolchain for the brasa window (egui), used by ui/toolchain.sh and the release workflow.
# Ubuntu 22.04: a binary built against its libraries also runs on every newer distro, so local builds,
# CI and the release use this one image. Base image pinned by digest (Dependabot bumps it, same as tests/).
FROM ubuntu:22.04@sha256:b000e69a50ff940390233025e7a337fb8469b509e2334fa4d018ac30f3e18cdb

# Building needs only the compiler: egui loads X11/Wayland and OpenGL at run time. The rest is for the
# smoke test, which opens the real window on a virtual display (xvfb) with software OpenGL (mesa),
# against a throwaway tmux: the same libraries every Linux desktop already has.
# Versions are not pinned: they come from the Ubuntu archive (signed) and old ones leave it.
# hadolint ignore=DL3008
RUN apt-get update \
 && apt-get upgrade -y \
 && apt-get install -y --no-install-recommends ca-certificates curl build-essential binutils \
      xvfb xauth tmux libx11-6 libx11-xcb1 libxcursor1 libxrandr2 libxi6 libxkbcommon-x11-0 \
      libgl1 libegl1 libgl1-mesa-dri \
 && rm -rf /var/lib/apt/lists/*

# Rust through rustup-init, checked against its pinned SHA256, with a pinned toolchain.
# To update: new versions and hashes from https://static.rust-lang.org/rustup/archive/VERSION/ARCH-unknown-linux-gnu/rustup-init.sha256
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256_X86_64=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG RUSTUP_SHA256_AARCH64=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
ARG RUST_VERSION=1.100.1
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
SHELL ["/bin/bash", "-o", "pipefail", "-c"]
RUN case $(uname -m) in \
      x86_64) arch=x86_64; sha=$RUSTUP_SHA256_X86_64 ;; \
      aarch64) arch=aarch64; sha=$RUSTUP_SHA256_AARCH64 ;; \
      *) echo "unsupported CPU: $(uname -m)" >&2; exit 1 ;; \
    esac \
 && curl -fsSL --proto '=https' --tlsv1.2 -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init" \
 && echo "$sha  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && CARGO_HOME=/opt/cargo /tmp/rustup-init -y --no-modify-path --profile minimal \
      --default-toolchain "$RUST_VERSION" -c clippy,rustfmt \
 && rm /tmp/rustup-init \
 && chmod -R a+rX /opt/rustup /opt/cargo

# cargo.sh runs it as the calling user (-u); this is the default for anything else.
USER 10001
