# Linux test bed for T-009: builds and tests the whole workspace (including the
# Tauri desktop crate) on Ubuntu, with a real Secret Service (gnome-keyring) so
# the OS-keychain identity path is exercised, not just the in-memory store.
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl build-essential pkg-config \
      libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf \
      dbus dbus-x11 gnome-keyring libsecret-tools \
      iproute2 \
    && rm -rf /var/lib/apt/lists/*

# The toolchain version comes from rust-toolchain.toml in the mounted repo.
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
# Keep in step with rust-toolchain.toml so containers don't re-download it.
ARG RUST_TOOLCHAIN=1.100.1
RUN rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal --component rustfmt,clippy

WORKDIR /src
