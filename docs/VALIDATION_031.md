# Validation — Rust 0.3.1

Echo-only click marking bugfix, 20 October 2026.

`cargo test --locked`: **41 passed, 0 failed, 2 ignored**. The ignored tests require external GDAL/GEOS chart fixtures and were not rerun for this focused fix. Six new tests cover blank pixels, small selection tolerance, enlarged pixel areas at close zoom, head-up/pan/two-view transforms, stale/range/epoch rejection and isolated antenna masks. `cargo fmt --all -- --check` passed.

Picking samples the radar-only image produced by the renderer, before chart, contact, ring or marker overlays. The UI creates a marker only if that hit check succeeds, while existing marker selection remains available. Rendering and picking share the radar quad transform.

Windows x64 release build and package checks are recorded in BUILD_031.json. This environment emitted zero-length COFF objects at opt-level 3 for image 0.25.10 and the application crate. Their package-specific release profiles use opt-level 2 and one codegen unit to avoid that build failure. Other dependencies retain their release settings. The Windows executable was cross-compiled, not executed on Windows here. HALO24 hardware click testing remains to be done on the operator PC. No new physical-radar, GUI screenshot or GDAL integration result is claimed. Historical 0.3.0 integration/visual evidence is retained separately in VALIDATION.md.
