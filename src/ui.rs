use crate::{
    appearance::Theme,
    charts::{Charts, latlon, world},
    diagnostics::{Diagnostics, Page as LogPage},
    model::{self, Config, Marker, Shared, State},
    platform, radar_controls,
};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
const BLUE: Color32 = Color32::from_rgb(110, 190, 224);
const AMBER: Color32 = Color32::from_rgb(255, 188, 77);
#[derive(Clone, Copy, PartialEq)]
enum Placement {
    Vrm,
    Ebl,
}
#[derive(Default)]
struct Measurements {
    vrm: Option<f64>,
    ebl: Option<(f64, bool)>, // bearing and true/relative reference
    armed: Option<Placement>,
    menu: Option<Marker>,
}
struct View {
    low_visibility: bool,
    measurements: Measurements,
    radar_id: String,
    center: (f64, f64),
    zoom: f64,
    follow: bool,
    north: bool,
    chart: bool,
    fill: bool,
}
/// Screens narrower than this (in points) use the phone layout.
const COMPACT_WIDTH: f32 = 900.;
const UI_SIZES: [(f32, &str); 5] = [
    (0.8, "80%"),
    (1.0, "100%"),
    (1.25, "125%"),
    (1.5, "150%"),
    (1.75, "175%"),
];
/// Which screen the phone layout shows under the header.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Radar,
    Controls,
    Contacts,
}
/// In-app chart file chooser, used wherever no native file dialog exists.
struct ChartBrowser {
    folders: Vec<std::path::PathBuf>,
    folder: usize,
    files: Result<Vec<(String, u64)>, String>,
}
impl ChartBrowser {
    fn new() -> Self {
        let mut b = Self {
            folders: platform::chart_folders(),
            folder: 0,
            files: Ok(vec![]),
        };
        // Start in the first folder that actually holds charts.
        b.folder = b
            .folders
            .iter()
            .position(|f| platform::list_charts(f).is_ok_and(|v| !v.is_empty()))
            .unwrap_or(0);
        b.refresh();
        b
    }
    fn refresh(&mut self) {
        self.files = match self.folders.get(self.folder) {
            Some(f) => platform::list_charts(f),
            None => Ok(vec![]),
        };
    }
}
/// Extra space kept free at the screen edges, in points: `[top, other sides]`.
/// Android devices differ in how they hide the top of the window behind the status
/// bar, camera cutout or pull-down gesture, so the operator can adjust it.
const EDGE_CHOICES: [f32; 6] = [0., 16., 32., 48., 64., 96.];
fn edge_file() -> std::path::PathBuf {
    model::dir().join("edge-padding.txt")
}
fn read_edge() -> [f32; 2] {
    let default = if platform::is_android() { [8., 4.] } else { [0., 0.] };
    let Ok(t) = std::fs::read_to_string(edge_file()) else {
        return default;
    };
    let v: Vec<f32> = t.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    match v[..] {
        [a, b] if (0. ..=160.).contains(&a) && (0. ..=160.).contains(&b) => [a, b],
        _ => default,
    }
}
fn ui_scale_file() -> std::path::PathBuf {
    model::dir().join("ui-scale.txt")
}
fn read_ui_scale() -> f32 {
    std::fs::read_to_string(ui_scale_file())
        .ok()
        .and_then(|t| t.trim().parse::<f32>().ok())
        .filter(|v| (0.5..=2.5).contains(v))
        .unwrap_or(1.)
}
/// Larger touch targets for finger operation.
fn touch_style(ctx: &egui::Context) {
    let mut st = (*ctx.style()).clone();
    st.spacing.interact_size = Vec2::new(48., 40.);
    st.spacing.button_padding = Vec2::new(12., 8.);
    st.spacing.item_spacing = Vec2::new(8., 8.);
    st.spacing.slider_width = 160.;
    st.spacing.icon_width = 24.;
    st.spacing.icon_spacing = 8.;
    st.spacing.scroll.bar_width = 10.;
    ctx.set_style(st);
}
/// Fits a window to the screen when the phone layout is active.
fn fit<'a>(w: egui::Window<'a>, ctx: &egui::Context) -> egui::Window<'a> {
    let screen = ctx.content_rect().size();
    if screen.x >= COMPACT_WIDTH {
        return w;
    }
    let size = screen - Vec2::splat(12.);
    w.anchor(egui::Align2::CENTER_CENTER, [0., 0.])
        .resizable(false)
        .min_size(Vec2::ZERO)
        .default_size(size)
        .max_size(size)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsRole {
    Operator,
    Maintainer,
}
pub struct App {
    theme: Theme,
    chart_path: String,
    section: SettingsRole,
    maintenance_secret: String,
    log_page: LogPage,
    server_logs: bool,
    diag_cache: Option<Diagnostics>,
    diag_result: Option<crossbeam_channel::Receiver<Result<Diagnostics, String>>>,
    diag_at: Option<Instant>,
    diag_error: String,
    demo_position: Option<[f64; 2]>,
    measurements: Measurements,
    measurement_view: usize,
    selected_radar: String,
    control_radar: String,
    echoes: std::collections::BTreeMap<String, crate::picking::EchoMask>,
    textures: std::collections::BTreeMap<String, (egui::TextureHandle, u32)>,
    other: View,
    low_visibility: bool,
    chart_visible: bool,
    fill: bool,
    dual: bool,
    expanded: bool,
    rings: bool,
    link_radar: String,
    link_ais: String,
    last_alarm: String,
    shared: Arc<Shared>,
    runtime: tokio::runtime::Runtime,
    rx: Option<tokio::sync::mpsc::Receiver<Value>>,
    mode: u8,
    config: Config,
    charts: Charts,
    radar: Option<crate::radar::Radar>,
    texture: Option<egui::TextureHandle>,
    range: u32,
    north: bool,
    settings: bool,
    alerts_open: bool,
    operations_open: bool,
    remote_edit: bool,
    remote_result: Option<crossbeam_channel::Receiver<Result<Config, String>>>,
    unlocked: bool,
    password: String,
    tab: String,
    log_tab: String,
    error: String,
    locals: Vec<Marker>,
    selected: Option<String>,
    threshold: u32,
    persistence: u32,
    initial: bool,
    last: Instant,
    frame_ms: f64,
    picker: Option<crossbeam_channel::Receiver<Option<String>>>,
    chart_browser: Option<ChartBrowser>,
    page: Page,
    tools_open: bool,
    edge: [f32; 2],
    share_marks: bool,
    ui_scale: f32,
    frames: u32,
    screenshot: Option<String>,
}
impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        c: Config,
        start: Option<bool>,
        screenshot: Option<String>,
    ) -> Self {
        Self::with_context(&cc.egui_ctx, c, start, screenshot)
    }
    fn with_context(
        ctx: &egui::Context,
        c: Config,
        start: Option<bool>,
        screenshot: Option<String>,
    ) -> Self {
        let theme = Theme::read(&model::dir());
        theme.install(ctx);
        let (shared, rx) = Shared::new(c.clone());
        let mut app = Self {
            theme,
            chart_path: c.chart.clone(),
            section: SettingsRole::Operator,
            maintenance_secret: String::new(),
            log_page: LogPage::Application,
            server_logs: true,
            diag_cache: None,
            diag_result: None,
            diag_at: None,
            diag_error: String::new(),
            demo_position: None,
            measurements: Default::default(),
            measurement_view: 0,
            selected_radar: String::new(),
            control_radar: String::new(),
            textures: Default::default(),
            echoes: Default::default(),
            low_visibility: false,
            other: View {
                low_visibility: false,
                measurements: Default::default(),
                radar_id: crate::arg("--qa-radar-b").unwrap_or_default(),
                center: world(52., 4.),
                zoom: 10.,
                follow: true,
                north: true,
                chart: false,
                fill: true,
            },
            chart_visible: true,
            fill: true,
            dual: crate::has("--qa-dual"),
            expanded: crate::has("--qa-full"),
            rings: false,
            link_radar: String::new(),
            link_ais: String::new(),
            last_alarm: String::new(),
            shared,
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .enable_all()
                .build()
                .unwrap(),
            rx: Some(rx),
            mode: 0,
            config: c,
            charts: Charts::default(),
            radar: None,
            texture: None,
            range: 1852,
            north: true,
            settings: crate::has("--qa-settings"),
            alerts_open: false,
            operations_open: false,
            remote_edit: false,
            remote_result: None,
            unlocked: false,
            password: String::new(),
            tab: "Charts".into(),
            log_tab: String::new(),
            error: String::new(),
            locals: vec![],
            selected: None,
            threshold: 12,
            persistence: 8,
            initial: true,
            last: Instant::now(),
            frame_ms: 0.,
            picker: None,
            chart_browser: None,
            page: match crate::arg("--qa-page").as_deref() {
                Some("controls") => Page::Controls,
                Some("contacts") => Page::Contacts,
                _ => Page::Radar,
            },
            tools_open: false,
            edge: read_edge(),
            share_marks: false,
            ui_scale: 1.,
            frames: 0,
            screenshot,
        };
        if platform::is_android() || crate::has("--qa-touch") {
            touch_style(ctx);
        }
        app.ui_scale = read_ui_scale();
        if (app.ui_scale - 1.).abs() > f32::EPSILON {
            ctx.set_zoom_factor(app.ui_scale);
        }
        if let Some(master) = start {
            app.start(master)
        }
        app
    }
    fn start(&mut self, master: bool) {
        if let Err(e) = self.config.save() {
            self.error = e.to_string();
            return;
        }
        *self.shared.config.lock().unwrap() = self.config.clone();
        self.mode = if master { 1 } else { 2 };
        let rx = self.rx.take().unwrap();
        crate::launch(&self.runtime, self.shared.clone(), rx, master);
        self.radar = Some(crate::radar::start(self.shared.clone(), master));
        if !self.config.chart.is_empty() {
            self.charts.open(self.chart_path.clone());
        }
    }
    fn send(&mut self, mut v: Value) {
        if matches!(v["kind"].as_str(), Some("config" | "mayara_restart")) {
            if !self.unlocked {
                return;
            }
            v["maintenance_password"] = json!(self.maintenance_secret);
        }
        if v.get("antenna_id").is_none() {
            v["antenna_id"] = json!(self.selected_radar);
        }

        if let Err(e) = self.shared.commands.try_send(v) {
            self.error = e.to_string();
        }
    }
    fn state(&self) -> State {
        if self.mode == 1 {
            self.shared.snapshot()
        } else {
            self.shared.state.lock().unwrap().clone()
        }
    }
    fn reset_view(&mut self, s: &State) {
        let _ = s;
        self.fill = true;
        self.charts.follow = true;
    }
    fn swap_view(&mut self) {
        std::mem::swap(&mut self.low_visibility, &mut self.other.low_visibility);
        std::mem::swap(&mut self.measurements, &mut self.other.measurements);
        std::mem::swap(&mut self.selected_radar, &mut self.other.radar_id);
        std::mem::swap(&mut self.charts.center, &mut self.other.center);
        std::mem::swap(&mut self.charts.zoom, &mut self.other.zoom);
        std::mem::swap(&mut self.charts.follow, &mut self.other.follow);
        std::mem::swap(&mut self.north, &mut self.other.north);
        std::mem::swap(&mut self.chart_visible, &mut self.other.chart);
        std::mem::swap(&mut self.fill, &mut self.other.fill);
    }
    fn pane(&mut self, ui: &mut egui::Ui, s: &State, slot: usize) {
        ui.push_id(slot, |ui| {
            if ui.ctx().content_rect().width() < COMPACT_WIDTH {
                ui.horizontal_wrapped(|ui| {
                    let key = egui::Vec2::new(48., ui.spacing().interact_size.y.max(40.));
                    if ui.add(egui::Button::new("−").min_size(key)).clicked() {
                        self.charts.zoom = (self.charts.zoom - 0.5).max(0.);
                        self.fill = false;
                    }
                    if ui.add(egui::Button::new("+").min_size(key)).clicked() {
                        self.charts.zoom = (self.charts.zoom + 0.5).min(22.);
                        self.fill = false;
                    }
                    if ui.button("Fill / follow").clicked() {
                        self.reset_view(s);
                    }
                    ui.selectable_value(&mut self.north, true, "North up");
                    ui.selectable_value(&mut self.north, false, "Head up");
                    ui.toggle_value(&mut self.tools_open, "Options");
                });
                if self.tools_open {
                    ui.horizontal_wrapped(|ui| self.pane_tools(ui, s, slot));
                    ui.separator();
                }
            } else {
                ui.horizontal_wrapped(|ui| self.pane_tools(ui, s, slot));
            }
            self.charts.view_slot = slot;
            let view = s.view(&self.selected_radar);
            self.range = self
                .textures
                .get(&self.selected_radar)
                .map(|v| v.1)
                .unwrap_or_else(|| {
                    view.controls["range"]["value"].as_f64().unwrap_or(1852.) as u32
                });
            self.texture = self.textures.get(&self.selected_radar).map(|v| v.0.clone());
            self.ppi(ui, &view);
        });
    }
    fn pane_tools(&mut self, ui: &mut egui::Ui, s: &State, slot: usize) {
        {
            {
                let old = self.selected_radar.clone();
                egui::ComboBox::from_id_salt("view_radar")
                    .selected_text(
                        s.radars
                            .get(&self.selected_radar)
                            .map(|r| r.name.as_str())
                            .unwrap_or(if self.selected_radar.is_empty() {
                                &s.radar
                            } else {
                                &self.selected_radar
                            }),
                    )
                    .show_ui(ui, |ui| {
                        for (id, r) in &s.radars {
                            ui.selectable_value(
                                &mut self.selected_radar,
                                id.clone(),
                                format!(
                                    "{} · {}{}",
                                    r.name,
                                    id,
                                    if r.online { "" } else { " [offline]" }
                                ),
                            );
                        }
                    });
                if old != self.selected_radar {
                    self.fill = true;
                    self.selected = None;
                    self.measurements.menu = None;
                    self.measurements.armed = None;
                }
                ui.colored_label(
                    ui.visuals().hyperlink_color,
                    if slot == 0 { "VIEW A" } else { "VIEW B" },
                );
                if ui
                    .selectable_label(
                        self.control_radar == self.selected_radar,
                        "Control this radar",
                    )
                    .on_hover_text("Select this antenna for the shared controls on the left")
                    .clicked()
                {
                    self.control_radar = self.selected_radar.clone();
                    self.measurement_view = slot;
                }
                let source = s.view(&self.selected_radar);
                self.source_mode(ui, &source);
                ui.toggle_value(&mut self.low_visibility,"Low visibility")
                    .on_hover_text("This pane only: dim the chart and highlight distance rings and own ship. Radar echoes and antenna controls stay unchanged.");
                ui.checkbox(&mut self.chart_visible, "Chart");
                ui.selectable_value(&mut self.north, true, "North up");
                ui.selectable_value(&mut self.north, false, "Head up");
                if ui.small_button("−").clicked() {
                    self.charts.zoom = (self.charts.zoom - 0.5).max(0.);
                    self.fill = false;
                }
                if ui.small_button("+").clicked() {
                    self.charts.zoom = (self.charts.zoom + 0.5).min(22.);
                    self.fill = false;
                }
                if ui.small_button("Fill / follow").clicked() {
                    self.reset_view(s);
                }
                if ui.small_button("Overview").clicked() {
                    self.reset_view(s);
                    self.fill = false;
                    let lat = s.own.lat.unwrap_or(52.);
                    self.charts.zoom =
                        (std::f64::consts::TAU * 6378137. * lat.to_radians().cos().max(0.01)
                            / self.range.max(50) as f64)
                            .log2()
                            - 1.;
                }
            }
        }
    }
    fn open_chart(&mut self) {
        self.charts.open(self.chart_path.clone());
        if !self.remote_edit {
            self.config.chart = self.chart_path.clone();
        }
        let mut c = self.shared.config.lock().unwrap();
        c.chart = self.chart_path.clone();
        if let Err(e) = c.save() {
            self.error = e.to_string();
        }
    }
    fn browse(&mut self) {
        #[cfg(windows)]
        {
            let (tx, rx) = crossbeam_channel::bounded(1);
            self.picker = Some(rx);
            std::thread::spawn(move || {
                let path = rfd::FileDialog::new()
                    .add_filter("Charts", &["mbtiles", "kap", "tif", "tiff", "000"])
                    .pick_file()
                    .map(|p| p.to_string_lossy().into_owned());
                let _ = tx.send(path);
            });
        }
        #[cfg(not(windows))]
        {
            self.chart_browser = Some(ChartBrowser::new());
        }
    }
    fn chart_browser_window(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.chart_browser.take() else {
            return;
        };
        let mut open = true;
        let mut chosen: Option<std::path::PathBuf> = None;
        fit(
            egui::Window::new("Choose chart")
                .open(&mut open)
                .default_size([520., 420.]),
            ctx,
        )
        .show(ctx, |ui| {
            ui.label("Raster MBTiles are fastest. KAP, GeoTIFF and S-57 need the GDAL runtime.");
            let before = b.folder;
            ui.horizontal_wrapped(|ui| {
                for (i, f) in b.folders.iter().enumerate() {
                    ui.selectable_value(&mut b.folder, i, f.display().to_string());
                }
            });
            if b.folder != before {
                b.refresh();
            }
            if ui.button("Refresh list").clicked() {
                b.refresh();
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| match &b.files {
                Err(e) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                    if platform::is_android() {
                        ui.label(
                            "If this folder exists but cannot be read, enable Settings → Apps → \
                             Direct Navigation & Guidance → Permissions → Files and media → \
                             Allow management of all files, or copy charts into the app-specific folder.",
                        );
                    }
                }
                Ok(files) if files.is_empty() => {
                    ui.label("No chart files in this folder (mbtiles, kap, tif, tiff, 000).");
                }
                Ok(files) => {
                    for (name, len) in files {
                        let label = format!("{name}  ·  {:.1} MB", *len as f64 / 1_048_576.);
                        if ui.add(egui::Button::new(label).min_size(Vec2::new(ui.available_width(), 0.))).clicked() {
                            chosen = Some(b.folders[b.folder].join(name));
                        }
                    }
                }
            });
        });
        if let Some(p) = chosen {
            self.chart_path = p.to_string_lossy().into_owned();
            self.open_chart();
        } else if open {
            self.chart_browser = Some(b);
        }
    }
    fn launcher(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Direct Navigation & Guidance");
            ui.colored_label(ui.visuals().warn_fg_color, &self.error);
            if ui.button("Open configuration").clicked() {
                self.settings = true;
            }
        });
        if self.settings {
            self.settings(ctx);
        }
    }
    fn source_mode(&mut self, ui: &mut egui::Ui, s: &State) {
        let choices = radar_controls::modes(s);
        let current = radar_controls::reported_mode(&s.controls, &s.caps);
        let selected = current
            .as_deref()
            .map(radar_controls::mode_label)
            .unwrap_or("Not reported");
        let mut choose = None;
        ui.add_enabled_ui(!choices.is_empty() && radar_controls::writable(s,"mode"),|ui|{
            egui::ComboBox::from_id_salt(("source_mode",&s.radar_id)).selected_text(format!("Mode: {selected}"))
                .show_ui(ui,|ui|for (id,name) in choices{
                    if ui.selectable_label(current.as_deref()==Some(name.as_str()),radar_controls::mode_label(&name)).clicked() && current.as_deref()!=Some(name.as_str()){choose=Some(id);}
                }).response.on_hover_text("Manufacturer mode for this radar source on every display. A and B from one dome share antenna rotation.");
        });
        if let Some(id) = choose {
            self.send(
                json!({"kind":"control","antenna_id":s.radar_id,"id":"mode","value":{"value":id}}),
            );
        }
    }
    fn left(&mut self, ui: &mut egui::Ui, s: &State) {
        ui.colored_label(
            ui.visuals().hyperlink_color,
            RichText::new("SHARED RADAR CONTROLS").strong(),
        );
        ui.label(format!("{} · {}", s.radar, s.radar_id));
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(220.);
            ui.label("Antenna range · shared by every client");
            let ranges=radar_controls::Ranges::for_source(s);
            let current=s.controls["range"]["value"].as_f64().map(|n|n as u32);
            let mut value=current;
            ui.add_enabled_ui(!ranges.choices.is_empty() && radar_controls::writable(s,"range"),|ui|{
                egui::ComboBox::from_id_salt("antenna_range").selected_text(current.map(radar_controls::format_range).unwrap_or_else(||"Not reported".into())).width(210.)
                    .show_ui(ui,|ui|for &n in &ranges.choices{ui.selectable_value(&mut value,Some(n),radar_controls::format_range(n));});
            });
            if let Some(max)=ranges.choices.last(){ui.small(format!("Maximum selectable: {}",radar_controls::format_range(*max)));}else{ui.small("Range steps unavailable for this source");}
            if ranges.dual_bird {ui.small("Both channels in Bird mode: 24 NM limit");}
            else if let Some(max)=ranges.model_max && ranges.choices.last()!=Some(&max){ui.small(format!("HALO24 rated maximum: {} NM",max/radar_controls::NM));}
            if value!=current && let Some(m)=value {
                self.send(json!({"kind":"control","antenna_id":s.radar_id,"id":"range","value":{"value":m}}));
            }
            ui.label("Radar power");
            ui.horizontal(|ui| {
                for (v, label) in [(1, "Standby"), (2, "Transmit")] {
                    if ui
                        .selectable_label(s.controls["power"]["value"] == v, label)
                        .clicked()
                    {
                        self.send(json!({"kind":"control","antenna_id":s.radar_id,"id":"power","value":{"value":v}}));
                    }
                }
            });
            for (key, label) in [("gain", "Gain"), ("sea", "Sea"), ("rain", "Rain")] {
                let old = s.controls[key]["value"].as_f64().unwrap_or(0.);
                let mut v = old;
                ui.label(format!("{label}   {old:.0}"));
                let r = ui.add(egui::Slider::new(&mut v, 0.0..=100.0).show_value(false));
                if r.drag_stopped() || r.changed() && !r.dragged() {
                    self.send(json!({"kind":"control","antenna_id":s.radar_id,"id":key,"value":{"value":v}}));
                }
            }
            ui.label(
                RichText::new("Values come from upstream reports.")
                    .small()
                    .color(ui.visuals().hyperlink_color),
            );
        });
        ui.add_space(10.);
        ui.colored_label(
            ui.visuals().hyperlink_color,
            RichText::new("VRM / EBL").strong(),
        );
        if self.dual {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.measurement_view, 0, "View A");
                ui.selectable_value(&mut self.measurement_view, 1, "View B");
            });
        } else {
            self.measurement_view = 0;
        }
        let m = if self.measurement_view == 0 {
            &mut self.measurements
        } else {
            &mut self.other.measurements
        };
        Self::measurement_buttons(ui, m);
        ui.add_space(10.);
        ui.colored_label(
            ui.visuals().hyperlink_color,
            RichText::new("VIEW A DISPLAY").strong(),
        );
        egui::Frame::group(ui.style()).show(ui,|ui|{ui.set_min_width(220.);ui.horizontal(|ui|{ui.selectable_value(&mut self.north,true,"North up");ui.selectable_value(&mut self.north,false,"Head up");});if ui.button("Centre own ship / reset zoom").clicked(){self.reset_view(s);}ui.label("Chart / display zoom");ui.add(egui::Slider::new(&mut self.charts.zoom,0.0..=22.0));ui.checkbox(&mut self.charts.follow,"Follow own ship");ui.label("Echo persistence / seconds");ui.add(egui::Slider::new(&mut self.persistence,1..=20));ui.label("Hide faint echoes / threshold");ui.add(egui::Slider::new(&mut self.threshold,0..=255));if let Some(r)=&self.radar{r.threshold.store(self.threshold,Ordering::Relaxed);r.persistence.store(self.persistence,Ordering::Relaxed);}ui.separator();if ui.button("Add chart underlay…").clicked(){self.lock_maintenance();self.settings=true;self.tab="Charts".into();}if ui.button("Fit loaded chart").clicked(){self.charts.fit();}ui.label("Chart opacity");ui.add(egui::Slider::new(&mut self.charts.opacity,0.1..=1.));ui.label(RichText::new(&self.charts.status).small());ui.separator();ui.checkbox(&mut self.share_marks,"Share new markers with all clients (as Shift-click)");ui.label(RichText::new(if platform::is_android(){"Pinch or two fingers to zoom · drag to pan\nTap an echo to mark\nLong-press a marker for options"}else{"Wheel to zoom · drag to pan\nClick an echo to mark · Shift-click an echo to share\nRight-click a marker for options"}).small().color(ui.visuals().warn_fg_color));});
    }
    fn measurement_buttons(ui: &mut egui::Ui, m: &mut Measurements) {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(m.armed == Some(Placement::Vrm), "Set VRM")
                .clicked()
            {
                m.armed = Some(Placement::Vrm);
            }
            if ui.small_button("Clear VRM").clicked() {
                m.vrm = None;
                if m.armed == Some(Placement::Vrm) {
                    m.armed = None;
                }
            }
        });
        if let Some(v) = m.vrm {
            ui.small(format!("VRM {v:.0} m / {:.3} NM", v / 1852.));
        }
        ui.horizontal(|ui| {
            if ui
                .selectable_label(m.armed == Some(Placement::Ebl), "Set EBL")
                .clicked()
            {
                m.armed = Some(Placement::Ebl);
            }
            if ui.small_button("Clear EBL").clicked() {
                m.ebl = None;
                if m.armed == Some(Placement::Ebl) {
                    m.armed = None;
                }
            }
        });
        if let Some((b, true_ref)) = m.ebl {
            ui.small(format!(
                "EBL {b:.1}° {}",
                if true_ref { "T" } else { "REL" }
            ));
        }
        if m.armed.is_some() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Left-click this view to place · Esc cancels",
            );
            if ui.small_button("Cancel placement").clicked() {
                m.armed = None;
            }
        }
    }
    fn right(&mut self, ui: &mut egui::Ui, s: &State) {
        ui.colored_label(ui.visuals().hyperlink_color, "OWN SHIP");
        if let Some(position) = s.demo_position {
            let draft = self.demo_position.get_or_insert(position);
            ui.collapsing("Demo GPS location", |ui| {
                ui.label("Decimal degrees · demo only");
                ui.horizontal(|ui| {
                    ui.label("Latitude");
                    ui.add(
                        egui::DragValue::new(&mut draft[0])
                            .speed(0.0001)
                            .range(-90.0..=90.0)
                            .max_decimals(6),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Longitude");
                    ui.add(
                        egui::DragValue::new(&mut draft[1])
                            .speed(0.0001)
                            .range(-180.0..=180.0)
                            .max_decimals(6),
                    );
                });
            });
            let [lat, lon] = *draft;
            if ui.button("Apply demo position").clicked() {
                self.send(json!({"kind":"demo_position","latitude":lat,"longitude":lon}));
            }
        } else {
            self.demo_position = None;
        }

        let n = &s.own;
        if let (Some(a), Some(b)) = (n.lat, n.lon) {
            ui.label(format!("{a:.6}°, {b:.6}°"));
        } else {
            ui.label("No position fix");
        }
        ui.colored_label(
            if n.status == "GPS" {
                ui.visuals().hyperlink_color
            } else {
                ui.visuals().warn_fg_color
            },
            format!("{} · {:.0} s", n.status, n.age),
        );
        ui.label(format!("SOG {:.1} kn", n.speed.unwrap_or(0.) / 0.514444));
        if let Some(h) = n.orientation {
            ui.label(format!(
                "{h:.1}° {}",
                if n.estimated_heading {
                    "GPS direction estimate"
                } else {
                    "compass"
                }
            ));
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, "Orientation unavailable");
        }
        ui.add_space(14.);
        ui.colored_label(
            ui.visuals().hyperlink_color,
            format!("CONTACTS · {}", s.contacts.len()),
        );
        egui::ScrollArea::vertical()
            .id_salt("tracks")
            .max_height(180.)
            .show(ui, |ui| {
                for c in &s.contacts {
                    ui.label(format!("{} · {}", c.label, c.status));
                    ui.small(format!("{} · {}", c.association, c.position_source));
                }
            });
        ui.separator();
        ui.colored_label(ui.visuals().hyperlink_color, "GROUNDING ADVISORY");
        ui.label(if s.safety.armed { "ARMED" } else { "OFF" });
        if let Some(d) = s.safety.depth_m {
            ui.label(format!("Depth {d:.1} m"));
        }
        if let Some(d) = s.safety.clearance_m {
            ui.colored_label(
                if d < s.safety.minimum_clearance_m.unwrap_or(0.) {
                    ui.visuals().warn_fg_color
                } else {
                    ui.visuals().hyperlink_color
                },
                format!("Under-keel clearance {d:.1} m"),
            );
        }
        ui.label(&s.safety.depth_status);
        let mut armed = s.safety.armed;
        if ui
            .checkbox(&mut armed, "Grounding advisory enabled")
            .changed()
        {
            self.send(json!({"kind":"safety_arm","enabled":armed}));
        }
        ui.label(format!("Chart: {}", s.safety.chart.status));
        ui.small(&s.safety.chart.detail);
        ui.separator();
        ui.colored_label(ui.visuals().hyperlink_color, "NETWORK OUTPUTS");
        ui.label(format!(
            "CAT-240: {}",
            if s.raw_enabled { "ON" } else { "OFF" }
        ));
        ui.label(format!(
            "JSON metadata: {}",
            if s.metadata_enabled { "ON" } else { "OFF" }
        ));
        ui.label(format!("Skipped without true bearing: {}", s.raw_skipped));
        ui.separator();
        ui.colored_label(ui.visuals().hyperlink_color, "PERFORMANCE");
        ui.label(format!("Frame interval {:.1} ms", self.frame_ms));
        ui.label(RichText::new(self.charts.metrics()).small());
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.error);
            if ui.small_button("Dismiss").clicked() {
                self.error.clear();
            }
        }
    }
    fn radar_quad(&self, rect: Rect, s: &State, a: f64) -> [Pos2; 4] {
        let (points, geographic) = if let (Some(lat), Some(lon)) = (s.own.lat, s.own.lon) {
            let center = world(lat, lon);
            let d = self.range as f64
                / (std::f64::consts::TAU * 6378137. * lat.to_radians().cos().max(0.01));
            (
                [
                    (center.0 - d, center.1 - d),
                    (center.0 + d, center.1 - d),
                    (center.0 + d, center.1 + d),
                    (center.0 - d, center.1 + d),
                ],
                true,
            )
        } else {
            let d = rect.size().length() as f64 / 2.;
            ([(-d, -d), (d, -d), (d, d), (-d, d)], false)
        };
        points.map(|p| {
            if geographic {
                self.charts.screen(rect, p, a)
            } else {
                let (c, s) = (a.to_radians().cos(), a.to_radians().sin());
                rect.center() + Vec2::new((p.0 * c + p.1 * s) as f32, (-p.0 * s + p.1 * c) as f32)
            }
        })
    }
    fn radar_image(&self, ui: &egui::Ui, rect: Rect, s: &State, a: f64) {
        let Some(texture) = &self.texture else { return };
        let points = self.radar_quad(rect, s, a);
        let mut mesh = egui::Mesh::with_texture(texture.id());
        let uv = [
            Pos2::ZERO,
            Pos2::new(1., 0.),
            Pos2::new(1., 1.),
            Pos2::new(0., 1.),
        ];
        for (i, pos) in points.into_iter().enumerate() {
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: uv[i],
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        ui.painter_at(rect).add(egui::Shape::mesh(mesh));
    }
    fn ppi(&mut self, ui: &mut egui::Ui, s: &State) {
        let (response, p) = ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
        let rect = response.rect;
        p.rect_filled(rect, 0., Color32::from_rgb(8, 21, 32));
        if self.fill {
            let lat = s.own.lat.unwrap_or(52.);
            let m = std::f64::consts::TAU * 6378137. * lat.to_radians().cos().max(0.01);
            self.charts.zoom = (m * rect.size().length() as f64
                / (512. * self.range.max(50) as f64))
                .log2()
                .clamp(0., 22.);
            self.fill = false;
        }
        let angle = if self.north {
            0.
        } else {
            s.own.orientation.unwrap_or(0.)
        };
        if self.charts.follow
            && let (Some(a), Some(b)) = (s.own.lat, s.own.lon)
        {
            self.charts.center = world(a, b);
        }
        self.charts.navigate(ui, &response, angle);
        if self.chart_visible {
            let opacity = self.charts.opacity;
            if self.low_visibility {
                self.charts.opacity = opacity * 0.38;
            }
            self.charts.draw(ui, rect, angle);
            self.charts.opacity = opacity;
        } else {
            self.charts.clear_interest(self.charts.view_slot);
        }
        self.radar_image(ui, rect, s, angle);
        let own = if let (Some(a), Some(b)) = (s.own.lat, s.own.lon) {
            self.charts.screen(rect, world(a, b), angle)
        } else {
            rect.center()
        };
        let radius = if let Some(lat) = s.own.lat {
            (self.range as f64
                / (std::f64::consts::TAU * 6378137. * lat.to_radians().cos().max(0.01))
                * 256.
                * 2f64.powf(self.charts.zoom)) as f32
        } else {
            rect.size().length() / 2.
        };
        let sweep = self
            .radar
            .as_ref()
            .and_then(|r| r.sweeps.lock().unwrap().get(&self.selected_radar).copied())
            .filter(|v| s.online && v.fresh(model::now(), s.radar_epoch));
        if let Some(v) = sweep {
            let t = (v.bearing_at(model::now()) - angle).to_radians();
            let length = radius * v.range as f32 / self.range.max(1) as f32;
            let end = own + Vec2::new(t.sin() as f32, -t.cos() as f32) * length;
            p.line_segment(
                [own, end],
                Stroke::new(1.2, Color32::from_rgb(80, 170, 115)),
            );
        }
        if let Some(d) = self.measurements.vrm {
            let r = radius * (d / self.range.max(1) as f64) as f32;
            if r.is_finite() && r < 100000. {
                p.circle_stroke(own, r, Stroke::new(1.3, AMBER));
            }
        }
        if let Some((bearing, true_ref)) = self.measurements.ebl {
            let t = (bearing
                + if true_ref {
                    0.
                } else {
                    s.own.orientation.unwrap_or(0.)
                }
                - angle)
                .to_radians();
            let end = own + Vec2::new(t.sin() as f32, -t.cos() as f32) * radius;
            p.line_segment([own, end], Stroke::new(1.3, AMBER));
        }
        if let Some(kind) = self.measurements.armed {
            p.text(
                rect.center_top() + Vec2::new(0., 35.),
                egui::Align2::CENTER_TOP,
                if kind == Placement::Vrm {
                    "SET VRM · left-click to place"
                } else {
                    "SET EBL · left-click to place"
                },
                egui::FontId::proportional(14.),
                AMBER,
            );
        }
        if (self.rings || self.low_visibility) && radius < 10000. {
            for ring in 1..=4 {
                p.circle_stroke(
                    own,
                    radius * ring as f32 / 4.,
                    Stroke::new(
                        1.0f32,
                        BLUE.linear_multiply(if self.low_visibility { 0.72 } else { 0.3 }),
                    ),
                );
                let distance = self.range as f64 * ring as f64 / 4.;
                let label = if distance < 1852. {
                    format!("{distance:.0} m")
                } else {
                    format!("{:.2} NM", distance / 1852.)
                };
                let pos = own + Vec2::new(0.7071, -0.7071) * radius * ring as f32 / 4.;
                if rect.contains(pos) {
                    let text = p.layout_no_wrap(label, egui::FontId::proportional(12.), BLUE);
                    p.rect_filled(
                        Rect::from_min_size(pos, text.size()).expand(3.),
                        2.,
                        Color32::from_rgb(8, 21, 32),
                    );
                    p.galley(pos, text, BLUE);
                }
            }
        }
        p.circle_filled(own, 3., BLUE);
        if self.low_visibility {
            // Open centre keeps the nearest echoes visible.
            for axis in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
                p.line_segment([own + axis * 7., own + axis * 13.], Stroke::new(1.6, BLUE));
            }
        }
        if (self.rings || self.low_visibility) && radius > 25. && radius < 10000. {
            for bearing in (0..360).step_by(30) {
                let t = (bearing as f64 - angle).to_radians();
                let pos = own
                    + Vec2::new(
                        (t.sin() * (radius + 14.) as f64) as f32,
                        (-t.cos() * (radius + 14.) as f64) as f32,
                    );
                let label = match bearing {
                    0 => "N".into(),
                    90 => "E".into(),
                    180 => "S".into(),
                    270 => "W".into(),
                    v => v.to_string(),
                };
                p.text(
                    pos,
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(12.),
                    BLUE,
                );
            }
        }
        if !s.online || model::now() - s.last_video > 3. {
            p.text(
                rect.center_top() + Vec2::new(0., 60.),
                egui::Align2::CENTER_TOP,
                format!(
                    "{} · video age {:.1}s",
                    if !s.online {
                        "RADAR DISCONNECTED"
                    } else {
                        "RADAR VIDEO STALE"
                    },
                    (model::now() - s.last_video).max(0.)
                ),
                egui::FontId::proportional(14.),
                AMBER,
            );
        }
        let mut targets = vec![];
        for c in &s.contacts {
            let pos = self.charts.screen(rect, world(c.lat, c.lon), angle);
            if !rect.contains(pos) {
                continue;
            }
            let colour = if c.estimated || !matches!(c.status.as_str(), "tracking" | "confirmed") {
                AMBER
            } else {
                Color32::LIGHT_GREEN
            };
            p.rect_stroke(
                Rect::from_center_size(pos, Vec2::splat(13.)),
                0.,
                Stroke::new(1.5, colour),
                egui::StrokeKind::Middle,
            );
            p.text(
                pos + Vec2::new(10., -8.),
                egui::Align2::LEFT_BOTTOM,
                format!(
                    "{} · {}",
                    c.label,
                    if c.radar_id.is_some() && c.ais_id.is_some() {
                        "ARPA + AIS"
                    } else if c.radar_id.is_some() {
                        "ARPA"
                    } else {
                        "AIS"
                    }
                ),
                egui::FontId::proportional(11.),
                colour,
            );
            if let Some(id) = &c.radar_id {
                targets.push((id.clone(), pos));
            }
        }
        if !s.safety.envelope.is_empty() {
            let pts: Vec<_> = s
                .safety
                .envelope
                .iter()
                .map(|(a, b)| self.charts.screen(rect, world(*a, *b), angle))
                .collect();
            p.add(egui::Shape::closed_line(
                pts,
                Stroke::new(
                    1.5,
                    if s.safety.chart.status == "HAZARD" {
                        Color32::LIGHT_RED
                    } else {
                        AMBER
                    },
                ),
            ));
        }
        if s.safety.armed {
            p.text(
                rect.left_bottom() + Vec2::new(10., -12.),
                egui::Align2::LEFT_BOTTOM,
                format!(
                    "{}\nChart depth: {}",
                    s.safety.envelope_status, s.safety.chart.status
                ),
                egui::FontId::proportional(12.),
                AMBER,
            );
        }
        let mut markers = s.markers.clone();
        markers.extend(
            self.locals
                .iter()
                .filter(|m| m.radar_id == self.selected_radar)
                .cloned(),
        );
        let mut chosen = None;
        let mut closest = 20.;
        for mut m in markers {
            let mut lost = false;
            if let Some(a) = s.acquisitions.get(&m.id) {
                m.track = a.track.clone();
            }
            if let Some(id) = &m.track {
                if let Some(t) = s.tracks.get(id) {
                    lost = model::now() - t["received_time"].as_f64().unwrap_or(0.) > 15.;
                    if !lost && let Some((a, b)) = track_position(t, s) {
                        m.lat = a;
                        m.lon = b;
                    }
                } else {
                    lost = true;
                }
            }
            let pos = self.charts.screen(rect, world(m.lat, m.lon), angle);
            if !rect.contains(pos) {
                continue;
            }
            p.circle_stroke(
                pos,
                8.,
                Stroke::new(2.0f32, if m.shared || lost { AMBER } else { BLUE }),
            );
            p.text(
                pos + Vec2::new(10., 8.),
                egui::Align2::LEFT_TOP,
                format!(
                    "{} · {}{}",
                    m.label,
                    m.classification,
                    if lost {
                        " / LOST".to_owned()
                    } else if let Some(a) = s.acquisitions.get(&m.id) {
                        format!(" / {}", a.status)
                    } else if m.track.is_some() {
                        " / TRACKING".into()
                    } else {
                        " / FIXED".into()
                    }
                ),
                egui::FontId::proportional(11.),
                BLUE,
            );
            if self.selected.as_ref() == Some(&m.id) {
                p.circle_stroke(pos, 12., Stroke::new(1.5, Color32::WHITE));
            }
            if let Some(pointer) = ui.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos())) {
                let distance = pointer.distance(pos);
                if distance < closest && rect.contains(pointer) {
                    closest = distance;
                    chosen = Some(m);
                }
            }
        }
        if response.secondary_clicked() {
            self.measurements.armed = None;
            self.measurements.menu = chosen.clone();
            if let Some(m) = &chosen {
                self.selected = Some(m.id.clone());
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.measurements.armed = None;
        }
        if response.clicked() {
            if let Some(kind) = self.measurements.armed.take() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let offset = pos - own;
                    let (distance, bearing, true_ref) = if let (Some(lat), Some(lon)) =
                        (s.own.lat, s.own.lon)
                    {
                        let (x, y) = self.charts.point(rect, pos, angle);
                        let (a, b) = latlon(x, y);
                        let (d, t) = crate::nav::bearing(lat, lon, a, b);
                        (d, t, true)
                    } else {
                        (
                            offset.length() as f64 / radius.max(0.001) as f64 * self.range as f64,
                            (offset.x.atan2(-offset.y).to_degrees() as f64 + angle)
                                .rem_euclid(360.),
                            s.own.orientation.is_some(),
                        )
                    };
                    match kind {
                        Placement::Vrm => self.measurements.vrm = Some(distance),
                        Placement::Ebl if distance > 0.01 => {
                            self.measurements.ebl = Some((bearing, true_ref))
                        }
                        Placement::Ebl => {
                            self.error = "Choose an EBL point away from own ship".into()
                        }
                    }
                }
            } else if let Some(m) = &chosen {
                self.selected = Some(m.id.clone());
            } else if s.online && model::now() - s.last_video <= 3. {
                let echo = response.interact_pointer_pos().and_then(|pos| {
                    self.echoes.get(&self.selected_radar).and_then(|mask| {
                        mask.hit(
                            self.radar_quad(rect, s, angle),
                            pos,
                            self.range,
                            s.radar_epoch,
                            model::now(),
                        )
                    })
                });
                if let Some(pos) = echo {
                    if s.own.lat.is_some() && s.own.orientation.is_some() {
                        let (x, y) = self.charts.point(rect, pos, angle);
                        let (a, b) = latlon(x, y);
                        let target = targets
                            .iter()
                            .filter(|(_, p)| p.distance(pos) < 18.)
                            .min_by(|a, b| a.1.distance(pos).total_cmp(&b.1.distance(pos)));
                        let shared = self.share_marks || ui.input(|i| i.modifiers.shift);
                        let marker = Marker {
                            radar_id: self.selected_radar.clone(),
                            id: format!("m{:x}", rand::random::<u64>()),
                            lat: a,
                            lon: b,
                            label: format!("Mark {}", self.locals.len() + s.markers.len() + 1),
                            classification: "unknown".into(),
                            shared,
                            track: target.map(|t| t.0.clone()),
                        };
                        self.selected = Some(marker.id.clone());
                        if marker.track.is_none() {
                            self.send(json!({"kind":"acquire","marker_id":marker.id,"antenna_id":marker.radar_id,"latitude":marker.lat,"longitude":marker.lon}));
                        }
                        if shared {
                            self.send(json!({"kind":"marker","marker":marker}));
                        } else {
                            self.locals.push(marker);
                        }
                    } else {
                        self.error =
                            "Geographic echo markers require own position and orientation".into();
                    }
                }
            }
        }
        response.context_menu(|ui| {
            if let Some(mut m) = self.measurements.menu.clone() {
                ui.label(&m.label);
                if ui.button("Share with all clients").clicked() {
                    m.shared = true;
                    self.locals.retain(|x| x.id != m.id);
                    self.send(json!({"kind":"marker","antenna_id":m.radar_id,"marker":m}));
                    ui.close();
                }
                if ui.button("Acquire ARPA track").clicked() {
                    self.send(json!({"kind":"acquire","marker_id":m.id,"antenna_id":m.radar_id,"latitude":m.lat,"longitude":m.lon}));
                    ui.close();
                }
                ui.menu_button("Attach to reported ARPA track",|ui|{ui.label("Confirm target identity before attaching");for(id,track)in &s.tracks{if model::now()-track["received_time"].as_f64().unwrap_or(0.)>5.{continue;}if let Some((lat,lon))=model::track_position(track,&s.own){let d=crate::nav::bearing(m.lat,m.lon,lat,lon).0;if ui.button(format!("Track {id} · {d:.0} m from mark")).clicked(){self.send(json!({"kind":"marker_bind","antenna_id":m.radar_id,"marker_id":m.id,"track_id":id}));ui.close();}}}});
                ui.menu_button("Mark as", |ui| {
                    for label in [
                        "unknown", "vessel", "buoy", "hostile", "friendly", "land", "bird", "drone",
                    ] {
                        if ui.button(label).clicked() {
                            m.classification = label.into();
                            if m.shared {
                                self.send(json!({"kind":"marker","antenna_id":m.radar_id,"marker":m}));
                            } else if let Some(old) = self.locals.iter_mut().find(|x| x.id == m.id)
                            {
                                *old = m.clone();
                            }
                            ui.close();
                        }
                    }
                });
            } else {
                ui.label("Right-click (touch: long-press) a marker for options.");
            }
        });
        p.text(
            rect.left_top() + Vec2::splat(10.),
            egui::Align2::LEFT_TOP,
            format!(
                "RANGE {} m · RPM {}\nVIEW Z {:.2} · {}",
                self.range,
                sweep
                    .and_then(|v| v.rpm)
                    .map(|v| format!("~{v:.1} (video)"))
                    .unwrap_or_else(|| "—".into()),
                self.charts.zoom,
                if self.north { "NORTH UP" } else { "HEAD UP" }
            ),
            egui::FontId::proportional(12.),
            BLUE,
        );
        if model::now() - s.last_video > 5. {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "NO FRESH RADAR VIDEO",
                egui::FontId::proportional(17.),
                AMBER,
            );
        }
        if s.own.status != "GPS" {
            p.text(
                rect.left_top() + Vec2::new(10., 62.),
                egui::Align2::LEFT_TOP,
                format!("{} · last GPS {:.0} s", s.own.status, s.own.age),
                egui::FontId::proportional(13.),
                AMBER,
            );
        }
    }
    fn sensor_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Sensors / serial expansion units");
        ui.label("Each SEU channel has its own source ID, role, port and freshness timeout. Lower priority numbers win; fresh backup sources take over automatically.");
        if self.can_configure() {
            if ui.button("Add sensor / SEU channel").clicked() && self.config.inputs.len() < 32 {
                self.config.inputs.push(Default::default());
            }
            let mut remove = None;
            for (index, input) in self.config.inputs.iter_mut().enumerate() {
                ui.push_id(input.id.clone(), |ui| {
                    egui::CollapsingHeader::new(format!("{} · {}", input.name, input.id)).show(
                        ui,
                        |ui| {
                            ui.checkbox(&mut input.enabled, "Enabled");
                            ui.horizontal(|ui| {
                                ui.label("Name");
                                ui.text_edit_singleline(&mut input.name);
                            });
                            egui::ComboBox::from_id_salt("transport")
                                .selected_text(format!("{:?}", input.transport))
                                .show_ui(ui, |ui| {
                                    use crate::sensors::Transport::*;
                                    for v in [Serial, TcpClient, TcpListen, Udp] {
                                        ui.selectable_value(
                                            &mut input.transport,
                                            v,
                                            format!("{v:?}"),
                                        );
                                    }
                                });
                            egui::ComboBox::from_id_salt("role")
                                .selected_text(format!("{:?}", input.role))
                                .show_ui(ui, |ui| {
                                    use crate::sensors::Role::*;
                                    for v in [Mixed, Navigation, Compass, Depth, Ais, Auxiliary] {
                                        ui.selectable_value(&mut input.role, v, format!("{v:?}"));
                                    }
                                });
                            if input.transport == crate::sensors::Transport::Serial {
                                ui.horizontal(|ui| {
                                    ui.label("COM port");
                                    ui.text_edit_singleline(&mut input.serial_port);
                                    ui.add(egui::DragValue::new(&mut input.baud).prefix("baud "));
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label("Host / bind address");
                                    ui.text_edit_singleline(&mut input.address);
                                    ui.add(
                                        egui::DragValue::new(&mut input.port)
                                            .range(1024..=65535)
                                            .prefix("port "),
                                    );
                                });
                            }
                            ui.horizontal(|ui| {
                                ui.label("SEU unit");
                                ui.text_edit_singleline(&mut input.seu_unit);
                            });
                            ui.horizontal(|ui| {
                                ui.label("SEU channel");
                                ui.text_edit_singleline(&mut input.seu_channel);
                            });
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut input.priority).prefix("Priority "),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut input.timeout_s)
                                        .range(1.0..=300.)
                                        .prefix("Freshness s "),
                                );
                            });
                            ui.checkbox(
                                &mut input.required,
                                "Alert when this required input is unavailable",
                            );
                            if ui.button("Remove input").clicked() {
                                remove = Some(index);
                            }
                        },
                    );
                });
            }
            if let Some(i) = remove {
                self.config.inputs.remove(i);
            }
            ui.label("Save & apply below. TCP/UDP channels carry checksum-protected NMEA 0183 / AIS sentences, one channel per endpoint. See SEU_PROTOCOL.md.");
        }
        ui.separator();
        let s = self.state();
        for sensor in &s.sensors {
            ui.label(format!(
                "{} · {} · age {} · {} valid / {} invalid",
                sensor.name,
                sensor.health,
                sensor
                    .age_s
                    .map(|v| format!("{v:.1}s"))
                    .unwrap_or_else(|| "—".into()),
                sensor.valid_lines,
                sensor.invalid_lines
            ));
            if !sensor.last_error.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, &sensor.last_error);
            }
        }
        for (key, v) in &s.measurements {
            if !key.contains("::") {
                ui.small(format!("{key}: {:.2} {} · {}", v.value, v.unit, v.source));
            }
        }
    }
    fn grounding_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Anti-grounding advisory");
        ui.label("Depth alarms and ENC look-ahead are advisory. Configure actual vessel geometry and sensor reference before arming. Unknown chart coverage or stale sensors are never shown as clear.");
        if self.can_configure() {
            let c = &mut self.config.safety;
            ui.checkbox(&mut c.enabled, "Arm grounding advisory");
            optional_number(ui, "Vessel draft (m)", &mut c.draft_m, 1.);
            number(
                ui,
                "Minimum under-keel clearance m",
                &mut c.clearance_m,
                0.0..=20.,
            );
            ui.checkbox(
                &mut c.use_dpt_offset,
                "Use signed DPT offset supplied by depth instrument",
            );
            optional_number(
                ui,
                "Transducer below waterline (m), for DBT / zero-offset DPT",
                &mut c.transducer_below_waterline_m,
                0.,
            );
            ui.separator();
            ui.checkbox(&mut c.look_ahead, "ENC corridor look-ahead");
            ui.label("S-57 .000 ENC path (independent of display underlay)");
            ui.text_edit_singleline(&mut c.enc_path);
            ui.heading("Vessel geometry / CCRP");
            optional_number(ui, "Vessel beam (m)", &mut c.beam_m, 3.);
            number(ui, "Vessel length (m)", &mut c.length_m, 0.1..=500.);
            number(
                ui,
                "Turn radius allowance (m)",
                &mut c.turn_radius_m,
                0.0..=5000.,
            );
            number(
                ui,
                "Maximum expected vessel speed (kn)",
                &mut c.max_speed_kn,
                0.1..=150.,
            );
            number(
                ui,
                "CCRP distance forward from stern (m)",
                &mut c.ccrp_from_stern_m,
                0.0..=c.length_m,
            );
            number(
                ui,
                "GPS antenna forward of CCRP (m; aft negative)",
                &mut c.gps_forward_of_ccrp_m,
                -500.0..=500.,
            );
            number(
                ui,
                "GPS antenna starboard of CCRP (m; port negative)",
                &mut c.gps_starboard_of_ccrp_m,
                -100.0..=100.,
            );
            ui.label("Envelope speed reading (blank = GPS; speed.water_mps or source-id::speed.water_mps)");
            ui.text_edit_singleline(&mut c.envelope_speed_property);
            ui.label("Reach includes bow + speed × time. Front width grows with turn radius and speed. Advisory geometry, not a predicted turning circle. Chart assessment uses measured GPS ground motion.");
            optional_number(
                ui,
                "Water level above ENC vertical datum (m)",
                &mut c.water_level_m,
                0.,
            );
            ui.checkbox(
                &mut c.datum_confirmed,
                "I have checked ENC datum and water-level reference",
            );
            number(
                ui,
                "Corridor side margin m",
                &mut c.corridor_margin_m,
                0.0..=500.,
            );
            number(ui, "Look-ahead seconds", &mut c.horizon_s, 5.0..=600.);
            number(
                ui,
                "Squat / extra draft allowance m",
                &mut c.squat_margin_m,
                0.0..=10.,
            );
        }
        let s = self.state();
        ui.separator();
        ui.label(format!(
            "Depth: {} · Chart: {}",
            s.safety.depth_status, s.safety.chart.status
        ));
        ui.label(&s.safety.chart.detail);
    }
    fn alert_review(&mut self, ui: &mut egui::Ui) {
        ui.heading("Alerts");
        ui.checkbox(
            &mut self.config.alerts_sound,
            "Play a system sound for new unacknowledged alerts",
        );
        ui.label("Acknowledge silences the event; the alert remains active until its condition recovers. A new occurrence requires acknowledgement again.");
        if ui.button("Acknowledge all active alerts").clicked() {
            self.send(json!({"kind":"alert_ack_all"}));
        }
        let s = self.state();
        for a in &s.alerts {
            ui.group(|ui| {
                ui.colored_label(
                    if a.active {
                        ui.visuals().warn_fg_color
                    } else {
                        ui.visuals().hyperlink_color
                    },
                    format!(
                        "{:?} · {} · {}",
                        a.severity,
                        a.title,
                        if a.active { "ACTIVE" } else { "CLEARED" }
                    ),
                );
                ui.label(&a.detail);
                ui.small(format!("{} · {} occurrence(s)", a.source, a.occurrences));
                if a.acknowledged {
                    ui.label("Acknowledged");
                } else if ui.button("Acknowledge").clicked() {
                    self.send(json!({"kind":"alert_ack","id":a.id}));
                }
            });
        }
    }
    fn alert_settings(&mut self, ui: &mut egui::Ui) {
        if self.can_configure() {
            ui.separator();
            ui.heading("Sensor threshold rules");
            if ui.button("Add alert rule").clicked() && self.config.alert_rules.len() < 64 {
                self.config.alert_rules.push(Default::default());
            }
            let mut remove = None;
            for (i, r) in self.config.alert_rules.iter_mut().enumerate() {
                ui.push_id(r.id.clone(), |ui| {
                    egui::CollapsingHeader::new(&r.name).show(ui, |ui| {
                        ui.checkbox(&mut r.enabled, "Enabled");
                        ui.text_edit_singleline(&mut r.name);
                        ui.label("Source ID (blank = selected freshest priority source)");
                        ui.text_edit_singleline(&mut r.source_id);
                        ui.label(
                            "Property, e.g. voltage.volts, temperature.water_c, depth.transducer_m",
                        );
                        ui.text_edit_singleline(&mut r.property);
                        ui.horizontal(|ui| {
                            ui.selectable_value(
                                &mut r.comparison,
                                crate::systems::Comparison::Below,
                                "Below",
                            );
                            ui.selectable_value(
                                &mut r.comparison,
                                crate::systems::Comparison::Above,
                                "Above",
                            );
                            ui.add(egui::DragValue::new(&mut r.limit));
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut r.hysteresis)
                                    .range(0.0..=1e6)
                                    .prefix("Hysteresis "),
                            );
                            ui.add(
                                egui::DragValue::new(&mut r.delay_s)
                                    .range(0.0..=3600.)
                                    .prefix("Delay s "),
                            );
                        });
                        ui.horizontal(|ui| {
                            for v in [
                                crate::systems::Severity::Information,
                                crate::systems::Severity::Warning,
                                crate::systems::Severity::Critical,
                            ] {
                                ui.selectable_value(&mut r.severity, v, format!("{v:?}"));
                            }
                        });
                        if ui.button("Remove rule").clicked() {
                            remove = Some(i);
                        }
                    })
                });
            }
            if let Some(i) = remove {
                self.config.alert_rules.remove(i);
            }
        }
    }
    fn contact_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("AIS / ARPA association");
        ui.label("Associated vessels use one symbol. Ambiguous matches stay separate. Operator links are explicit overrides; confirm the vessel identity before linking.");
        if self.can_configure() && !self.operations_open {
            let c = &mut self.config.fusion;
            ui.checkbox(&mut c.enabled, "Automatic association");
            number(ui, "Position gate m", &mut c.distance_m, 10.0..=1000.);
            number(
                ui,
                "Speed difference m/s",
                &mut c.speed_delta_mps,
                0.1..=20.,
            );
            number(
                ui,
                "Course difference °",
                &mut c.course_delta_deg,
                1.0..=90.,
            );
            number(ui, "Confirmation s", &mut c.confirmation_s, 1.0..=60.);
        }
        let s = self.state().view(&self.control_radar);
        ui.label(format!("Antenna: {} ({})", s.radar, s.radar_id));
        egui::ComboBox::from_id_salt("linkradar")
            .selected_text(if self.link_radar.is_empty() {
                "Select ARPA"
            } else {
                &self.link_radar
            })
            .show_ui(ui, |ui| {
                for id in s.tracks.keys() {
                    ui.selectable_value(&mut self.link_radar, id.clone(), id);
                }
            });
        egui::ComboBox::from_id_salt("linkais")
            .selected_text(if self.link_ais.is_empty() {
                "Select AIS"
            } else {
                &self.link_ais
            })
            .show_ui(ui, |ui| {
                let mut seen = std::collections::BTreeSet::new();
                for c in &s.contacts {
                    if let Some(id) = &c.ais_id {
                        if seen.insert(id.clone()) {
                            ui.selectable_value(
                                &mut self.link_ais,
                                id.clone(),
                                format!("{} · {}", c.label, id),
                            );
                        }
                    }
                }
            });
        ui.horizontal_wrapped(|ui|{
            if ui.button("Link selected pair").clicked(){self.send(json!({"kind":"fusion_link","antenna_id":self.control_radar,"radar_id":self.link_radar,"ais_id":self.link_ais}));}
            if ui.button("Split / block pair").clicked(){self.send(json!({"kind":"fusion_split","antenna_id":self.control_radar,"radar_id":self.link_radar,"ais_id":self.link_ais}));}
            if ui.button("Restore auto for ARPA").clicked(){self.send(json!({"kind":"fusion_reset","antenna_id":self.control_radar,"radar_id":self.link_radar}));}
        });
        for c in &s.contacts {
            ui.label(format!(
                "{} · {} · {} · {}",
                c.label, c.association, c.status, c.position_source
            ));
        }
    }
    fn validation_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Sensor admission / data quality");
        ui.label("Failed readings are excluded from navigation, tracks and calculations. They remain in Logs / Failed checks. Rejections do not refresh the last accepted fix or measurement. Rules apply on the Master to every client.");
        if !self.can_configure() {
            ui.label("Configure admission parameters on the Master.");
            return;
        }
        let c = &mut self.config.quality;
        ui.checkbox(
            &mut c.enabled,
            "Apply configurable plausibility / integrity rules",
        );
        number(
            ui,
            "Maximum reported speed kn",
            &mut c.max_speed_kn,
            1.0..=1000.,
        );
        number(
            ui,
            "Maximum position-derived speed kn",
            &mut c.max_position_speed_kn,
            1.0..=1000.,
        );
        number(
            ui,
            "GPS / target position noise allowance m",
            &mut c.position_slack_m,
            0.0..=10000.,
        );
        number(
            ui,
            "Maximum source timestamp age s",
            &mut c.max_age_s,
            1.0..=3600.,
        );
        number(
            ui,
            "Future timestamp tolerance s",
            &mut c.future_tolerance_s,
            0.0..=60.,
        );
        ui.label("Checksums, finite numbers, physical coordinate bounds and timestamp checks remain mandatory. A failed check indicates unreliable data; it does not establish jamming.");
        ui.separator();
        if ui
            .button("Add range / plausibility / integrity rule")
            .clicked()
            && c.rules.len() < 128
        {
            c.rules.push(crate::quality::RangeRule {
                enabled: true,
                ..Default::default()
            });
        }
        let mut remove = None;
        for (i, r) in c.rules.iter_mut().enumerate() {
            ui.push_id(r.id.clone(),|ui|egui::CollapsingHeader::new(format!("{} · {}",r.source,r.property)).show(ui,|ui|{
            ui.checkbox(&mut r.enabled,"Enabled");ui.label("Source ID (* = all). Use IDs from Sensors / Heartbeat.");ui.text_edit_singleline(&mut r.source);
            ui.label("Sensor reading / units");let old=r.property.clone();
            egui::ComboBox::from_id_salt("property").selected_text(&r.property).show_ui(ui,|ui|{for key in crate::quality::PROPERTIES{ui.selectable_value(&mut r.property,(*key).into(),*key);}});
            if old!=r.property{r.minimum=None;r.maximum=None;}
            if r.property=="position"{ui.label("For geographic bounds choose latitude.degrees or longitude.degrees. Position pair uses rate/disagreement.");}
            optional_number(ui,"Minimum (scalar property units)",&mut r.minimum,0.);
            optional_number(ui,"Maximum (scalar property units)",&mut r.maximum,100.);
            optional_number(ui,"Maximum change per second (position: m/s; speed: kn/s; heading: °/s)",&mut r.max_rate,10.);
            optional_number(ui,"Reject unchanged values after seconds (off for stationary-capable sensors)",&mut r.frozen_after_s,30.);
            ui.label("Trusted reference source ID (leave blank without a disagreement check)");ui.text_edit_singleline(&mut r.reference);
            optional_number(ui,"Maximum disagreement (position: metres; otherwise property units)",&mut r.disagreement,10.);
            ui.label("A configured disagreement check rejects data while its trusted reference is unavailable. Configure one trusted reference first, rather than two mutually dependent sources.");
            if ui.button("Remove check").clicked(){remove=Some(i);}
        }));
        }
        if let Some(i) = remove {
            c.rules.remove(i);
        }
    }
    fn logs_view(&mut self, ui: &mut egui::Ui) {
        if !self.unlocked || self.section != SettingsRole::Maintainer {
            return;
        }
        if self.mode == 2 {
            if let Some(result) = self.diag_result.as_ref().and_then(|r| r.try_recv().ok()) {
                self.diag_result = None;
                match result {
                    Ok(d) => {
                        self.diag_cache = Some(d);
                        self.diag_error.clear();
                    }
                    Err(e) => {
                        self.diag_cache = None;
                        self.diag_error = e;
                    }
                }
            }
            if self.diag_result.is_none()
                && self
                    .diag_at
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(3))
            {
                let c = self.shared.config.lock().unwrap().clone();
                let password = self.maintenance_secret.clone();
                let (tx, rx) = crossbeam_channel::bounded(1);
                self.diag_result = Some(rx);
                self.diag_at = Some(Instant::now());
                self.runtime.spawn(async move {
                    let result = async {
                        let http = reqwest::Client::builder()
                            .redirect(reqwest::redirect::Policy::none())
                            .timeout(Duration::from_secs(5))
                            .build()?;
                        Ok::<Diagnostics, reqwest::Error>(
                            http.get(format!(
                                "{}/api/diagnostics",
                                c.server_url.trim_end_matches('/')
                            ))
                            .bearer_auth(c.key)
                            .header("x-dng-password", password)
                            .send()
                            .await?
                            .error_for_status()?
                            .json()
                            .await?,
                        )
                    }
                    .await
                    .map_err(|e| e.to_string());
                    let _ = tx.send(result);
                });
            }
        } else if self
            .diag_at
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.diag_cache = Some(crate::diagnostics::snapshot(&self.shared));
            self.diag_at = Some(Instant::now());
        }
        ui.horizontal_wrapped(|ui| {
            for page in LogPage::ALL {
                ui.selectable_value(&mut self.log_page, page, page.label());
            }
        });
        ui.separator();
        if self.log_page == LogPage::Application {
            if self.mode == 2 {
                ui.horizontal(|ui| {
                    ui.label("Source");
                    ui.selectable_value(&mut self.server_logs, true, "Server");
                    ui.selectable_value(&mut self.server_logs, false, "This display");
                });
            }
            let local;
            let channels = if self.mode == 2 && !self.server_logs {
                local = crate::diagnostics::channels(&self.shared);
                Some(&local)
            } else {
                self.diag_cache.as_ref().map(|d| &d.channels)
            };
            if let Some(channels) = channels {
                if !channels.contains_key(&self.log_tab) {
                    self.log_tab = channels.keys().next().cloned().unwrap_or_default();
                }
                if channels.is_empty() {
                    ui.label("No application entries yet.");
                    return;
                }
                egui::ComboBox::from_label("Application channel")
                    .selected_text(&self.log_tab)
                    .show_ui(ui, |ui| {
                        for name in channels.keys() {
                            ui.selectable_value(&mut self.log_tab, name.clone(), name);
                        }
                    });
                if let Some(lines) = channels.get(&self.log_tab) {
                    for line in lines {
                        ui.monospace(line);
                    }
                }
            } else {
                ui.label(if self.diag_error.is_empty() {
                    "Waiting for server logs…"
                } else {
                    &self.diag_error
                });
            }
            return;
        }
        let Some(s) = &self.diag_cache else {
            ui.label(if self.diag_error.is_empty() {
                "Waiting for server diagnostics…"
            } else {
                &self.diag_error
            });
            return;
        };
        ui.label(format!(
            "Rejected transactions: {} · rejected values are excluded from the operational state",
            s.quality.rejected_total
        ));
        if self.log_page == LogPage::Heartbeat {
            for h in &s.quality.heartbeats {
                ui.group(|ui| {
                    ui.colored_label(
                        if h.health == "Receiving accepted data" {
                            ui.visuals().hyperlink_color
                        } else {
                            ui.visuals().warn_fg_color
                        },
                        format!("{} · {}", h.source, h.health),
                    );
                    ui.label(format!(
                        "Last heartbeat {:.1}s · ~{:.1} messages/s over 10s",
                        (model::now() - h.last_received).max(0.),
                        h.rate_hz
                    ));
                    ui.label(format!(
                        "Received {} · accepted transactions {} · rejected {}",
                        h.received, h.accepted, h.rejected
                    ));
                    ui.label(if h.last_accepted > 0. {
                        format!(
                            "Last accepted {:.1}s ago",
                            (model::now() - h.last_accepted).max(0.)
                        )
                    } else {
                        "No accepted reading".into()
                    });
                    if !h.last_reason.is_empty() {
                        ui.small(format!("Last rejection: {}", h.last_reason));
                    }
                });
            }
        } else {
            let mut count = 0;
            for e in s.quality.events.iter().filter(|e| {
                if self.log_page == LogPage::Failed {
                    !e.passed
                } else {
                    e.category == self.log_page.label()
                }
            }) {
                count += 1;
                ui.group(|ui| {
                    ui.colored_label(
                        if e.passed {
                            ui.visuals().hyperlink_color
                        } else {
                            ui.visuals().warn_fg_color
                        },
                        format!(
                            "{} · {} · {}",
                            if e.passed {
                                "PASSED"
                            } else {
                                "DID NOT PASS VALIDATION"
                            },
                            e.category,
                            e.source
                        ),
                    );
                    let stamp = chrono::DateTime::from_timestamp_millis((e.time * 1000.) as i64)
                        .map(|t| t.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string())
                        .unwrap_or_default();
                    ui.small(if e.property.is_empty() {
                        stamp
                    } else {
                        format!("{} · {} = {} {}", stamp, e.property, e.value, e.unit)
                    });
                    ui.label(&e.reason);
                    if !e.raw.is_empty() {
                        ui.monospace(&e.raw);
                    }
                });
            }
            if count == 0 {
                ui.label("No recorded entries for this category.");
            }
            ui.small("Bounded session log: recent failures are retained separately from recent pass summaries. Rejected data is diagnostic only.");
        }
    }
    fn can_configure(&self) -> bool {
        self.unlocked
            && self.section == SettingsRole::Maintainer
            && (self.mode == 1 || self.remote_edit)
    }
    fn load_remote_config(&mut self) {
        if self.remote_result.is_some() {
            return;
        }
        let c = self.shared.config.lock().unwrap().clone();
        let credential = self.maintenance_secret.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.remote_result = Some(rx);
        self.runtime.spawn(async move {
            let result = async {
                let http = reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(7))
                    .build()
                    .map_err(|e| e.to_string())?;
                http.get(format!("{}/api/config", c.server_url.trim_end_matches('/')))
                    .bearer_auth(&c.key)
                    .header("x-dng-password", credential)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?
                    .error_for_status()
                    .map_err(|e| e.to_string())?
                    .json::<Config>()
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = tx.send(result);
        });
    }
    fn save_settings(&mut self) {
        if !self.can_configure() {
            return;
        }
        match self.config.validate() {
            Ok(()) => self.send(json!({"kind":"config","config":self.config})),
            Err(e) => self.error = e.to_string(),
        }
    }
    fn lock_maintenance(&mut self) {
        self.unlocked = false;
        self.remote_edit = false;
        self.maintenance_secret.clear();
        self.password.clear();
        self.remote_result = None;
        self.diag_cache = None;
        self.diag_result = None;
        self.diag_at = None;
        self.diag_error.clear();
        self.log_tab.clear();
        self.log_page = LogPage::Application;
        self.error.clear();
        self.config = self.shared.config.lock().unwrap().clone();
        self.section = SettingsRole::Operator;
        self.tab = "Charts".into();
    }
    fn unlock_maintenance(&mut self) {
        if !crate::backend::maintenance_password_matches(&self.password) {
            self.password.clear();
            self.error = "Incorrect maintenance password".into();
            return;
        }
        self.unlocked = true;
        self.maintenance_secret = std::mem::take(&mut self.password);
        self.error.clear();
        self.config = self.shared.config.lock().unwrap().clone();
        if self.mode == 2 {
            self.load_remote_config();
        }
    }
    /// Reserves empty strips at the screen edges so no control sits under the
    /// status bar, camera cutout, gesture area or rounded corners.
    fn keep_clear_of_system_bars(&self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point();
        let sys = platform::system_insets_px().map(|v| v / ppp);
        let (top, bottom, left, right) = (
            sys[0] + self.edge[0],
            sys[1] + self.edge[1],
            sys[2] + self.edge[1],
            sys[3] + self.edge[1],
        );
        let none = egui::Frame::NONE;
        if top > 0. {
            egui::TopBottomPanel::top("safe_top")
                .exact_height(top)
                .frame(none)
                .show_separator_line(false)
                .show(ctx, |_| {});
        }
        if bottom > 0. {
            egui::TopBottomPanel::bottom("safe_bottom")
                .exact_height(bottom)
                .frame(none)
                .show_separator_line(false)
                .show(ctx, |_| {});
        }
        if left > 0. {
            egui::SidePanel::left("safe_left")
                .exact_width(left)
                .frame(none)
                .show_separator_line(false)
                .show(ctx, |_| {});
        }
        if right > 0. {
            egui::SidePanel::right("safe_right")
                .exact_width(right)
                .frame(none)
                .show_separator_line(false)
                .show(ctx, |_| {});
        }
    }
    fn device_role_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("This device runs as");
        let was_server = platform::server_requested(&model::dir());
        let mut server = was_server;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut server, false, "Display only");
            ui.selectable_value(&mut server, true, "Server + display");
        });
        ui.small("Display only: a client of a DNG server elsewhere. Server + display: this phone runs Mayara and the DNG server for itself; nothing else can connect to it.");
        if server != was_server {
            if server && platform::has_bundled_mayara() {
                self.config.managed = true;
            }
            self.error = match platform::set_server_requested(&model::dir(), server)
                .map_err(|e| e.to_string())
                .and_then(|()| self.config.save().map_err(|e| e.to_string()))
            {
                Ok(()) => String::new(),
                Err(e) => format!("Could not save the role: {e}"),
            };
        }
        ui.small("Close the app completely and open it again to apply a change.");
        if server && !platform::has_bundled_mayara() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "This APK has no Mayara server inside, so the server role will start without a radar. Rebuild with Mayara included (see ANDROID.md).",
            );
        }
        if server {
            ui.small("The server only listens on this device itself (127.0.0.1). Keep the screen on and the app open: Android stops background apps.");
        }
        ui.separator();
    }
    fn display_settings(&mut self, ui: &mut egui::Ui) {
        if platform::is_android() {
            self.device_role_settings(ui);
        }
        ui.heading("Screen edges");
        ui.label("If buttons at the top or sides cannot be pressed, add space here. Applied on top of what the device reports.");
        let before = self.edge;
        ui.label("Top");
        ui.horizontal_wrapped(|ui| {
            for v in EDGE_CHOICES {
                ui.selectable_value(&mut self.edge[0], v, format!("{v:.0}"));
            }
        });
        ui.label("Other sides");
        ui.horizontal_wrapped(|ui| {
            for v in EDGE_CHOICES {
                ui.selectable_value(&mut self.edge[1], v, format!("{v:.0}"));
            }
        });
        if self.edge != before {
            let _ = std::fs::create_dir_all(model::dir());
            let _ = std::fs::write(edge_file(), format!("{} {}", self.edge[0], self.edge[1]));
        }
        ui.separator();
        ui.heading("Interface size");
        ui.label("Scales text and buttons on this device only; remembered when you reopen the app.");
        let mut picked = self.ui_scale;
        ui.horizontal_wrapped(|ui| {
            for (v, name) in UI_SIZES {
                ui.selectable_value(&mut picked, v, name);
            }
        });
        if (picked - self.ui_scale).abs() > f32::EPSILON {
            self.ui_scale = picked;
            ui.ctx().set_zoom_factor(picked);
            let saved = std::fs::create_dir_all(model::dir())
                .and_then(|_| std::fs::write(ui_scale_file(), picked.to_string()));
            self.error = match saved {
                Ok(()) => String::new(),
                Err(e) => format!("Could not remember interface size: {e}"),
            };
        }
        if ui.ctx().content_rect().width() < COMPACT_WIDTH {
            ui.small("Narrow screen: Radar, Controls and Contacts are separate pages, chosen at the top.");
        }
    }
    fn appearance(&mut self, ui: &mut egui::Ui) {
        ui.heading("Display theme");
        ui.label("Applies to this display and is remembered when you reopen it.");
        let mut picked = self.theme;
        ui.horizontal_wrapped(|ui| {
            for theme in Theme::ALL {
                ui.selectable_value(&mut picked, theme, theme.name());
            }
        });
        if picked != self.theme && self.unlocked {
            match picked.save(&model::dir()) {
                Ok(()) => {
                    self.theme = picked;
                    self.theme.install(ui.ctx());
                    self.error.clear();
                }
                Err(e) => self.error = format!("Could not save theme: {e}"),
            }
        }
        ui.small(
            "Chart colours, radar echoes and navigation symbols keep their operational colours.",
        );
    }
    fn connection_setup(&mut self, ui: &mut egui::Ui) {
        if self.mode == 2 && !self.remote_edit {
            ui.heading("This client");
            ui.label("Server URL");
            ui.text_edit_singleline(&mut self.config.server_url);
            ui.label("Connection key");
            ui.add(egui::TextEdit::singleline(&mut self.config.key).password(true));
            if ui.button("Save connection and load server setup").clicked() {
                match self.config.save() {
                    Ok(()) => {
                        *self.shared.config.lock().unwrap() = self.config.clone();
                        self.diag_result = None;
                        self.diag_cache = None;
                        self.diag_at = None;
                        self.load_remote_config();
                    }
                    Err(e) => self.error = e.to_string(),
                }
            }
            if self.remote_result.is_some() {
                ui.label("Connecting to server setup…");
            }
            ui.small("Restart the client after changing the server address to reconnect video.");
            return;
        }
        if !self.can_configure() {
            return;
        }
        if self.mode == 2 && ui.button("Edit this client’s connection").clicked() {
            self.remote_edit = false;
            self.config = self.shared.config.lock().unwrap().clone();
            return;
        }
        ui.heading("Server connection");
        ui.label("Connection key for authorised clients");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.config.key)
                    .desired_width((ui.available_width() - 100.).clamp(120., 390.))
                    .password(true),
            );
            if ui.button("Copy key").clicked() {
                ui.ctx().copy_text(self.config.key.clone());
            }
        });
        ui.label(format!("Listening on {}", self.config.listen));
        ui.separator();
        ui.checkbox(&mut self.config.demo, "Synthetic radar / navigation source");
        ui.label("Mayara URL");
        ui.text_edit_singleline(&mut self.config.mayara_url);
        ui.label("Default radar source ID · leave blank to use the first discovered source");
        ui.text_edit_singleline(&mut self.config.radar_id);
        ui.checkbox(&mut self.config.managed, "Start bundled Mayara server");
        ui.label("Radar network adapter · leave blank for discovery");
        ui.text_edit_singleline(&mut self.config.interface);
        if ui.button("Force restart Mayara").clicked() {
            self.send(json!({"kind":"mayara_restart"}));
        }
    }
    fn settings(&mut self, ctx: &egui::Context) {
        let mut open = self.settings;
        let title = if ctx.content_rect().width() < COMPACT_WIDTH { "Settings" } else { "Settings · Direct Navigation & Guidance" };
        fit(egui::Window::new(title).open(&mut open).resizable(true)
        .min_size([470.,310.]).default_size([830.,630.]),ctx).show(ctx,|ui|{
            ui.horizontal_wrapped(|ui|{
                if ui.selectable_label(self.section==SettingsRole::Operator,"Operator").clicked() && self.section!=SettingsRole::Operator{self.lock_maintenance();}
                if ui.selectable_label(self.section==SettingsRole::Maintainer,"Maintainer / admin").clicked() && self.section!=SettingsRole::Maintainer{
                    self.section=SettingsRole::Maintainer;self.tab="Appearance".into();self.error.clear();
                }
                if self.unlocked && ui.button("Lock maintenance").clicked(){self.lock_maintenance();}
            });ui.separator();
            if self.section==SettingsRole::Maintainer && !self.unlocked {
                ui.heading("Maintenance access");ui.label("Unlock to change setup, set the display theme or review diagnostic logs.");
                let r=ui.add(egui::TextEdit::singleline(&mut self.password).password(true).hint_text("Maintenance password"));
                if ui.button("Unlock").clicked() || (r.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter))){self.unlock_maintenance();}
                if !self.error.is_empty(){ui.colored_label(ui.visuals().warn_fg_color,&self.error);}return
            }
            let maintenance=self.section==SettingsRole::Maintainer && self.unlocked;
            let tabs:&[&str]=if maintenance{&["Appearance","Connection","Navigation","Sensors","Sensor rules","Grounding","Alert rules","Contact rules","Outputs","Logs"]}else{&["Charts","Display","Readings & alerts","About"]};
            if !tabs.contains(&self.tab.as_str()){self.tab=tabs[0].into();}
            ui.horizontal_wrapped(|ui|for &tab in tabs {ui.selectable_value(&mut self.tab,tab.into(),tab);});ui.separator();
            egui::ScrollArea::vertical().max_height((ui.available_height()-62.).max(90.)).show(ui,|ui|{
               if maintenance && self.mode==2 && !self.can_configure() && !matches!(self.tab.as_str(),"Appearance"|"Connection"|"Logs"){
                  ui.label("Connect to the server under Connection to edit this setup.");return
               }
               match self.tab.as_str() {
                 "Charts"=>{ui.label("Local chart · raster MBTiles, KAP, GeoTIFF or S-57 .000");if platform::is_android(){ui.small("Android: copy charts to /sdcard/DNG/charts (needs All files access) or to the app's own folder, then press Browse. MBTiles need no extra runtime.");}ui.text_edit_singleline(&mut self.chart_path);ui.horizontal(|ui|{if ui.button("Browse…").clicked(){self.browse();}if ui.button("Load chart").clicked(){self.open_chart();}if ui.button("Fit chart").clicked(){self.charts.fit();}});ui.label(&self.charts.status);ui.label(self.charts.metrics());ui.label("Four workers · 384 textures / 96 MiB · parent and child tile fallback. Pan and zoom do not wait for chart I/O.");ui.colored_label(ui.visuals().warn_fg_color,"S-57 has basic geographic styling, without full S-52 portrayal. Encrypted S-63 and vector PBF MBTiles are not implemented.");ui.label("One chart source can be loaded at a time.");},
                 "Display"=>self.display_settings(ui),
                 "Readings & alerts"=>{if ui.button("Review alerts").clicked(){self.alerts_open=true;}if ui.button("Readings / contacts").clicked(){self.operations_open=true;}},
                 "About"=>{ui.heading("Direct Navigation & Guidance");ui.label(format!("Made by Jeffrey · Version {}",env!("CARGO_PKG_VERSION")));ui.label("ServerClient: server and display. Client: remote display. Server: headless operation.");ui.label("DNG: GPL-3.0-or-later. Mayara 3.14.0: MarineYachtRadar contributors, Apache-2.0. GDAL and dependencies retain their authors and licences.");},
                 "Appearance" if maintenance=>self.appearance(ui),
                 "Connection" if maintenance=>self.connection_setup(ui),
                 "Navigation" if maintenance=>{if self.can_configure(){ui.checkbox(&mut self.config.serial_enabled,"Read GPS / compass / AIS on COM port");ui.horizontal(|ui|{ui.label("Port");ui.text_edit_singleline(&mut self.config.serial_port);});ui.horizontal(|ui|{ui.label("Baud · 8N1");ui.add(egui::DragValue::new(&mut self.config.baud).range(4800..=230400));});ui.label("RMC / GGA / VTG / true HDT; checksums required. ESP32 log prefixes are accepted.");ui.checkbox(&mut self.config.udp_enabled,"NMEA / AIS UDP input");ui.add(egui::DragValue::new(&mut self.config.udp_port).prefix("UDP port "));ui.label("UDP bind changes require restart.");}ui.separator();ui.label("GPS gaps retain the map location. After 3 seconds, DR advances the last ground speed/course for up to 120 seconds. An amber warning appears after 10 seconds; then the map holds the last estimate until a fresh fix arrives.");ui.label("True compass heading has priority over GPS movement direction. DR extrapolates the last ground vector; it does not model a turn during the outage.");},
                 "Sensors" if maintenance=>self.sensor_settings(ui),
                 "Sensor rules" if maintenance=>self.validation_settings(ui),
                 "Grounding" if maintenance=>self.grounding_settings(ui),
                 "Alert rules" if maintenance=>self.alert_settings(ui),
                 "Contact rules" if maintenance=>self.contact_settings(ui),
                 "Outputs" if maintenance=>{if self.can_configure(){output(ui,"RAW RADAR VIDEO · CAT-240",&mut self.config.raw);ui.label("Raw output radar ID (blank = default antenna)");ui.text_edit_singleline(&mut self.config.raw_radar_id);ui.horizontal(|ui|{ui.add(egui::DragValue::new(&mut self.config.sac).prefix("SAC "));ui.add(egui::DragValue::new(&mut self.config.sic).prefix("SIC "));});ui.separator();output(ui,"METADATA · DNG-JSON/1",&mut self.config.metadata);ui.label("JSON contains tracks, classification, AIS, own ship, shared markers and VRM/EBL. Each multicast output is independent. TTL 1.");ui.label("Video samples retain Mayara’s 8-bit palette indices. Only measured true bearings are eligible for CAT-240 output.");}else{ui.label("Configure multicast outputs on the Master.");}},
                 "Logs" if maintenance=>self.logs_view(ui),
                 _=>{}
               }
            });
            if maintenance && self.can_configure() && !matches!(self.tab.as_str(),"Logs"|"Appearance"){
                ui.separator();if ui.button("Save & apply server settings").clicked(){self.save_settings();}
            }
            if !self.error.is_empty(){ui.colored_label(ui.visuals().warn_fg_color,&self.error);}
        });
        if !open {
            self.lock_maintenance();
        }
        self.settings = open;
    }
    fn capture(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        if let Some(path) = self.screenshot.clone() {
            if self.frames == 90 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(path)));
            }
            for event in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Screenshot {
                    image, user_data, ..
                } = event
                {
                    if let Some(path) = user_data
                        .data
                        .as_ref()
                        .and_then(|d| d.downcast_ref::<String>())
                    {
                        let b: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                        let _ = image::save_buffer(
                            path,
                            &b,
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        );
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }
    }
}
fn number(ui: &mut egui::Ui, label: &str, value: &mut f64, range: std::ops::RangeInclusive<f64>) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(value).range(range).speed(0.1));
    });
}
fn optional_number(ui: &mut egui::Ui, label: &str, value: &mut Option<f64>, initial: f64) {
    let mut present = value.is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut present, label).changed() {
            *value = if present { Some(initial) } else { None };
        }
        if let Some(v) = value {
            ui.add(egui::DragValue::new(v).speed(0.1));
        }
    });
}
fn output(ui: &mut egui::Ui, label: &str, o: &mut model::Output) {
    ui.checkbox(&mut o.enabled, label);
    ui.horizontal(|ui| {
        ui.label("Multicast address");
        ui.text_edit_singleline(&mut o.address);
        ui.add(egui::DragValue::new(&mut o.port).prefix("Port "));
    });
    ui.horizontal(|ui| {
        ui.label("Network adapter IPv4");
        ui.text_edit_singleline(&mut o.adapter);
    });
}
fn track_position(t: &Value, s: &State) -> Option<(f64, f64)> {
    let p = t.get("position").unwrap_or(t);
    if let (Some(a), Some(b)) = (
        p["latitude"].as_f64().or(p["lat"].as_f64()),
        p["longitude"].as_f64().or(p["lon"].as_f64()),
    ) {
        return Some((a, b));
    }
    Some(crate::nav::destination(
        s.own.lat?,
        s.own.lon?,
        p["bearing"].as_f64()?.to_degrees(),
        p["distance"].as_f64()?,
    ))
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.run_frame(ctx);
    }
}
impl App {
    fn run_frame(&mut self, ctx: &egui::Context) {
        self.frame_ms = self.last.elapsed().as_secs_f64() * 1000.;
        self.last = Instant::now();
        ctx.request_repaint_after(Duration::from_millis(33));
        if self.mode == 0 {
            self.launcher(ctx);
            self.capture(ctx);
            return;
        }
        self.keep_clear_of_system_bars(ctx);
        let compact = ctx.content_rect().width() < COMPACT_WIDTH;
        if compact && self.dual {
            self.dual = false;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.expanded = !self.expanded;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.expanded));
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.expanded = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        if !self.dual {
            self.charts.clear_interest(1);
        }
        if let Some(rx) = &self.remote_result
            && let Ok(result) = rx.try_recv()
        {
            self.remote_result = None;
            if self.unlocked {
                match result {
                    Ok(c) => {
                        self.config = c;
                        self.remote_edit = true;
                        self.error.clear();
                    }
                    Err(e) => self.error = format!("Remote setup: {e}"),
                }
            }
        }
        self.charts.poll(ctx);
        if let Some(rx) = &self.picker
            && let Ok(path) = rx.try_recv()
        {
            if let Some(p) = path {
                self.chart_path = p;
                self.open_chart();
            }
            self.picker = None;
        }
        if let Some(r) = &self.radar {
            while let Ok(frame) = r.images.try_recv() {
                let crate::radar::RadarImage {
                    id,
                    image,
                    range,
                    epoch,
                    generated,
                } = frame;
                self.echoes.insert(
                    id.clone(),
                    crate::picking::EchoMask::new(&image, range, epoch, generated),
                );
                if let Some((texture, old_range)) = self.textures.get_mut(&id) {
                    texture.set(image, egui::TextureOptions::LINEAR);
                    *old_range = range;
                } else if self.textures.len() < 8 {
                    self.textures.insert(
                        id.clone(),
                        (
                            ctx.load_texture(
                                format!("radar:{id}"),
                                image,
                                egui::TextureOptions::LINEAR,
                            ),
                            range,
                        ),
                    );
                }
            }
        }
        if let Some(msg) = self.shared.operator_notice.lock().unwrap().take() {
            self.error = msg;
        }
        let s = self.state();
        if self.selected_radar.is_empty() {
            self.selected_radar = s.radar_id.clone();
        }
        if self.control_radar.is_empty() {
            self.control_radar = self.selected_radar.clone();
        }
        if self.dual && self.other.radar_id.is_empty() {
            self.other.radar_id = s
                .radars
                .iter()
                .find(|(id, r)| *id != &self.selected_radar && r.online)
                .map(|(id, _)| id.clone())
                .unwrap_or_else(|| self.selected_radar.clone());
        }
        self.textures
            .retain(|id, _| id == &s.radar_id || s.radars.contains_key(id));
        self.echoes.retain(|id, _| self.textures.contains_key(id));
        for m in &mut self.locals {
            let s = s.view(&m.radar_id);
            if let Some(a) = s.acquisitions.get(&m.id) {
                m.track = a.track.clone();
            }
            if let Some(id) = &m.track
                && let Some(t) = s.tracks.get(id)
                && model::now() - t["received_time"].as_f64().unwrap_or(0.) <= 15.
            {
                if let Some((a, b)) = model::track_position(t, &s.own) {
                    m.lat = a;
                    m.lon = b;
                }
            }
        }
        if self.initial && s.own.lat.is_some() {
            self.reset_view(&s);
            self.initial = false;
        }
        if compact {
            egui::TopBottomPanel::top("header").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        if s.online {
                            Color32::LIGHT_GREEN
                        } else {
                            ui.visuals().warn_fg_color
                        },
                        if s.online { "● ONLINE" } else { "● OFFLINE" },
                    );
                    ui.selectable_value(&mut self.page, Page::Radar, "Radar");
                    ui.selectable_value(&mut self.page, Page::Controls, "Controls");
                    ui.selectable_value(&mut self.page, Page::Contacts, "Contacts");
                    if ui.button("Alerts").clicked() {
                        self.alerts_open = true;
                    }
                    if ui.button("Readings").clicked() {
                        self.operations_open = true;
                    }
                    ui.checkbox(&mut self.rings, "Rings");
                    if ui.button("Settings").clicked() {
                        self.settings = true;
                    }
                });
                ui.colored_label(
                    if self.config.demo {
                        ui.visuals().warn_fg_color
                    } else {
                        ui.visuals().hyperlink_color
                    },
                    RichText::new(&s.status).small(),
                );
                if !s.online && self.mode == 2 {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        RichText::new(if platform::is_android() {
                            "Not connected. Set the server address and key under Settings → Maintainer / admin → Connection, or place connection.json in /sdcard/DNG (see ANDROID.md)."
                        } else {
                            "Not connected. Set the server address and key under Settings → Maintainer / admin → Connection."
                        })
                        .small(),
                    );
                }
            });
        } else {
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(16.),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.heading(
                            RichText::new("DIRECT NAVIGATION & GUIDANCE")
                                .size(24.)
                                .strong()
                                .color(ui.visuals().text_color()),
                        );
                        ui.colored_label(
                            ui.visuals().hyperlink_color,
                            format!(
                                "RADAR OPERATIONS CONSOLE  /  {}",
                                if self.mode == 1 {
                                    "MASTER / SERVER"
                                } else {
                                    "NETWORK CLIENT"
                                }
                            ),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Settings").clicked() {
                            self.settings = true;
                        }
                        if ui
                            .selectable_label(self.expanded, "Full display · F11")
                            .clicked()
                        {
                            self.expanded = !self.expanded;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.expanded));
                        }
                        if ui.button("Alerts").clicked() {
                            self.alerts_open = true;
                        }
                        if ui.button("Readings / contacts").clicked() {
                            self.operations_open = true;
                        }
                        ui.checkbox(&mut self.dual, "Dual view");
                        ui.checkbox(&mut self.rings, "Range rings");
                        ui.colored_label(
                            if s.online {
                                Color32::LIGHT_GREEN
                            } else {
                                ui.visuals().warn_fg_color
                            },
                            if s.online {
                                "CONNECTED"
                            } else {
                                "DISCONNECTED"
                            },
                        );
                    });
                });
                ui.colored_label(
                    if self.config.demo {
                        ui.visuals().warn_fg_color
                    } else {
                        ui.visuals().hyperlink_color
                    },
                    &s.status,
                );
            });
        }
        let active: Vec<_> = s.alerts.iter().filter(|a| a.active).collect();
        if !active.is_empty() {
            egui::TopBottomPanel::top("alert_banner").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("{} active alert(s)", active.len()),
                    );
                    for a in active.iter().take(2) {
                        ui.label(format!(
                            "{}{}",
                            a.title,
                            if a.acknowledged { " [ACK]" } else { "" }
                        ));
                    }
                    if ui.button("Review alerts").clicked() {
                        self.alerts_open = true;
                    }
                    if ui.button("Acknowledge all").clicked() {
                        self.send(json!({"kind":"alert_ack_all"}));
                    }
                });
            });
        }
        let alarm = active
            .iter()
            .filter(|a| !a.acknowledged)
            .map(|a| format!("{}:{}:{}", a.id, a.occurrences, a.severity as u8))
            .collect::<Vec<_>>()
            .join(";");
        if alarm != self.last_alarm && !alarm.is_empty() && self.config.alerts_sound {
            #[cfg(windows)]
            unsafe {
                #[link(name = "user32")]
                unsafe extern "system" {
                    fn MessageBeep(kind: u32) -> i32;
                }
                MessageBeep(0x30);
            }
        }
        self.last_alarm = alarm;
        if !compact {
        egui::TopBottomPanel::bottom("footer").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    ui.visuals().hyperlink_color,
                    concat!("by Jeffrey · Version ", env!("CARGO_PKG_VERSION")),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("GPS aligns charts · compass or movement aligns relative radar");
                });
            });
        });
        }
        if !compact {
            egui::SidePanel::left("controls")
                .exact_width(270.)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| self.left(ui, &s.view(&self.control_radar.clone())));
                });
            egui::SidePanel::right("contacts")
                .exact_width(270.)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.right(ui, &s.view(&self.control_radar.clone()))
                    });
                });
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if compact && self.page != Page::Radar {
                let view = s.view(&self.control_radar.clone());
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.page == Page::Controls {
                        self.left(ui, &view)
                    } else {
                        self.right(ui, &view)
                    }
                });
            } else if self.dual {
                ui.columns(2, |columns| {
                    self.pane(&mut columns[0], &s, 0);
                    self.swap_view();
                    self.pane(&mut columns[1], &s, 1);
                    self.swap_view();
                });
            } else {
                self.pane(ui, &s, 0);
            }
        });
        if self.settings {
            self.settings(ctx);
        }
        self.chart_browser_window(ctx);
        if self.alerts_open {
            let mut open = true;
            fit(
                egui::Window::new("Alert review")
                    .open(&mut open)
                    .resizable(true)
                    .default_size([640., 480.]),
                ctx,
            )
            .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.alert_review(ui));
                });
            self.alerts_open = open;
        }
        if self.operations_open {
            let mut open = true;
            fit(
                egui::Window::new(if ctx.content_rect().width() < COMPACT_WIDTH { "Readings" } else { "Navigation readings and contacts" })
                    .open(&mut open)
                    .resizable(true)
                    .default_size([640., 480.]),
                ctx,
            )
            .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.heading("Accepted sensor readings");
                        for (name, r) in self.state().measurements {
                            ui.label(format!(
                                "{name}: {:.3} {} · {} · {:.1}s",
                                r.value,
                                r.unit,
                                r.source,
                                (model::now() - r.timestamp).max(0.)
                            ));
                        }
                        ui.separator();
                        self.contact_settings(ui);
                    });
                });
            self.operations_open = open;
        }
        self.capture(ctx);
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    fn fixture() -> (App, egui::Context, State) {
        let ctx = egui::Context::default();
        let mut app = App::with_context(&ctx, Config::default(), None, None);
        app.fill = false;
        app.chart_visible = false;
        app.selected_radar = "A".into();
        app.charts.zoom = 13.;
        let mut s = State::default();
        s.own.lat = Some(52.);
        s.own.lon = Some(4.);
        s.own.orientation = Some(0.);
        (app, ctx, s)
    }
    fn frame(
        app: &mut App,
        ctx: &egui::Context,
        s: &State,
        events: Vec<egui::Event>,
    ) -> (Rect, egui::FullOutput) {
        let mut rect = Rect::NOTHING;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    rect = ui.available_rect_before_wrap();
                    app.ppi(ui, s);
                });
            },
        );
        (rect, output)
    }
    fn click(
        app: &mut App,
        ctx: &egui::Context,
        s: &State,
        p: Pos2,
        button: egui::PointerButton,
    ) -> egui::FullOutput {
        frame(
            app,
            ctx,
            s,
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        frame(
            app,
            ctx,
            s,
            vec![egui::Event::PointerButton {
                pos: p,
                button,
                pressed: false,
                modifiers: Default::default(),
            }],
        )
        .1
    }
    fn has_text(shape: &egui::Shape, wanted: &str) -> bool {
        match shape {
            egui::Shape::Text(t) => t.galley.job.text == wanted,
            egui::Shape::Vec(v) => v.iter().any(|s| has_text(s, wanted)),
            _ => false,
        }
    }
    #[test]
    fn settings_hide_logs_and_appearance_until_unlock_and_clear_them_on_lock() {
        let (mut app, ctx, _) = fixture();
        app.settings = true;
        app.mode = 1;
        fn draw(app: &mut App, ctx: &egui::Context) -> egui::FullOutput {
            let frame = |app: &mut App| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1500., 940.))),
                        ..Default::default()
                    },
                    |ctx| app.settings(ctx),
                )
            };
            let _ = frame(app);
            frame(app)
        }
        let has = |out: &egui::FullOutput, text: &str| {
            out.shapes.iter().any(|s| has_text(&s.shape, text))
        };
        let out = draw(&mut app, &ctx);
        assert!(has(&out, "Charts") && !has(&out, "Logs"));
        app.section = SettingsRole::Maintainer;
        app.tab = "Logs".into();
        app.password = "wrong".into();
        app.unlock_maintenance();
        let out = draw(&mut app, &ctx);
        assert!(
            !app.unlocked
                && has(&out, "Maintenance access")
                && !has(&out, "Heartbeat")
                && !has(&out, "Appearance")
        );
        app.password = "DNG".into();
        app.unlock_maintenance();
        let out = draw(&mut app, &ctx);
        assert!(has(&out, "Appearance") && has(&out, "Plausibility"));
        assert!(app.diag_cache.is_some());
        assert_eq!(
            out.shapes
                .iter()
                .filter(|v| has_text(&v.shape, "Plausibility"))
                .count(),
            1
        );
        app.lock_maintenance();
        assert!(app.diag_cache.is_none() && app.maintenance_secret.is_empty());
        let out = draw(&mut app, &ctx);
        assert!(has(&out, "Readings & alerts") && !has(&out, "Plausibility"));
    }
    #[test]
    fn low_visibility_changes_only_this_pane_and_keeps_normal_opacity() {
        let (mut app, ctx, s) = fixture();
        app.chart_visible = true;
        app.low_visibility = true;
        app.charts.opacity = 0.81;
        let (_, out) = frame(&mut app, &ctx, &s, vec![]);
        assert!(out.shapes.iter().any(|v| has_text(&v.shape, "463 m")));
        assert_eq!(app.charts.opacity, 0.81);
        assert!(!app.rings);
        app.swap_view();
        assert!(!app.low_visibility);
        app.swap_view();
        assert!(app.low_visibility);
    }
    #[test]
    fn range_ring_distances_are_drawn() {
        let (mut app, ctx, s) = fixture();
        app.rings = true;
        let (_, out) = frame(&mut app, &ctx, &s, vec![]);
        assert!(out.shapes.iter().any(|v| has_text(&v.shape, "463 m")));
        assert!(out.shapes.iter().any(|v| has_text(&v.shape, "926 m")));
    }
    #[test]
    fn operator_alert_review_is_unlocked() {
        let (mut app, ctx, _) = fixture();
        assert!(!app.unlocked);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.alert_review(ui));
            },
        );
        assert!(
            out.shapes
                .iter()
                .any(|v| has_text(&v.shape, "Acknowledge all active alerts"))
        );
        assert!(
            !out.shapes
                .iter()
                .any(|v| has_text(&v.shape, "Maintenance access"))
        );
        assert!(
            !out.shapes
                .iter()
                .any(|v| has_text(&v.shape, "Sensor threshold rules"))
        );
    }
    #[test]
    fn right_click_retains_marker_when_pointer_enters_menu() {
        let (mut app, ctx, s) = fixture();
        app.locals.push(Marker {
            radar_id: "A".into(),
            id: "one".into(),
            label: "MenuTarget".into(),
            lat: 52.001,
            lon: 4.,
            classification: "unknown".into(),
            shared: false,
            track: None,
        });
        let (rect, _) = frame(&mut app, &ctx, &s, vec![]);
        let pos = app.charts.screen(rect, world(52.001, 4.), 0.);
        click(&mut app, &ctx, &s, pos, egui::PointerButton::Secondary);
        assert_eq!(app.selected.as_deref(), Some("one"));
        assert_eq!(
            app.measurements.menu.as_ref().map(|m| m.id.as_str()),
            Some("one")
        );
        let (_, output) = frame(
            &mut app,
            &ctx,
            &s,
            vec![egui::Event::PointerMoved(pos + Vec2::new(80., 45.))],
        );
        assert!(
            output
                .shapes
                .iter()
                .any(|s| has_text(&s.shape, "MenuTarget")),
            "marker menu must remain visible away from the marker"
        );
        fn button_position(shape: &egui::Shape) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.job.text == "Share with all clients" => {
                    Some(t.pos + t.galley.size() / 2.)
                }
                egui::Shape::Vec(v) => v.iter().find_map(button_position),
                _ => None,
            }
        }
        let button = output
            .shapes
            .iter()
            .find_map(|s| button_position(&s.shape))
            .unwrap();
        click(&mut app, &ctx, &s, button, egui::PointerButton::Primary);
        let command = app
            .rx
            .as_mut()
            .unwrap()
            .try_recv()
            .expect("menu action must send a command");
        assert_eq!(command["kind"], "marker");
        assert_eq!(command["antenna_id"], "A");
        assert_eq!(command["marker"]["id"], "one");
        assert_eq!(command["marker"]["shared"], true);
        assert!(app.locals.is_empty());
        assert!(app.measurements.vrm.is_none() && app.measurements.ebl.is_none());
    }
    #[test]
    fn sweep_length_follows_physical_range_zoom_and_antenna() {
        let (mut app, ctx, mut s) = fixture();
        s.online = true;
        let sweeps = Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::from([(
            "A".into(),
            crate::rotation::Sweep {
                bearing: 90.,
                received: model::now(),
                range: 1852,
                epoch: s.radar_epoch,
                rpm: None,
            },
        )])));
        app.radar = Some(crate::radar::Radar {
            sweeps: sweeps.clone(),
            images: crossbeam_channel::bounded(1).1,
            threshold: Arc::new(std::sync::atomic::AtomicU32::new(12)),
            persistence: Arc::new(std::sync::atomic::AtomicU32::new(8)),
        });
        fn length(out: &egui::FullOutput) -> Option<f32> {
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::LineSegment { points, stroke } if stroke.width == 1.2 => {
                    Some(points[0].distance(points[1]))
                }
                _ => None,
            })
        }
        let first = length(&frame(&mut app, &ctx, &s, vec![]).1).unwrap();
        let expected = 1852. / (std::f64::consts::TAU * 6378137. * 52f64.to_radians().cos())
            * 256.
            * 2f64.powf(13.);
        assert!((first as f64 - expected).abs() < 0.1);
        sweeps.lock().unwrap().get_mut("A").unwrap().range = 3704;
        let twice = length(&frame(&mut app, &ctx, &s, vec![]).1).unwrap();
        assert!((twice - first * 2.).abs() < 0.1);
        app.charts.zoom += 1.;
        assert!((length(&frame(&mut app, &ctx, &s, vec![]).1).unwrap() - twice * 2.).abs() < 0.1);
        app.selected_radar = "B".into();
        assert!(length(&frame(&mut app, &ctx, &s, vec![]).1).is_none());
        app.selected_radar = "A".into();
        sweeps.lock().unwrap().get_mut("A").unwrap().received = model::now() - 2.;
        assert!(length(&frame(&mut app, &ctx, &s, vec![]).1).is_none());
    }
    #[test]
    fn placement_is_one_click_and_measurements_are_independent() {
        let (mut app, ctx, s) = fixture();
        let (rect, _) = frame(&mut app, &ctx, &s, vec![]);
        let p = rect.center() + Vec2::new(100., 0.);
        app.measurements.armed = Some(Placement::Vrm);
        click(&mut app, &ctx, &s, p, egui::PointerButton::Primary);
        let vrm = app.measurements.vrm.unwrap();
        assert!(vrm > 0. && app.measurements.ebl.is_none() && app.measurements.armed.is_none());
        app.measurements.armed = Some(Placement::Ebl);
        click(
            &mut app,
            &ctx,
            &s,
            rect.center() + Vec2::new(0., -90.),
            egui::PointerButton::Primary,
        );
        assert_eq!(app.measurements.vrm, Some(vrm));
        let ebl = app.measurements.ebl.unwrap();
        assert!(ebl.0 < 1. || ebl.0 > 359.);
        click(
            &mut app,
            &ctx,
            &s,
            p + Vec2::new(30., 60.),
            egui::PointerButton::Primary,
        );
        assert_eq!(app.measurements.vrm, Some(vrm));
        assert_eq!(app.measurements.ebl, Some(ebl));
        assert!(app.locals.is_empty());
        app.swap_view();
        assert!(app.measurements.vrm.is_none());
        app.swap_view();
        assert_eq!(app.measurements.vrm, Some(vrm));
    }
    fn shapes_have(out: &egui::FullOutput, wanted: &str) -> bool {
        out.shapes.iter().any(|c| has_text(&c.shape, wanted))
    }
    fn run_screen(app: &mut App, ctx: &egui::Context, w: f32, h: f32, frames: usize) -> egui::FullOutput {
        let mut last = None;
        for _ in 0..frames {
            last = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                },
                |ctx| app.run_frame(ctx),
            ));
        }
        last.unwrap()
    }
    fn client(ctx: &egui::Context) -> App {
        let mut app = App::with_context(ctx, Config::default(), None, None);
        app.mode = 2;
        app
    }
    #[test]
    fn phone_layout_fits_every_page_and_window() {
        for (w, h) in [(400., 800.), (850., 380.), (360., 640.)] {
            for page in [Page::Radar, Page::Controls, Page::Contacts] {
                for window in 0..8 {
                    let ctx = egui::Context::default();
                    let mut app = client(&ctx);
                    touch_style(&ctx);
                    app.edge = [32., 8.];
                    app.page = page;
                    if window >= 4 {
                        app.tab = ["Charts", "Display", "Readings & alerts", "About"][window - 4].into();
                    }
                    app.settings = window == 1 || window >= 4;
                    app.alerts_open = window == 2;
                    app.operations_open = window == 3;
                    run_screen(&mut app, &ctx, w, h, 3);
                    let used = ctx.used_rect();
                    assert!(
                        used.max.x <= w + 1. && used.max.y <= h + 1.,
                        "{w}x{h} page {} window {window}: content reaches {:?}",
                        page as u8,
                        used.max
                    );
                }
            }
        }
    }
    #[test]
    fn phone_shows_one_page_and_desktop_keeps_both_side_panels() {
        let ctx = egui::Context::default();
        let mut app = client(&ctx);
        let radar = run_screen(&mut app, &ctx, 400., 800., 2);
        assert!(!shapes_have(&radar, "SHARED RADAR CONTROLS"));
        app.page = Page::Controls;
        let controls = run_screen(&mut app, &ctx, 400., 800., 2);
        assert!(shapes_have(&controls, "SHARED RADAR CONTROLS"));
        app.page = Page::Contacts;
        let contacts = run_screen(&mut app, &ctx, 400., 800., 2);
        assert!(shapes_have(&contacts, "OWN SHIP"));
        let ctx = egui::Context::default();
        let mut app = client(&ctx);
        let desk = run_screen(&mut app, &ctx, 1500., 940., 2);
        assert!(shapes_have(&desk, "SHARED RADAR CONTROLS"));
        assert!(shapes_have(&desk, "OWN SHIP"));
        assert!(shapes_have(&desk, "DIRECT NAVIGATION & GUIDANCE"));
    }
    #[test]
    fn device_role_section_fits_a_phone_and_offers_both_roles() {
        let ctx = egui::Context::default();
        let mut app = client(&ctx);
        touch_style(&ctx);
        let mut out = None;
        for _ in 0..2 {
            out = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360., 640.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.device_role_settings(ui));
                },
            ));
        }
        assert!(shapes_have(&out.unwrap(), "This device runs as"));
        assert!(ctx.used_rect().max.x <= 361., "{:?}", ctx.used_rect());
    }
    #[test]
    fn dual_view_is_switched_off_on_a_phone() {
        let ctx = egui::Context::default();
        let mut app = client(&ctx);
        app.dual = true;
        run_screen(&mut app, &ctx, 400., 800., 2);
        assert!(!app.dual);
    }
    #[test]
    fn chart_browser_opens_lists_and_loads_a_chart() {
        let dir = std::env::temp_dir().join(format!("dng-browser-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("harbour.mbtiles"), b"not a database").unwrap();
        let ctx = egui::Context::default();
        let mut app = client(&ctx);
        app.chart_browser = Some(ChartBrowser {
            folders: vec![dir.clone()],
            folder: 0,
            files: platform::list_charts(&dir),
        });
        let out = run_screen(&mut app, &ctx, 400., 800., 2);
        assert!(app.chart_browser.is_some());
        assert!(shapes_have(&out, "harbour.mbtiles  ·  0.0 MB"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn pinch_zooms_about_the_touch_point_and_stops_following() {
        let (mut app, ctx, s) = fixture();
        app.charts.follow = true;
        let before = app.charts.zoom;
        let events = vec![
            egui::Event::PointerMoved(Pos2::new(500., 200.)),
            egui::Event::Zoom(2.),
        ];
        frame(&mut app, &ctx, &s, events);
        assert!((app.charts.zoom - (before + 1.)).abs() < 0.01, "{}", app.charts.zoom);
        assert!(!app.charts.follow);
    }

}
