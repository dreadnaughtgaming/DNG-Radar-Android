# Validation — Rust 0.3.0

Validated 20 October 2026 using synthetic data and the official Mayara 3.14.0 emulator. Physical Windows/HALO24/multiple-antenna/SEU trials remain pending.

## Build

Rust 1.90.0, Cargo.lock and embedded runtime assets retained. Windows x64 GNU release cross-build passed with --locked. PE inspection identifies the Windows GUI subsystem and Windows system DLL imports. One DNG.exe serves Master/Server and Client modes, without a Python/CMD launcher. Embedded Mayara is managed as one hidden process; GDAL/runtime assets extract to the verified per-user cache.

Windows executable SHA-256: `de84ead513286f66dec26325d85d84ca18a48754cec82ddb9a4ed6dd604c2ae8`.

## Tests

**37 tests passed**, including both explicitly enabled GDAL tests: 35 default tests and two external-runtime tests. The new checks cover antenna video envelopes and malformed/truncated identity frames, missing-antenna isolation, scoped marker follow in metadata, rejected upstream track replacement, atomic sentence admission, position-jump baseline retention, range/rate/frozen-value checks, timestamp/reference rejection and heading wraparound. Existing AIS/ARPA ambiguity/association, source fallback, alert lifecycle, WGS84 DR/cap/recovery, checksum, CAT-240 reference, chart/MBTiles and KAP/S-57 tests also pass.

Reproduce using `cargo test --locked -- --include-ignored` with GDAL/GEOS available and DNG_GDAL_FIXTURES pointing to the KAP/S-57 fixtures. Without external chart/runtime fixtures use normal `cargo test --locked`; their two tests are ignored by default. See TEST_RESULTS_03.txt.

## Integration evidence

- `MULTI_RADAR_EVIDENCE.json`: two synthetic Mayara-compatible antenna APIs run concurrently. They deliberately reuse track ID r1, with different positions. Tracks and markers stay isolated; changing range on A leaves B's range unchanged; setting B standby leaves A transmitting. DNG2 video identities/ranges are checked. Two separate compiled Rust client processes agree on both antennas.
- `SYSTEMS_EVIDENCE.json`: synthetic TCP-client GPS, UDP backup GPS/true compass, TCP-listener depth and XDR voltage. Excessive speed (360,000 kn), excessive depth and GPS jumps are rejected/logged without refreshing accepted measurements. Heartbeats distinguish receipt from acceptance. Source fallback, one AIS/ARPA contact, manual link/split, shared acknowledgement, stale-depth hold, recovery and recurrence also pass.
- `INTEGRATION_EVIDENCE.json`: official Mayara emulator discovery, capabilities/video, two streams, confirmed range/standby/transmit, shared classified marker, two actual Rust clients, key rejection and own navigation. Gain/sea/rain still need real antenna confirmation because the emulator does not echo them.
- `GPS_GAP_EVIDENCE.json`: UDP ESP32-style checksummed GPS/true heading, DR advance after four seconds, warning after ten seconds and measured-fix recovery. The deterministic test covers the 120-second cap. Bridge reflection does not refresh age.

No physical radar or sensor was selected by these fixtures. Passes are development evidence, not certification or proof of hardware interoperability for every driver.

## Visual and performance scope

The actual compiled native Linux application was captured under X11/software OpenGL with two synthetic radar feeds, separate 1852/3704 m ranges and the synthetic MBTiles underlay. Dual-antenna selection, chart on/off, heartbeat, Validation settings and Failed checks pages were inspected. The failed-reading preview shows an excluded 360,000-kn RMC reading and its expected 0–120-kn limit. These are actual application widgets, not mockups.

Both views still share one four-worker chart cache and bounded queues. Historical single/dual-view CPU-only chart benchmarks from earlier milestones are retained with their original names; they are not new Windows or multi-radar FPS measurements. Rendering is currently a bounded 512×512 CPU video buffer per antenna with up to 10 image updates/s, so actual load with many antennas requires measurement on the target PC.

## Limits requiring equipment testing

Windows launch/COM/firewall/sound/GPU and embedded helper extraction; HALO24 controls/discovery and multiple antenna networking; SEU firmware traffic; actual vessel depth offsets, draft and chart data; long sessions and downstream multicast reception. Grounding is advisory and does not guarantee all chart hazards. The current one CAT-240 channel selects one radar; larger complete JSON snapshots can exceed the existing 60-kB datagram limit. Data-quality rules identify configured violations, not all spoofing or RF jamming. Session log/baseline and view-layout persistence are not implemented. Further feature parity work is listed in FEATURE_COVERAGE.md.
