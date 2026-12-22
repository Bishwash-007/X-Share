#!/usr/bin/env bash
# Builds the Rust core for Android (arm64 and 32-bit armv7) and generates its Kotlin bindings
# into the Expo module (ADR-003). Run before `expo run:android` whenever Rust
# code changes. Needs: the Android NDK (ANDROID_NDK_HOME, or the default SDK
# location), `rustup target add aarch64-linux-android armv7-linux-androideabi`,
# `cargo install cargo-ndk`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODULE="$ROOT/apps/mobile/modules/xshare-core/android/src/main"
PROFILE="${PROFILE:-release}"

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
  ANDROID_NDK_HOME="$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1 || true)"
  export ANDROID_NDK_HOME
fi
[ -d "${ANDROID_NDK_HOME:-}" ] || { echo "Android NDK not found; set ANDROID_NDK_HOME" >&2; exit 1; }
echo "NDK: $ANDROID_NDK_HOME"

cd "$ROOT"
cargo_flags=()
[ "$PROFILE" = release ] && cargo_flags+=(--release)
# minSdk 24 matches the app (react-native gradle/libs.versions.toml).
cargo ndk --platform 24 -t arm64-v8a -t armeabi-v7a -o "$MODULE/jniLibs" build -p xshare-ffi "${cargo_flags[@]}"

# Bindings come from a host build of the same crate (UniFFI library mode). The
# release .so is stripped (workspace profile), which removes the metadata
# UniFFI reads; the interface is identical across targets.
cargo build -q -p xshare-ffi
case "$(uname -s)" in
  Darwin) HOST_LIB="$ROOT/target/debug/libxshare_ffi.dylib" ;;
  *) HOST_LIB="$ROOT/target/debug/libxshare_ffi.so" ;;
esac
cargo run -q -p uniffi-bindgen -- generate \
  --library "$HOST_LIB" \
  --language kotlin --no-format --out-dir "$MODULE/java"

ls -l "$MODULE"/jniLibs/*/libxshare_ffi.so
echo "Kotlin bindings: $MODULE/java/uniffi/xshare_ffi/xshare_ffi.kt"
