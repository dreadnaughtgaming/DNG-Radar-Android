mod acquisition;
mod appearance;
mod assets;
mod backend;
mod charts;
mod diagnostics;
mod fusion;
mod gdal;
mod input;
mod model;
mod nav;
mod outputs;
mod picking;
pub mod platform;
mod quality;
mod radar;
mod radar_controls;
mod rotation;
mod safety;
mod sensors;
mod systems;
mod ui;
mod wire;
use std::sync::Arc;
pub fn has(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}
fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.windows(2).find(|p| p[0] == name).map(|p| p[1].clone())
}
pub fn launch(
    rt: &tokio::runtime::Runtime,
    s: Arc<model::Shared>,
    rx: tokio::sync::mpsc::Receiver<serde_json::Value>,
    master: bool,
) {
    if master {
        rt.spawn(systems::run(s.clone()));
        input::serial(s.clone());
        outputs::raw(s.clone());
        for (name, task) in [
            (
                "Server",
                Box::pin(backend::serve(s.clone()))
                    as std::pin::Pin<
                        Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>,
                    >,
            ),
            ("Navigation bridge", Box::pin(backend::bridge(s.clone()))),
        ] {
            let s = s.clone();
            rt.spawn(async move {
                if let Err(e) = task.await {
                    s.log(name, e.to_string());
                    s.status(format!("{name} failed: {e}"));
                }
            });
        }
        rt.spawn(backend::master(s.clone(), rx));
        rt.spawn(input::udp(s.clone()));
        rt.spawn(outputs::metadata(s));
    } else {
        rt.spawn(backend::client(s, rx));
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    ServerClient,
    Client,
    Server,
}
static ROLE: std::sync::OnceLock<Role> = std::sync::OnceLock::new();
pub fn role() -> Role {
    *ROLE.get().unwrap_or(&Role::ServerClient)
}
/// Android entry: called by the `dng-android` cdylib from `android_main`.
///
/// The phone or tablet runs the network-client role. It connects to a DNG
/// server (ServerClient/Server on the radar PC, or a Mayara-backed server).
#[cfg(target_os = "android")]
pub fn android_entry(app: android_activity::AndroidApp) {
    let internal = app
        .internal_data_path()
        .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp/dng"));
    platform::install_android(platform::Android {
        internal,
        external: app.external_data_path(),
        native_libs: std::fs::read_to_string("/proc/self/maps")
            .ok()
            .and_then(|m| platform::native_dir_from_maps(&m, "libdng_android.so")),
    });
    // A radar display must not fall asleep while the operator watches it.
    app.set_window_flags(
        android_activity::WindowManagerFlags::KEEP_SCREEN_ON,
        android_activity::WindowManagerFlags::empty(),
    );
    let _ = ANDROID_APP.set(app);
    // Server + display, or display only: chosen in Settings → Display, applied on restart.
    let role = if platform::server_requested(&model::dir()) {
        Role::ServerClient
    } else {
        Role::Client
    };
    platform::set_inset_source(|| {
        let Some(app) = ANDROID_APP.get() else {
            return [0.; 4];
        };
        let Some(win) = app.native_window() else {
            return [0.; 4];
        };
        let r = app.content_rect();
        platform::insets_from_rect((win.width(), win.height()), (r.left, r.top, r.right, r.bottom))
    });
    entry(role);
}
#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<android_activity::AndroidApp> = std::sync::OnceLock::new();
pub fn entry(role: Role) {
    let _ = ROLE.set(role);
    if let Err(e) = run() {
        let _ = std::fs::create_dir_all(model::dir());
        let _ = std::fs::write(model::dir().join("startup-error.txt"), format!("{e:#}"));
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}
fn run() -> anyhow::Result<()> {
    let mut c = model::Config::load();
    if platform::is_android()
        && let Some((file, conn)) = platform::import_connection()
    {
        let mut next = c.clone();
        next.server_url = conn.server_url;
        next.key = conn.key;
        if next.save().is_ok() {
            c = next;
            let _ = std::fs::rename(&file, file.with_extension("json.imported"));
        } else {
            eprintln!("Ignored {}: invalid server URL or key", file.display());
        }
    }
    if has("--demo") {
        c.demo = true
    }
    if let Some(v) = arg("--chart") {
        c.chart = v
    }
    if let Some(v) = arg("--listen") {
        c.listen = v
    }
    if let Some(v) = arg("--url") {
        c.server_url = v
    }
    if let Some(v) = arg("--key") {
        c.key = v
    }
    if let Some(path) = arg("--benchmark") {
        let report = charts::benchmark(&path)?;
        std::fs::write(
            arg("--report").unwrap_or_else(|| "dng-benchmark.json".into()),
            serde_json::to_vec_pretty(&report)?,
        )?;
        return Ok(());
    }
    if let Some(path) = arg("--probe") {
        let mut v = serde_json::json!({"name":"Direct Navigation & Guidance","author":"Jeffrey","version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"arch":std::env::consts::ARCH});
        if !c.chart.is_empty() {
            let result = (|| -> anyhow::Result<serde_json::Value> {
                let info = gdal::info(&c.chart)?;
                let b = info
                    .bounds
                    .ok_or_else(|| anyhow::anyhow!("No chart extent"))?;
                let (x, y) = charts::world((b[1] + b[3]) / 2., (b[0] + b[2]) / 2.);
                let mut d = gdal::Dataset::open(&c.chart)?;
                let img = d
                    .tile(charts::Key {
                        generation: 1,
                        z: 10,
                        x: (x * 1024.) as u32,
                        y: (y * 1024.) as u32,
                    })?
                    .ok_or_else(|| anyhow::anyhow!("No chart tile"))?;
                Ok(serde_json::json!({"name":info.name,"size":img.size,"bounds":b,"rendered":true}))
            })();
            v["chart"] = match result {
                Ok(v) => v,
                Err(e) => serde_json::json!({"error":e.to_string()}),
            };
        }
        std::fs::write(path, serde_json::to_vec_pretty(&v)?)?;
        return Ok(());
    }
    if has("--headless") || role() == Role::Server {
        c.validate()?;
        c.save()?;
        println!(
            "Direct Navigation & Guidance · by Jeffrey · {}\nListening: {}\nConnection key is stored in {}\nCtrl+C to stop.",
            env!("CARGO_PKG_VERSION"),
            c.listen,
            model::dir().join("config.json").display()
        );
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let (s, rx) = model::Shared::new(c);
        let master = !has("--client");
        launch(&rt, s.clone(), rx, master);
        rt.block_on(async {
            if let Some(v) = arg("--seconds") {
                tokio::time::sleep(Duration::from_secs(v.parse().unwrap_or(10))).await;
            } else {
                tokio::signal::ctrl_c().await?;
            }
            if let Some(path) = arg("--report") {
                let state = if master {
                    s.snapshot()
                } else {
                    s.state.lock().unwrap().clone()
                };
                std::fs::write(
                    path,
                    serde_json::to_vec_pretty(&serde_json::json!({"state":state}))?,
                )?;
            }
            s.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok::<_, anyhow::Error>(())
        })?;
        return Ok(());
    }
    let start = Some(if has("--master") {
        true
    } else if has("--client") {
        false
    } else {
        role() != Role::Client
    });
    // QA aid: `--qa-size 411x800` opens a phone-sized window to check the compact layout.
    let qa_size = arg("--qa-size").and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
    });
    #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Direct Navigation & Guidance — by Jeffrey")
            .with_inner_size(qa_size.unwrap_or([1500., 940.]))
            .with_min_inner_size(qa_size.unwrap_or([1100., 700.]))
            .with_icon(eframe::egui::IconData {
                rgba: include_bytes!("../assets/icon.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    #[cfg(target_os = "android")]
    {
        options.android_app = ANDROID_APP.get().cloned();
    }
    eframe::run_native(
        "Direct Navigation & Guidance",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, c, start, arg("--screenshot"))))),
    )
    .map_err(|e| anyhow::anyhow!("Native display: {e}"))?;
    Ok(())
}
use std::time::Duration;
