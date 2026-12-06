#!/usr/bin/env bash
# Builds libdng_android.so for each Android ABI into android/app/src/main/jniLibs.
#
# Needs: Rust 1.90.0 with the Android targets, cargo-ndk, and an Android NDK
# (ANDROID_NDK_HOME, or ANDROID_NDK_LATEST_HOME on GitHub runners).
#   rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
#   cargo install cargo-ndk --locked
# Choose ABIs with ABIS="arm64-v8a armeabi-v7a x86_64" (default: arm64-v8a x86_64).
set -euo pipefail
cd "$(dirname "$0")/.."
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-}}"
if [ -z "$ANDROID_NDK_HOME" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "Set ANDROID_NDK_HOME to an installed Android NDK (r26 or newer)." >&2
  exit 1
fi
export RUSTFLAGS="${RUSTFLAGS:--C link-arg=-Wl,-z,max-page-size=16384}"
targets=()
for abi in ${ABIS:-arm64-v8a x86_64}; do targets+=(-t "$abi"); done
rm -rf android/app/src/main/jniLibs
cargo ndk "${targets[@]}" --platform 26 -o android/app/src/main/jniLibs \
  build --release --locked -p dng-android
find android/app/src/main/jniLibs -name '*.so' -exec ls -l {} \;
