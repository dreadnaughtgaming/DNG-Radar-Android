#![cfg_attr(not(windows), allow(dead_code))]
use sha2::{Digest, Sha256};
use std::path::PathBuf;
include!(concat!(env!("OUT_DIR"), "/runtime_hashes.rs"));
fn runtime() -> anyhow::Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Missing application folder"))?
        .join("runtime"))
}
fn checked(folder: &std::path::Path, name: &str, hash: &str) -> anyhow::Result<()> {
    let path = folder.join(name);
    let bytes = std::fs::read(&path).map_err(|e| {
        anyhow::anyhow!(
            "Runtime file {}: {e}. Extract the entire distribution.",
            path.display()
        )
    })?;
    anyhow::ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == hash,
        "Runtime integrity check failed: {}",
        path.display()
    );
    Ok(())
}
pub fn mayara() -> anyhow::Result<PathBuf> {
    #[cfg(windows)]
    {
        let folder = runtime()?;
        checked(&folder, "mayara-server.exe", MAYARA_HASH)?;
        Ok(folder.join("mayara-server.exe"))
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = std::env::var_os("DNG_MAYARA_PATH") {
            return Ok(PathBuf::from(p));
        }
        if crate::platform::is_android() {
            return crate::platform::bundled("libmayara_server.so").ok_or_else(|| {
                anyhow::anyhow!(
                    "This APK does not contain a Mayara server (libmayara_server.so). \
                     Use this device as a client of a DNG server instead"
                )
            });
        }
        Err(anyhow::anyhow!("Set DNG_MAYARA_PATH for this platform"))
    }
}
pub fn gdal() -> anyhow::Result<PathBuf> {
    let folder = runtime()?.join("gdal");
    static VERIFIED: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    let r = VERIFIED.get_or_init(|| {
        for (name, hash) in GDAL_HASHES {
            checked(&folder, name, hash).map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    r.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(folder)
}
