# Third-party notices

The DNG application is made by Jeffrey and released under GPL-3.0-or-later (`../LICENSE`). Third-party components retain their own authors and licences.

- **Mayara server 3.14.0**, MarineYachtRadar contributors, Apache-2.0. The official Windows binary is embedded unchanged. Source: https://github.com/MarineYachtRadar/mayara-server/tree/v3.14.0 . Licence: `MAYARA-APACHE-2.0.txt`.
- **GDAL runtime and data**, OSGeo and contributors, distributed licences in `GDAL-LICENSE.txt` and embedded runtime data. Runtime binaries/data come from the Windows x64 Rasterio 1.5.2 wheel; no Python interpreter is embedded. Source/build packaging: https://github.com/rasterio/rasterio and https://github.com/OSGeo/gdal . Rasterio licence: `RASTERIO-BSD.txt`.
- **Microsoft Visual C runtime DLLs** included with the Python 3.12.10 Windows embeddable distribution are retained only as GDAL runtime dependencies. Python distribution notices: `PYTHON-RUNTIME-LICENSE.txt`. No Python interpreter is included.
- Rust dependencies and exact versions are recorded in `Cargo.lock`; package source repositories and licences are recorded in `RUST_DEPENDENCIES.json`. Eframe/egui, Tokio, Axum, Reqwest, rusqlite/SQLite, image, GeographicLib and other dependencies retain their respective licences.

Upstream component attribution is separate from the DNG project creator credit. The UI and application use selected architectural ideas reviewed from OpenCPN; this native Rust console is not OpenCPN itself and is not an official OpenCPN release.
