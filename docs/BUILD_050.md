# Building 0.5.0

Rust 1.90.0 is pinned in rust-toolchain.toml. Use Cargo.lock. Linux development requires normal X11/OpenGL development libraries: `cargo test --locked`, then `cargo build --locked`. Server headless execution does not open a display. Set DNG_DATA_DIR to isolate test configuration.

For Windows, install Rust's x86_64-pc-windows-gnu target and MinGW-w64 GCC/G++/windres. Set CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER, CC_x86_64_pc_windows_gnu and CXX_x86_64_pc_windows_gnu when cross-compiling. WINDRES optionally overrides the resource compiler. The resource build script targets GNU Windows; MSVC resource compilation is not implemented.

```
cargo build --release --locked --target x86_64-pc-windows-gnu
python tools/package_release.py --binaries target/x86_64-pc-windows-gnu/release --output release
```

Package output includes three EXEs sharing runtime, corresponding source and a guide. Runtime hashes are compiled from assets/runtime-hashes.rs. Deliberately update that file when updating vendored runtime bytes. Per-package optimization settings work around zero-length COFF objects observed in this cross-build environment.

Sign all three DNG EXEs using an authorized publisher identity before packaging; verify signatures/timestamps using Windows SDK tools. No signing key is included. Product/version strings are not a digital signature. Keep third-party runtime bytes unchanged unless you regenerate their integrity hashes and rebuild. Recalculate package hashes after signing. Specific Defender detections must be investigated against their exact file and threat name; no antivirus exclusions are installed.
