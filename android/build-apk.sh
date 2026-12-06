#!/usr/bin/env bash
# One-step local build: native libraries, then the APK.
# Result: android/app/build/outputs/apk/release/app-release.apk
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bash "$here/build-native.sh"
cd "$here"
./gradlew assembleRelease
echo "APK: $here/app/build/outputs/apk/release/app-release.apk"
