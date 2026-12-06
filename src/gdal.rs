//! GDAL handles are owned exclusively by a chart worker, never the UI thread.
use crate::charts::{Info, Key, latlon, world};
use eframe::egui;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    sync::{Arc, OnceLock},
};
type H = *mut c_void;
static LIB: OnceLock<Result<Arc<libloading::Library>, String>> = OnceLock::new();
unsafe fn symbol<T: Copy>(l: &libloading::Library, n: &[u8]) -> anyhow::Result<T> {
    Ok(unsafe { *l.get::<T>(n)? })
}
fn library() -> anyhow::Result<Arc<libloading::Library>> {
    LIB.get_or_init(|| unsafe {
        #[cfg(windows)]
        let result = (|| -> anyhow::Result<libloading::Library> {
            use std::os::windows::ffi::OsStrExt;
            let dir = crate::assets::gdal()?;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn SetDllDirectoryW(path: *const u16) -> i32;
            }
            let p: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
            anyhow::ensure!(
                SetDllDirectoryW(p.as_ptr()) != 0,
                "Cannot register chart runtime folder"
            );
            let path = std::fs::read_dir(&dir)?
                .filter_map(Result::ok)
                .find(|e| {
                    e.file_name().to_string_lossy().starts_with("gdal-")
                        && e.path().extension().is_some_and(|v| v == "dll")
                })
                .ok_or_else(|| anyhow::anyhow!("Embedded GDAL missing"))?
                .path();
            let lib = libloading::Library::new(path)?;
            let set = symbol::<unsafe extern "C" fn(*const c_char, *const c_char)>(
                &lib,
                b"CPLSetConfigOption\0",
            )?;
            for (k, p) in [
                ("GDAL_DATA", dir.join("gdal_data")),
                ("PROJ_DATA", dir.join("proj_data")),
            ] {
                let k = CString::new(k)?;
                let p = CString::new(p.to_string_lossy().as_bytes())?;
                set(k.as_ptr(), p.as_ptr());
            }
            Ok(lib)
        })();
        #[cfg(not(windows))]
        let result = match crate::platform::bundled("libgdal.so") {
            Some(p) => libloading::Library::new(p),
            None => libloading::Library::new("libgdal.so.34")
                .or_else(|_| libloading::Library::new("libgdal.so")),
        }
        .map_err(anyhow::Error::from);
        result
            .and_then(|l| {
                let register = symbol::<unsafe extern "C" fn()>(&l, b"GDALAllRegister\0")?;
                register();
                Ok(Arc::new(l))
            })
            .map_err(|e| {
                if crate::platform::is_android() {
                    format!(
                        "GDAL is not packaged in this Android build ({e}). Convert the chart to \
                         MBTiles on a PC (gdal_translate -of MBTILES, then gdaladdo) and load that"
                    )
                } else {
                    e.to_string()
                }
            })
    })
    .clone()
    .map_err(anyhow::Error::msg)
}
macro_rules! api {
    ($s:expr,$n:ident,$t:ty) => {
        unsafe { symbol::<$t>(&$s.lib, concat!(stringify!($n), "\0").as_bytes())? }
    };
}
pub struct Dataset {
    lib: Arc<libloading::Library>,
    h: H,
    vector: bool,
}
impl Dataset {
    pub fn open(path: &str) -> anyhow::Result<Self> {
        let lib = library()?;
        let p = CString::new(path)?;
        let open = unsafe {
            symbol::<
                unsafe extern "C" fn(
                    *const c_char,
                    u32,
                    *const *const c_char,
                    *const *const c_char,
                    *const *const c_char,
                ) -> H,
            >(&lib, b"GDALOpenEx\0")?
        };
        let h = unsafe {
            open(
                p.as_ptr(),
                2 | 4 | 64,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        anyhow::ensure!(!h.is_null(), "Chart could not be opened");
        let count =
            unsafe { symbol::<unsafe extern "C" fn(H) -> c_int>(&lib, b"GDALGetRasterCount\0")? };
        let vector = unsafe { count(h) } == 0;
        Ok(Self { lib, h, vector })
    }
    fn close(&self, h: H) {
        if let Ok(f) = unsafe { symbol::<unsafe extern "C" fn(H)>(&self.lib, b"GDALClose\0") } {
            unsafe { f(h) }
        }
    }
    fn warp(&self, args: Vec<String>) -> anyhow::Result<H> {
        let strings: Vec<CString> = args
            .into_iter()
            .map(CString::new)
            .collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*mut c_char> = strings.iter().map(|s| s.as_ptr() as _).collect();
        ptrs.push(std::ptr::null_mut());
        let options = api!(
            self,
            GDALWarpAppOptionsNew,
            unsafe extern "C" fn(*mut *mut c_char, H) -> H
        );
        let free = api!(self, GDALWarpAppOptionsFree, unsafe extern "C" fn(H));
        let warp = api!(
            self,
            GDALWarp,
            unsafe extern "C" fn(*const c_char, H, c_int, *mut H, H, *mut c_int) -> H
        );
        let opts = unsafe { options(ptrs.as_mut_ptr(), std::ptr::null_mut()) };
        anyhow::ensure!(!opts.is_null(), "Invalid chart transformation options");
        let mut src = self.h;
        let mut error = 0;
        let h = unsafe {
            warp(
                c"".as_ptr(),
                std::ptr::null_mut(),
                1,
                &mut src,
                opts,
                &mut error,
            )
        };
        unsafe { free(opts) };
        anyhow::ensure!(
            !h.is_null() && error == 0,
            "Chart has no usable georeference or reprojection failed"
        );
        Ok(h)
    }
    pub fn tile(&mut self, k: Key) -> anyhow::Result<Option<egui::ColorImage>> {
        if self.vector {
            return self.vector_tile(k);
        }
        let half = 20037508.342789244;
        let n = 2f64.powi(k.z as i32);
        let a = k.x as f64 / n * 2. * half - half;
        let b = half - (k.y + 1) as f64 / n * 2. * half;
        let c = (k.x + 1) as f64 / n * 2. * half - half;
        let d = half - k.y as f64 / n * 2. * half;
        let h = self.warp(vec![
            "-of".into(),
            "MEM".into(),
            "-t_srs".into(),
            "EPSG:3857".into(),
            "-te".into(),
            a.to_string(),
            b.to_string(),
            c.to_string(),
            d.to_string(),
            "-ts".into(),
            "256".into(),
            "256".into(),
            "-dstalpha".into(),
            "-r".into(),
            "near".into(),
        ])?;
        let result = self.rgba(h);
        self.close(h);
        result.map(Some)
    }
    fn rgba(&self, h: H) -> anyhow::Result<egui::ColorImage> {
        let count = api!(self, GDALGetRasterCount, unsafe extern "C" fn(H) -> c_int);
        let band = api!(self, GDALGetRasterBand, unsafe extern "C" fn(H, c_int) -> H);
        let io = api!(
            self,
            GDALRasterIO,
            unsafe extern "C" fn(
                H,
                c_int,
                c_int,
                c_int,
                c_int,
                c_int,
                *mut c_void,
                c_int,
                c_int,
                c_int,
                c_int,
                c_int,
            ) -> c_int
        );
        let table = api!(self, GDALGetRasterColorTable, unsafe extern "C" fn(H) -> H);
        let entry = api!(
            self,
            GDALGetColorEntryAsRGB,
            unsafe extern "C" fn(H, c_int, *mut i16) -> c_int
        );
        let n = unsafe { count(h) };
        anyhow::ensure!(n > 0, "No raster bands");
        let mut bands = vec![];
        for i in 1..=n.min(4) {
            let mut data = vec![0u8; 65536];
            let b = unsafe { band(h, i) };
            anyhow::ensure!(
                unsafe {
                    io(
                        b,
                        0,
                        0,
                        0,
                        256,
                        256,
                        data.as_mut_ptr() as _,
                        256,
                        256,
                        1,
                        0,
                        0,
                    )
                } == 0,
                "Chart tile read failed"
            );
            bands.push(data);
        }
        let table = unsafe { table(band(h, 1)) };
        let lut: Vec<[u8; 4]> = (0..256)
            .map(|i| {
                let mut c = [0i16; 4];
                if !table.is_null() && unsafe { entry(table, i, c.as_mut_ptr()) } != 0 {
                    [c[0] as u8, c[1] as u8, c[2] as u8, c[3] as u8]
                } else {
                    [i as u8, i as u8, i as u8, 255]
                }
            })
            .collect();
        let mut rgba = vec![0u8; 65536 * 4];
        for i in 0..65536 {
            let c = if n >= 3 {
                [
                    bands[0][i],
                    bands[1][i],
                    bands[2][i],
                    if n >= 4 { bands[3][i] } else { 255 },
                ]
            } else {
                let mut c = lut[bands[0][i] as usize];
                if n == 2 {
                    c[3] = bands[1][i];
                }
                c
            };
            rgba[i * 4..i * 4 + 4].copy_from_slice(&c);
        }
        Ok(egui::ColorImage::from_rgba_unmultiplied([256, 256], &rgba))
    }
    fn vector_tile(&mut self, k: Key) -> anyhow::Result<Option<egui::ColorImage>> {
        let count = api!(
            self,
            GDALDatasetGetLayerCount,
            unsafe extern "C" fn(H) -> c_int
        );
        let layer = api!(
            self,
            GDALDatasetGetLayer,
            unsafe extern "C" fn(H, c_int) -> H
        );
        let name = api!(
            self,
            OGR_L_GetName,
            unsafe extern "C" fn(H) -> *const c_char
        );
        let filter = api!(
            self,
            OGR_L_SetSpatialFilterRect,
            unsafe extern "C" fn(H, f64, f64, f64, f64)
        );
        let reset = api!(self, OGR_L_ResetReading, unsafe extern "C" fn(H));
        let next = api!(self, OGR_L_GetNextFeature, unsafe extern "C" fn(H) -> H);
        let geom = api!(self, OGR_F_GetGeometryRef, unsafe extern "C" fn(H) -> H);
        let destroy = api!(self, OGR_F_Destroy, unsafe extern "C" fn(H));
        let export = api!(
            self,
            OGR_G_ExportToJson,
            unsafe extern "C" fn(H) -> *mut c_char
        );
        let free = api!(self, VSIFree, unsafe extern "C" fn(*mut c_void));
        let n = 2f64.powi(k.z as i32);
        let (s, w) = latlon(k.x as f64 / n, (k.y + 1) as f64 / n);
        let (t, e) = latlon((k.x + 1) as f64 / n, k.y as f64 / n);
        let mut pix = tiny_skia::Pixmap::new(256, 256).unwrap();
        pix.fill(tiny_skia::Color::from_rgba8(15, 43, 57, 255));
        let mut total = 0;
        let mut layers = vec![];
        for i in 0..unsafe { count(self.h) } {
            let l = unsafe { layer(self.h, i) };
            let nm = unsafe { CStr::from_ptr(name(l)) }
                .to_string_lossy()
                .into_owned();
            let order = match nm.as_str() {
                "DEPARE" => 0,
                "DRGARE" => 1,
                "LNDARE" => 2,
                "BUAARE" => 3,
                "COALNE" => 4,
                "DEPCNT" => 5,
                _ => 6,
            };
            if !matches!(nm.as_str(), "DSID" | "M_COVR" | "M_NSYS" | "M_QUAL") {
                layers.push((order, l, nm));
            }
        }
        layers.sort_by_key(|x| x.0);
        for (_, l, nm) in layers {
            unsafe {
                filter(l, w, s, e.max(w + 1e-8), t);
                reset(l)
            }
            loop {
                let f = unsafe { next(l) };
                if f.is_null() {
                    break;
                }
                let g = unsafe { geom(f) };
                if !g.is_null() {
                    let text = unsafe { export(g) };
                    if !text.is_null() {
                        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(
                            unsafe { CStr::from_ptr(text) }.to_bytes(),
                        ) {
                            draw(&mut pix, &v, &nm, k);
                        }
                        unsafe { free(text as _) }
                    }
                }
                unsafe { destroy(f) };
                total += 1;
                if total > 50000 {
                    break;
                }
            }
            if total > 50000 {
                break;
            }
        }
        Ok(Some(egui::ColorImage::from_rgba_premultiplied(
            [256, 256],
            pix.data(),
        )))
    }
}
impl Drop for Dataset {
    fn drop(&mut self) {
        self.close(self.h)
    }
}
fn draw(pix: &mut tiny_skia::Pixmap, v: &serde_json::Value, layer: &str, k: Key) {
    let Some(t) = v["type"].as_str() else { return };
    if t == "GeometryCollection" {
        if let Some(a) = v["geometries"].as_array() {
            for g in a {
                draw(pix, g, layer, k)
            }
        }
        return;
    }
    let c = &v["coordinates"];
    if let Some(t) = t.strip_prefix("Multi") {
        if let Some(a) = c.as_array() {
            for c in a {
                draw(
                    pix,
                    &serde_json::json!({"type":t,"coordinates":c}),
                    layer,
                    k,
                )
            }
        }
        return;
    }
    let mut b = tiny_skia::PathBuilder::new();
    fn ring(b: &mut tiny_skia::PathBuilder, c: &serde_json::Value, k: Key, close: bool) {
        if let Some(a) = c.as_array() {
            for (i, p) in a.iter().take(100000).enumerate() {
                if let (Some(x), Some(y)) = (p[0].as_f64(), p[1].as_f64()) {
                    let (x, y) = world(y, x);
                    let n = 2f64.powi(k.z as i32);
                    let (x, y) = (
                        ((x * n - k.x as f64) * 256.) as f32,
                        ((y * n - k.y as f64) * 256.) as f32,
                    );
                    if i == 0 {
                        b.move_to(x, y)
                    } else {
                        b.line_to(x, y)
                    }
                }
            }
            if close {
                b.close()
            }
        }
    }
    match t {
        "Polygon" => {
            if let Some(a) = c.as_array() {
                for c in a {
                    ring(&mut b, c, k, true)
                }
            }
        }
        "LineString" => ring(&mut b, c, k, false),
        "Point" => {
            if let (Some(x), Some(y)) = (c[0].as_f64(), c[1].as_f64()) {
                let (x, y) = world(y, x);
                let n = 2f64.powi(k.z as i32);
                b.push_circle(
                    ((x * n - k.x as f64) * 256.) as f32,
                    ((y * n - k.y as f64) * 256.) as f32,
                    2.,
                );
            }
        }
        _ => return,
    }
    let Some(path) = b.finish() else { return };
    let color = match layer {
        "LNDARE" => [91, 96, 85],
        "BUAARE" => [128, 123, 101],
        "DEPARE" => [18, 52, 65],
        "COALNE" => [184, 182, 143],
        "DEPCNT" => [44, 85, 101],
        _ => [111, 149, 150],
    };
    let mut p = tiny_skia::Paint::default();
    p.set_color_rgba8(color[0], color[1], color[2], 255);
    if t == "Polygon" || t == "Point" {
        pix.fill_path(
            &path,
            &p,
            tiny_skia::FillRule::EvenOdd,
            tiny_skia::Transform::identity(),
            None,
        );
    } else {
        pix.stroke_path(
            &path,
            &p,
            &tiny_skia::Stroke {
                width: 1.,
                ..Default::default()
            },
            tiny_skia::Transform::identity(),
            None,
        );
    }
}
pub fn info(path: &str) -> anyhow::Result<Info> {
    let d = Dataset::open(path)?;
    let mut bounds = None;
    if d.vector {
        let layer = api!(
            d,
            GDALDatasetGetLayerByName,
            unsafe extern "C" fn(H, *const c_char) -> H
        );
        let extent = api!(
            d,
            OGR_L_GetExtent,
            unsafe extern "C" fn(H, *mut f64, c_int) -> c_int
        );
        let l = unsafe { layer(d.h, c"M_COVR".as_ptr()) };
        let mut b = [0.; 4];
        if !l.is_null() && unsafe { extent(l, b.as_mut_ptr(), 1) } == 0 {
            bounds = Some([b[0], b[2], b[1], b[3]]);
        }
    } else {
        let h = d.warp(vec![
            "-of".into(),
            "MEM".into(),
            "-t_srs".into(),
            "EPSG:4326".into(),
            "-ts".into(),
            "64".into(),
            "64".into(),
        ])?;
        let gt = api!(
            d,
            GDALGetGeoTransform,
            unsafe extern "C" fn(H, *mut f64) -> c_int
        );
        let mut g = [0.; 6];
        if unsafe { gt(h, g.as_mut_ptr()) } == 0 {
            bounds = Some([g[0], g[3] + g[5] * 64., g[0] + g[1] * 64., g[3]]);
        }
        d.close(h);
    }
    Ok(Info {
        name: std::path::Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        min: 0,
        max: 20,
        bounds,
        xyz: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires GDAL runtime with GEOS"]
    fn grounding_geometry_coverage_and_hazards() {
        let dir = std::env::temp_dir().join(format!("dng-grounding-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("DEPARE.geojson");
        fn polygon(a: f64, b: f64, c: f64, d: f64) -> serde_json::Value {
            serde_json::json!({"type":"Polygon","coordinates":[[[a,b],[c,b],[c,d],[a,d],[a,b]]]})
        }
        let data = serde_json::json!({"type":"FeatureCollection","name":"DEPARE","features":[
            {"type":"Feature","properties":{"DRVAL1":10.},"geometry":polygon(4.,52.,4.02,52.02)},
            {"type":"Feature","properties":{"DRVAL1":1.},"geometry":polygon(4.01,52.01,4.012,52.012)}
        ]});
        std::fs::write(&path, data.to_string()).unwrap();
        let mut d = Dataset::open(path.to_str().unwrap()).unwrap();
        fn corridor(a: f64, b: f64, c: f64, d: f64) -> Vec<(f64, f64)> {
            vec![(b, a), (b, c), (d, c), (d, a), (b, a)]
        }
        assert_eq!(
            d.grounding(&corridor(4.001, 52.001, 4.002, 52.002), 3.)
                .unwrap()
                .status,
            "Assessed"
        );
        assert_eq!(
            d.grounding(&corridor(4.0101, 52.0101, 4.011, 52.011), 3.)
                .unwrap()
                .status,
            "HAZARD"
        );
        assert_eq!(
            d.grounding(&corridor(4.019, 52.019, 4.021, 52.021), 3.)
                .unwrap()
                .status,
            "Unavailable"
        );
        drop(d);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "requires GDAL runtime and external fixture directory"]
    fn chart_fixtures() {
        let base = std::env::var("DNG_GDAL_FIXTURES").expect("Set DNG_GDAL_FIXTURES");
        for file in ["australia4c.kap", "1B5X02NE.000"] {
            let path = std::path::Path::new(&base)
                .join(file)
                .to_string_lossy()
                .into_owned();
            let info = info(&path).unwrap();
            let b = info.bounds.unwrap();
            let (x, y) = world((b[1] + b[3]) / 2., (b[0] + b[2]) / 2.);
            let image = Dataset::open(&path)
                .unwrap()
                .tile(Key {
                    generation: 1,
                    z: 10,
                    x: (x * 1024.) as u32,
                    y: (y * 1024.) as u32,
                })
                .unwrap()
                .unwrap();
            assert_eq!(image.size, [256, 256]);
        }
    }
}

impl Dataset {
    /// Conservative corridor test: all of the footprint must be covered by
    /// sufficiently deep DEPARE geometry. Image colours are never used as depth.
    pub fn grounding(
        &mut self,
        corridor: &[(f64, f64)],
        required: f64,
    ) -> anyhow::Result<crate::safety::ChartAssessment> {
        use crate::safety::ChartAssessment;
        anyhow::ensure!(
            self.vector,
            "Depth look-ahead requires vector ENC depth areas"
        );
        anyhow::ensure!(
            corridor.len() >= 4 && required.is_finite(),
            "Invalid safety corridor"
        );
        let create = api!(
            self,
            OGR_G_CreateGeometryFromJson,
            unsafe extern "C" fn(*const c_char) -> H
        );
        let destroy = api!(self, OGR_G_DestroyGeometry, unsafe extern "C" fn(H));
        let clone_geom = api!(self, OGR_G_Clone, unsafe extern "C" fn(H) -> H);
        let intersects = api!(self, OGR_G_Intersects, unsafe extern "C" fn(H, H) -> c_int);
        let difference = api!(self, OGR_G_Difference, unsafe extern "C" fn(H, H) -> H);
        let empty = api!(self, OGR_G_IsEmpty, unsafe extern "C" fn(H) -> c_int);
        let valid = api!(self, OGR_G_IsValid, unsafe extern "C" fn(H) -> c_int);
        struct Geometry {
            h: H,
            destroy: unsafe extern "C" fn(H),
        }
        impl Drop for Geometry {
            fn drop(&mut self) {
                if !self.h.is_null() {
                    unsafe { (self.destroy)(self.h) }
                }
            }
        }
        let coords: Vec<Vec<f64>> = corridor.iter().map(|(a, b)| vec![*b, *a]).collect();
        let text =
            CString::new(serde_json::json!({"type":"Polygon","coordinates":[coords]}).to_string())?;
        let shape = Geometry {
            h: unsafe { create(text.as_ptr()) },
            destroy,
        };
        anyhow::ensure!(
            !shape.h.is_null() && unsafe { valid(shape.h) } != 0,
            "Invalid look-ahead polygon"
        );
        let mut remaining = Geometry {
            h: unsafe { clone_geom(shape.h) },
            destroy,
        };
        anyhow::ensure!(
            !remaining.h.is_null(),
            "Cannot construct safety coverage geometry"
        );
        let layer = api!(
            self,
            GDALDatasetGetLayerByName,
            unsafe extern "C" fn(H, *const c_char) -> H
        );
        let filter = api!(
            self,
            OGR_L_SetSpatialFilterRect,
            unsafe extern "C" fn(H, f64, f64, f64, f64)
        );
        let reset = api!(self, OGR_L_ResetReading, unsafe extern "C" fn(H));
        let next = api!(self, OGR_L_GetNextFeature, unsafe extern "C" fn(H) -> H);
        let geom = api!(self, OGR_F_GetGeometryRef, unsafe extern "C" fn(H) -> H);
        let free_feature = api!(self, OGR_F_Destroy, unsafe extern "C" fn(H));
        let field_index = api!(
            self,
            OGR_F_GetFieldIndex,
            unsafe extern "C" fn(H, *const c_char) -> c_int
        );
        let field_valid = api!(
            self,
            OGR_F_IsFieldSetAndNotNull,
            unsafe extern "C" fn(H, c_int) -> c_int
        );
        let field_double = api!(
            self,
            OGR_F_GetFieldAsDouble,
            unsafe extern "C" fn(H, c_int) -> f64
        );
        struct Feature {
            h: H,
            destroy: unsafe extern "C" fn(H),
        }
        impl Drop for Feature {
            fn drop(&mut self) {
                unsafe { (self.destroy)(self.h) }
            }
        }
        let minx = corridor.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let maxx = corridor
            .iter()
            .map(|p| p.1)
            .fold(f64::NEG_INFINITY, f64::max);
        let miny = corridor.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let maxy = corridor
            .iter()
            .map(|p| p.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let start = std::time::Instant::now();
        let mut total = 0;
        let mut areas = 0;
        let mut hazards = 0;
        let mut messages = vec![];
        let mut unknown = false;
        for name in ["DEPARE", "LNDARE", "WRECKS", "UWTROC", "OBSTRN"] {
            let n = CString::new(name)?;
            let l = unsafe { layer(self.h, n.as_ptr()) };
            if l.is_null() {
                continue;
            }
            unsafe {
                filter(l, minx, miny, maxx, maxy);
                reset(l)
            }
            loop {
                let h = unsafe { next(l) };
                if h.is_null() {
                    break;
                }
                let feature = Feature {
                    h,
                    destroy: free_feature,
                };
                let g = unsafe { geom(feature.h) };
                total += 1;
                anyhow::ensure!(
                    total <= 10000 && start.elapsed().as_secs_f64() < 3.,
                    "Chart safety assessment exceeded its worker budget; coverage unknown"
                );
                if g.is_null() {
                    unknown = true;
                    continue;
                }
                anyhow::ensure!(
                    unsafe { valid(g) } != 0,
                    "Invalid ENC geometry; safety assessment unavailable"
                );
                if unsafe { intersects(shape.h, g) } == 0 {
                    continue;
                }
                let field = if name == "DEPARE" {
                    c"DRVAL1"
                } else {
                    c"VALSOU"
                };
                let idx = unsafe { field_index(h, field.as_ptr()) };
                let depth = if idx >= 0 && unsafe { field_valid(h, idx) } != 0 {
                    let d = unsafe { field_double(h, idx) };
                    d.is_finite().then_some(d)
                } else {
                    None
                };
                if name == "DEPARE" {
                    areas += 1;
                    if let Some(d) = depth {
                        if d < required {
                            hazards += 1;
                            if messages.len() < 4 {
                                messages.push(format!(
                                    "Depth area minimum {d:.2} m is below required {required:.2} m"
                                ));
                            }
                        } else {
                            let difference_h = unsafe { difference(remaining.h, g) };
                            anyhow::ensure!(
                                !difference_h.is_null(),
                                "Cannot verify continuous ENC depth coverage (GEOS required)"
                            );
                            let old = std::mem::replace(
                                &mut remaining,
                                Geometry {
                                    h: difference_h,
                                    destroy,
                                },
                            );
                            drop(old);
                        }
                    } else {
                        unknown = true;
                    }
                } else if name == "LNDARE" || depth.is_none_or(|d| d < required) {
                    hazards += 1;
                    if messages.len() < 4 {
                        messages.push(if name == "LNDARE" {
                            "Land intersects the look-ahead corridor".into()
                        } else {
                            format!("{name} danger/unknown depth intersects the corridor")
                        });
                    }
                }
            }
        }
        let covered = unsafe { empty(remaining.h) } != 0;
        let (status, detail) = if hazards > 0 {
            ("HAZARD", messages.join("; "))
        } else if !unknown && areas > 0 && covered {
            ("Assessed","No mapped hazard in the fully assessed depth corridor; manual datum/water-level allowances apply".into())
        } else {
            (
                "Unavailable",
                "Incomplete or unknown ENC depth coverage in the corridor; no clearance assurance"
                    .into(),
            )
        };
        Ok(ChartAssessment {
            status: status.into(),
            detail,
            hazards,
            checked_at: crate::model::now(),
            required_chart_depth_m: required,
            corridor: corridor.to_vec(),
        })
    }
}
