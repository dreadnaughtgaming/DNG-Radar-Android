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

# --- Mayara server for the "server and display" role -------------------------------------
# Built from the upstream sources with android/mayara-android.patch (an Android network
# layer: polling instead of netlink, which Android blocks for apps). Set WITH_MAYARA=0 to skip.
if [ "${WITH_MAYARA:-1}" = 1 ]; then
  root="$PWD"
  work="$(mktemp -d)"
  git clone --depth 1 --branch "${MAYARA_TAG:-v3.14.0}" \
    https://github.com/MarineYachtRadar/mayara-server "$work/mayara"
  git -C "$work/mayara" apply "$root/android/mayara-android.patch"
  (cd "$work/mayara" && cargo ndk "${targets[@]}" --platform 26 build --release --bin mayara-server)
  for abi in ${ABIS:-arm64-v8a x86_64}; do
    case "$abi" in
      arm64-v8a) triple=aarch64-linux-android ;;
      armeabi-v7a) triple=armv7-linux-androideabi ;;
      x86_64) triple=x86_64-linux-android ;;
      *) echo "unknown ABI $abi" >&2; exit 1 ;;
    esac
    # An executable named like a library: Android unpacks lib*.so into the app's native
    # folder, the one place an app may run a program from.
    cp "$work/mayara/target/$triple/release/mayara-server" \
       "android/app/src/main/jniLibs/$abi/libmayara_server.so"
  done
fi
find android/app/src/main/jniLibs -name '*.so' -exec ls -l {} \;
