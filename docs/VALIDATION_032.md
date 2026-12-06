# Validation — Rust 0.3.2

20 October 2026. `cargo test --locked`: **48 passed, 0 failed, 2 ignored**. The ignored tests need external GDAL/GEOS fixtures and were not rerun for this focused update.

New interaction tests execute actual egui pointer events: right-click selects a marker, moving into the menu preserves its target, and clicking Share dispatches the correct marker and antenna. Separate placement clicks set VRM and EBL without changing the other; ordinary clicks do not modify them. A/B state remains separate. Rendered sweep geometry is checked against physical range, range doubling, zoom scaling, antenna selection and stale-video suppression.

Rotation tests cover azimuth wrap, batched network arrivals using source timestamps, 24-to-48 RPM speed changes, reversed steps/outages, stationary spokes, epoch isolation and bounded interpolation. Existing echo picking, sensor validation, fusion, navigation, wire and chart unit tests continue to pass.

The GNU cross-build environment emitted zero-length object files for moxcms and egui at optimization level 3. Their package overrides use optimization level 2 and one codegen unit, alongside the existing image/application overrides.

Windows x64 GNU release cross-build details and SHA-256 are in BUILD_032.json. Windows execution and physical HALO24 testing were not available here. Historical integration and screenshot evidence retains its original version labels; no new physical-hardware or screenshot result is claimed.
