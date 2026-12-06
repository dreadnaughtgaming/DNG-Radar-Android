//! Platform services that differ between Windows, desktop Linux and Android.
//!
//! Everything here compiles and is unit-tested on every platform. Only the
//! Android entry glue (`android_entry`) is gated behind `target_os = "android"`.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Folders handed over by the Android activity at start-up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Android {
    /// App-private storage (`Context.getFilesDir()`); always writable.
    pub internal: PathBuf,
    /// App-specific external storage (`getExternalFilesDir()`), if mounted.
    pub external: Option<PathBuf>,
    /// Folder that holds this app's extracted `lib*.so` files.
    pub native_libs: Option<PathBuf>,
}

static ANDROID: OnceLock<Android> = OnceLock::new();

/// Registers the Android folders. Only the first call has an effect.
pub fn install_android(a: Android) {
    let _ = ANDROID.set(a);
}

static INSET_SOURCE: OnceLock<fn() -> [f32; 4]> = OnceLock::new();

/// Registers how to read the system-bar/cutout insets in physical pixels.
pub fn set_inset_source(f: fn() -> [f32; 4]) {
    let _ = INSET_SOURCE.set(f);
}

/// Pixels covered by system UI: `[top, bottom, left, right]`; zeros when unknown.
pub fn system_insets_px() -> [f32; 4] {
    INSET_SOURCE.get().map_or([0.; 4], |f| f())
}

/// Converts an Android content rectangle (the screen area free of system bars and
/// keyboard, in screen coordinates) into insets `[top, bottom, left, right]` for a
/// drawing surface of `window` pixels.
///
/// Two layouts exist. Edge-to-edge: the surface covers the whole screen, so the
/// rectangle sits inside it and the offsets are the bar sizes. Bars-excluded: Android
/// already placed the surface between the bars, so it is as large as the rectangle and
/// nothing may be reserved again (that would leave a double gap). An empty or unset
/// rectangle means "unknown".
pub fn insets_from_rect(
    window: (i32, i32),
    rect: (i32, i32, i32, i32), // left, top, right, bottom
) -> [f32; 4] {
    let (l, t, r, b) = rect;
    if r <= l || b <= t || window.0 <= 0 || window.1 <= 0 {
        return [0.; 4];
    }
    if ((r - l) - window.0).abs() <= 2 && ((b - t) - window.1).abs() <= 2 {
        return [0.; 4];
    }
    [
        t.max(0) as f32,
        (window.1 - b).max(0) as f32,
        l.max(0) as f32,
        (window.0 - r).max(0) as f32,
    ]
}

pub fn android() -> Option<&'static Android> {
    ANDROID.get()
}

/// True when the app is running as an Android package.
pub fn is_android() -> bool {
    cfg!(target_os = "android") || ANDROID.get().is_some()
}

/// Application data folder override for Android (config, theme, logs).
pub fn data_dir() -> Option<PathBuf> {
    android().map(|a| a.internal.clone())
}

/// Finds the folder holding this app's native libraries by looking for any
/// mapped file called `lib_name` in `/proc/self/maps`.
///
/// This avoids JNI: the loader already knows where it put our own library, and
/// the app's other native libraries (a bundled Mayara or GDAL) live next to it.
pub fn native_dir_from_maps(maps: &str, lib_name: &str) -> Option<PathBuf> {
    maps.lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .find(|path| path.ends_with(lib_name))
        .and_then(|path| Path::new(path).parent())
        .map(Path::to_path_buf)
}

pub fn native_dir() -> Option<PathBuf> {
    android().and_then(|a| a.native_libs.clone())
}

/// A native library or executable shipped inside the APK as `lib<name>.so`.
pub fn bundled(file: &str) -> Option<PathBuf> {
    let p = native_dir()?.join(file);
    p.is_file().then_some(p)
}

/// Folders searched by the in-app chart browser, most useful first.
///
/// Android: a shared `DNG/charts` folder (needs "All files access" granted in
/// system settings), then the app-specific folders that need no permission.
/// Elsewhere: `$DNG_CHART_DIR`, the data folder and the home folder.
pub fn chart_folders() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    if let Some(p) = std::env::var_os("DNG_CHART_DIR") {
        v.push(p.into());
    }
    if let Some(a) = android() {
        v.push(PathBuf::from("/storage/emulated/0/DNG/charts"));
        v.push(PathBuf::from("/storage/emulated/0/Download"));
        if let Some(e) = &a.external {
            v.push(e.join("charts"));
        }
        v.push(a.internal.join("charts"));
    } else {
        v.push(crate::model::dir().join("charts"));
        if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            v.push(PathBuf::from(h));
        }
    }
    v.dedup();
    v
}

/// Address the DNG server may listen on. On Android the phone is both server and display,
/// so the port is only opened on the device itself (127.0.0.1), whatever the config says.
pub fn listen_address(configured: &str, android: bool) -> String {
    if !android {
        return configured.to_string();
    }
    let port = configured.rsplit(':').next().filter(|p| p.parse::<u16>().is_ok());
    format!("127.0.0.1:{}", port.unwrap_or("8765"))
}

/// Name of the helper executable shipped inside the APK (an ELF file named like a library).
pub const MAYARA_LIB: &str = "libmayara_server.so";

/// True when this APK contains a Mayara server for the server role to start.
pub fn has_bundled_mayara() -> bool {
    bundled(MAYARA_LIB).is_some()
}

/// Which role the operator chose for this device: `role.txt` in `dir` holds `server`
/// or `client`. Anything else, or no file, means client.
pub fn server_requested(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("role.txt")).is_ok_and(|t| t.trim() == "server")
}

pub fn set_server_requested(dir: &Path, server: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("role.txt"), if server { "server" } else { "client" })
}

pub const CHART_EXTENSIONS: [&str; 5] = ["mbtiles", "kap", "tif", "tiff", "000"];

/// Chart files directly inside `folder`, sorted by name. Unreadable folders
/// yield an error string suitable for showing to the operator.
pub fn list_charts(folder: &Path) -> Result<Vec<(String, u64)>, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut out: Vec<(String, u64)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            let ext = Path::new(&name).extension()?.to_str()?.to_ascii_lowercase();
            (meta.is_file() && CHART_EXTENSIONS.contains(&ext.as_str())).then_some((name, meta.len()))
        })
        .collect();
    out.sort_by_key(|(n, _)| n.to_lowercase());
    Ok(out)
}

/// Connection details dropped into the app folder by the operator, so a
/// long connection key never has to be typed on a touch keyboard.
///
/// File: `connection.json` in any chart folder or the app data folder, e.g.
/// `{"server_url":"http://192.168.1.20:8765","key":"<32+ characters>"}`.
#[derive(serde::Deserialize)]
pub struct Connection {
    pub server_url: String,
    pub key: String,
}

pub fn import_connection() -> Option<(PathBuf, Connection)> {
    let mut places: Vec<PathBuf> = vec![crate::model::dir()];
    places.extend(chart_folders());
    if let Some(a) = android() {
        if let Some(e) = &a.external {
            places.push(e.clone());
        }
        places.push(PathBuf::from("/storage/emulated/0/DNG"));
    }
    places.into_iter().find_map(|p| {
        let file = p.join("connection.json");
        let bytes = std::fs::read(&file).ok()?;
        let c: Connection = serde_json::from_slice(&bytes).ok()?;
        Some((file, c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_native_folder_from_proc_maps() {
        let maps = "\
7f00 r-xp 00000000 00:00 0                          /system/lib64/libc.so
7f10 r-xp 00001000 fd:01 99  /data/app/~~x/com.jeffrey.dng-y/lib/arm64/libdng_android.so
7f20 r--p 00002000 fd:01 99  /data/app/~~x/com.jeffrey.dng-y/lib/arm64/libdng_android.so
";
        assert_eq!(
            native_dir_from_maps(maps, "libdng_android.so"),
            Some(PathBuf::from("/data/app/~~x/com.jeffrey.dng-y/lib/arm64"))
        );
        assert_eq!(native_dir_from_maps(maps, "libmissing.so"), None);
        assert_eq!(native_dir_from_maps("", "libdng_android.so"), None);
    }

    #[test]
    fn lists_only_chart_files_sorted() {
        let d = std::env::temp_dir().join(format!("dng-charts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub.mbtiles")).unwrap();
        for (n, len) in [("b.MBTILES", 3), ("a.tif", 2), ("notes.txt", 1), ("c.000", 4)] {
            std::fs::write(d.join(n), vec![0; len]).unwrap();
        }
        let got = list_charts(&d).unwrap();
        assert_eq!(
            got,
            vec![("a.tif".into(), 2), ("b.MBTILES".into(), 3), ("c.000".into(), 4)]
        );
        assert!(list_charts(&d.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn insets_from_content_rect() {
        assert_eq!(insets_from_rect((1080, 2400), (0, 96, 1080, 2300)), [96., 100., 0., 0.]);
        assert_eq!(insets_from_rect((2400, 1080), (110, 0, 2290, 1080)), [0., 0., 110., 110.]);
        assert_eq!(insets_from_rect((1080, 2400), (0, 0, 0, 0)), [0.; 4]);
        // Surface already sits between the bars: no second gap.
        assert_eq!(insets_from_rect((1080, 2204), (0, 96, 1080, 2300)), [0.; 4]);
        // Keyboard shrinks both the surface and the rectangle: still nothing to add.
        assert_eq!(insets_from_rect((1080, 1200), (0, 96, 1080, 1296)), [0.; 4]);
        assert_eq!(insets_from_rect((0, 0), (0, 0, 10, 10)), [0.; 4]);
        assert_eq!(insets_from_rect((100, 100), (-5, -5, 100, 100)), [0.; 4]);
    }
    #[test]
    fn android_listens_on_loopback_only() {
        assert_eq!(listen_address("0.0.0.0:8765", false), "0.0.0.0:8765");
        assert_eq!(listen_address("0.0.0.0:8765", true), "127.0.0.1:8765");
        assert_eq!(listen_address("192.168.1.5:9000", true), "127.0.0.1:9000");
        assert_eq!(listen_address("[::]:7000", true), "127.0.0.1:7000");
        assert_eq!(listen_address("nonsense", true), "127.0.0.1:8765");
    }
    #[test]
    fn role_choice_is_remembered_and_defaults_to_client() {
        let d = std::env::temp_dir().join(format!("dng-role-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(!server_requested(&d));
        set_server_requested(&d, true).unwrap();
        assert!(server_requested(&d));
        set_server_requested(&d, false).unwrap();
        assert!(!server_requested(&d));
        std::fs::write(d.join("role.txt"), "garbage").unwrap();
        assert!(!server_requested(&d));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn connection_file_parses() {
        let c: Connection =
            serde_json::from_str(r#"{"server_url":"http://10.0.0.5:8765","key":"abcdefabcdefabcdef"}"#)
                .unwrap();
        assert_eq!(c.server_url, "http://10.0.0.5:8765");
        assert!(serde_json::from_str::<Connection>(r#"{"key":"x"}"#).is_err());
    }
}
