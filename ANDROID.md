# Direct Navigation & Guidance for Android

The Android app is the **Client** role of the Windows program in a phone/tablet shell. It shows the
live radar PPI, charts, markers, alerts and shared radar controls from a DNG server (ServerClient or
Server) that stays on the boat PC next to Mayara and the radar (Halo 24 or any other Mayara radar).

The device can also run as **server and display**: it then starts Mayara (bundled in the APK) and the
DNG server for itself and talks to the radar. It is a self-contained unit: the server listens only on the device (127.0.0.1), so no other display or computer can connect to it. Choose this under
**Settings → Display → This device runs as**, then close and reopen the app. Not available on Android:
USB serial GPS/compass and alert sounds (alerts are shown on screen).

## Build the APK

**GitHub (easiest):** push this folder to GitHub, open *Actions → Android APK → Run workflow*. The
`DNG-Radar-Android` artifact contains `DNG-Radar-0.5.1-android.apk`. The workflow tests the Rust code,
builds `libdng_android.so` for `arm64-v8a` and `x86_64` with cargo-ndk, and runs Gradle. To add old
32-bit tablets, run it with ABIs `arm64-v8a armeabi-v7a x86_64`.

**Local (Linux, macOS or WSL):** install JDK 17, the Android SDK and NDK r26+, Rust 1.90.0 and
```
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk --locked
export ANDROID_HOME=... ANDROID_NDK_HOME=...
android/build-apk.sh
```
The APK is signed with the debug key, so it installs directly (allow "install unknown apps").

## Server role (Mayara on the device)
- The APK build also compiles Mayara 3.14.0 (the version of the Windows build) for Android, using
  `android/mayara-android.patch`. The patch gives Mayara an Android network layer: Android blocks netlink
  for apps, so address changes are polled and interface flags come from `getifaddrs`. If this step fails in CI the
  APK is still produced as display-only and the workflow shows a warning; the app then tells you Mayara is missing.
- The phone must be on the radar's network. Wi-Fi works only through a router or bridge to the radar LAN; the app
  holds Android's Wi-Fi multicast lock so radar announcements arrive. A USB Ethernet adapter is more reliable.
  If several networks exist, name the adapter under Settings → Maintainer / admin → Connection.
- Navigation: there is no phone GPS or USB serial input. Feed position and heading as UDP/TCP NMEA from the
  boat network (Maintainer / admin → inputs) or from Mayara's sources.
- Android stops background apps. Keep the app open and the screen on (the app requests that) while serving.
- Nothing connects to the phone from outside: the DNG server port is opened on 127.0.0.1 only, and Mayara already stays on loopback because it is started with `--parent`.

## First start
The app opens as a client of `http://127.0.0.1:8765`, which is wrong on a phone. Either
1. open **Settings → Maintainer / admin → Connection** and enter the server address and key, or
2. skip typing: put a `connection.json` into `/sdcard/DNG/` (or the app folder, see below):
   `{"server_url":"http://192.168.1.20:8765","key":"<the 16-256 character key from the server>"}`.
   It is imported once and renamed `connection.json.imported`.

The phone must be on the same network as the server (boat Wi-Fi).

## Charts
Use **raster MBTiles**; they load without any extra runtime. Put them in
- `/sdcard/DNG/charts` (needs *Settings → Apps → DNG Radar → Permissions → Files and media → Allow management of all files*), or
- `Android/data/com.jeffrey.dng/files/charts` (no permission; copy over USB).

Then **Settings → Charts → Browse**. KAP, GeoTIFF and S-57 need GDAL, which is not in the APK. Convert
on a PC: `gdal_translate -of MBTILES chart.tif chart.mbtiles` then `gdaladdo chart.mbtiles`. If you
build `libgdal.so` for Android yourself, drop it into `android/app/src/main/jniLibs/<abi>/` and the app
loads it.

## Using it
- Narrow screens (under 900 points) get **Radar / Controls / Contacts** pages instead of side panels. Tablets in landscape keep the desktop layout. Dual view is desktop only.
- Pinch zooms, one finger pans, tap marks an echo, **long-press** is right-click (marker menu).
  Tick *Share new markers* in Controls to share instead of using Shift-click.
- Buttons are 40 points tall. The app keeps clear of the status bar, camera cutout and the bottom home/gesture bar: it compares the free screen area Android reports with its own drawing surface, reserves the bar sizes only when the surface runs under the bars, and adds a small adjustable margin (default 8 top, 4 other sides).
- **Settings → Display** sets the interface size (80–175 %) and the screen-edge margins, remembered per device. If anything at the top is still hard to press, raise *Top* there.
- The screen stays on while the app runs. The Back button closes the app.
- Text entry uses the Android keyboard through key events: no paste, no composing input. That is why `connection.json` exists.

## Layout of the port
- `src/platform.rs`: Android folders, native-library lookup, chart-folder listing, `connection.json`.
- `src/lib.rs` `android_entry`, `android/native`: the `dng-android` cdylib with `android_main`.
- `src/ui.rs`: compact layout, touch sizes, in-app chart browser, pinch zoom (`--qa-size 411x800`, `--qa-page controls`, `--qa-settings` render the phone layout on a desktop).
- `android/`: Gradle project (NativeActivity, no Java), `build-native.sh`, `build-apk.sh`.
- `.github/workflows/android.yml`: CI. The Windows workflow is untouched.

`targetSdk` is 34 on purpose: 35 forces edge-to-edge drawing and NativeActivity cannot read system-bar insets.
The package id is `com.jeffrey.dng`; change it in `android/app/build.gradle` if you like.

## What was verified
On a Linux host: `cargo test --locked` (75 pass, including new tests that the phone layout fits 360x640,
400x800 and 850x380 for every page, window and settings tab), `cargo check --workspace`, the Gradle
files parse, and screenshots of the phone layouts under a virtual display.
The Mayara patch was type-checked on the host (its Android module compiles and its 3 tests pass with the Linux module swapped out).
**Not verified:** the Android cross-compile of the app and of Mayara, the APK, the Java activity, and a run on a device or against a real radar. The sandbox that produced this
could not download the NDK or the Android Rust targets. The Android-only code is small (`android_entry`,
`android/native`, manifest, Gradle) and was written against the API sources, but expect the first CI run
to possibly need a small fix. Send me the log if it fails.
