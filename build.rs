use std::{env, fs, path::PathBuf, process::Command};
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("assets/runtime-hashes.rs", out.join("runtime_hashes.rs")).unwrap();
    for f in ["runtime-hashes.rs", "dng.ico", "dng.manifest"] {
        println!("cargo:rerun-if-changed=assets/{f}");
    }
    if !env::var("TARGET").unwrap().contains("windows") {
        return;
    }
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    for (bin, description) in [
        ("ServerClient", "Radar server and operations console"),
        ("Client", "Radar operations client"),
        ("Server", "Headless radar server"),
    ] {
        let icon = root
            .join("assets/dng.ico")
            .to_string_lossy()
            .replace('\\', "/");
        let manifest = root
            .join("assets/dng.manifest")
            .to_string_lossy()
            .replace('\\', "/");
        let rc = format!(
            r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION 0,5,0,0
PRODUCTVERSION 0,5,0,0
FILEOS 0x40004L
FILETYPE 1
BEGIN
BLOCK "StringFileInfo"
BEGIN
BLOCK "040904B0"
BEGIN
VALUE "CompanyName", "Jeffrey\0"
VALUE "FileDescription", "Direct Navigation & Guidance - {description}\0"
VALUE "FileVersion", "0.5.0\0"
VALUE "InternalName", "{bin}\0"
VALUE "OriginalFilename", "{bin}.exe\0"
VALUE "ProductName", "Direct Navigation & Guidance\0"
VALUE "ProductVersion", "0.5.0\0"
VALUE "LegalCopyright", "Copyright Jeffrey. GPL-3.0-or-later.\0"
END
END
BLOCK "VarFileInfo"
BEGIN
VALUE "Translation", 0x409, 1200
END
END
"#
        );
        let source = out.join(format!("{bin}.rc"));
        fs::write(&source, rc).unwrap();
        let object = out.join(format!("{bin}.res.o"));
        let tool = env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
        assert!(
            Command::new(tool)
                .args(["--input-format=rc", "--output-format=coff"])
                .arg(source)
                .arg(&object)
                .status()
                .expect("Windows resource compiler required")
                .success()
        );
        println!("cargo:rustc-link-arg-bin={bin}={}", object.display());
    }
}
