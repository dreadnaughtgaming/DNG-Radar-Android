//! Tile I/O, decoding and reprojection run on bounded workers, never the UI.
use crossbeam_channel::{Receiver, Sender, bounded};
use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, Vec2};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Key {
    pub generation: u64,
    pub z: u8,
    pub x: u32,
    pub y: u32,
}
#[derive(Clone)]
pub struct Info {
    pub name: String,
    pub min: u8,
    pub max: u8,
    pub bounds: Option<[f64; 4]>,
    pub xyz: bool,
}
pub fn world(a: f64, b: f64) -> (f64, f64) {
    let a = a.clamp(-85.05112878, 85.05112878).to_radians();
    (
        (b + 180.) / 360.,
        (1. - (a.tan() + 1. / a.cos()).ln() / std::f64::consts::PI) / 2.,
    )
}
pub fn latlon(x: f64, y: f64) -> (f64, f64) {
    (
        (std::f64::consts::PI * (1. - 2. * y))
            .sinh()
            .atan()
            .to_degrees(),
        x.rem_euclid(1.) * 360. - 180.,
    )
}
fn mb(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mbtiles"))
}
fn metadata(path: &str) -> anyhow::Result<Info> {
    if !mb(path) {
        return crate::gdal::info(path);
    }
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut q = c.prepare("SELECT name,value FROM metadata")?;
    let m = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<HashMap<_, _>, _>>()?;
    anyhow::ensure!(
        !m.get("format").is_some_and(|s| s == "pbf" || s == "mvt"),
        "Choose raster MBTiles; vector PBF styles are not implemented in this milestone"
    );
    let (min, max): (u8, u8) = c.query_row(
        "SELECT min(zoom_level),max(zoom_level) FROM tiles",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    anyhow::ensure!(min <= max && max <= 22, "Unsupported chart zoom levels");
    let bounds = m.get("bounds").and_then(|v| {
        let a: Vec<f64> = v.split(',').filter_map(|x| x.parse().ok()).collect();
        (a.len() == 4).then(|| [a[0], a[1], a[2], a[3]])
    });
    Ok(Info {
        name: m.get("name").cloned().unwrap_or_else(|| path.into()),
        min,
        max,
        bounds,
        xyz: m.get("scheme").is_some_and(|s| s == "xyz"),
    })
}
fn decode(bytes: Vec<u8>) -> anyhow::Result<image::RgbaImage> {
    anyhow::ensure!(bytes.len() < 16 * 1024 * 1024, "Oversized chart tile");
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    r.limits(limits);
    let img = r.decode()?.to_rgba8();
    Ok(if img.width() != 256 || img.height() != 256 {
        image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Triangle)
    } else {
        img
    })
}
fn load(c: &Connection, k: Key, xyz: bool) -> anyhow::Result<Option<egui::ColorImage>> {
    let row = if xyz { k.y } else { (1u32 << k.z) - 1 - k.y };
    let mut q=c.prepare_cached("SELECT tile_data FROM tiles WHERE zoom_level=?1 AND tile_column=?2 AND tile_row=?3 LIMIT 1")?;
    let bytes = match q.query_row(rusqlite::params![k.z, k.x, row], |r| r.get::<_, Vec<u8>>(0)) {
        Ok(v) => v,
        Err(rusqlite::Error::QueryReturnedNoRows) => return overview(c, k, xyz),
        Err(e) => return Err(e.into()),
    };
    let image = decode(bytes)?;
    Ok(Some(egui::ColorImage::from_rgba_unmultiplied(
        [256, 256],
        &image,
    )))
}
fn overview(c: &Connection, k: Key, xyz: bool) -> anyhow::Result<Option<egui::ColorImage>> {
    let z: Option<u8> = c.query_row(
        "SELECT min(zoom_level) FROM tiles WHERE zoom_level>?1",
        [k.z],
        |r| r.get(0),
    )?;
    let Some(z) = z else { return Ok(None) };
    anyhow::ensure!(z <= 22, "Invalid zoom");
    let f = 1u32 << (z - k.z);
    let (x0, x1, y0, y1) = (k.x * f, (k.x + 1) * f, k.y * f, (k.y + 1) * f);
    let (a, b) = if xyz {
        (y0, y1)
    } else {
        ((1u32 << z) - y1, (1u32 << z) - y0)
    };
    let count:u32=c.query_row("SELECT count(*) FROM tiles WHERE zoom_level=?1 AND tile_column>=?2 AND tile_column<?3 AND tile_row>=?4 AND tile_row<?5",rusqlite::params![z,x0,x1,a,b],|r|r.get(0))?;
    if count == 0 {
        return Ok(None);
    }
    anyhow::ensure!(
        count <= 8192,
        "This large chart needs pre-generated overview levels for further zoom-out"
    );
    let mut q=c.prepare("SELECT tile_column,tile_row,tile_data FROM tiles WHERE zoom_level=?1 AND tile_column>=?2 AND tile_column<?3 AND tile_row>=?4 AND tile_row<?5")?;
    let rows = q.query_map(rusqlite::params![z, x0, x1, a, b], |r| {
        Ok((
            r.get::<_, u32>(0)?,
            r.get::<_, u32>(1)?,
            r.get::<_, Vec<u8>>(2)?,
        ))
    })?;
    let mut canvas = image::RgbaImage::new(256, 256);
    let size = (256. / f as f64).ceil().max(1.) as u32;
    for row in rows {
        let (x, y, data) = row?;
        let y = if xyz { y } else { (1u32 << z) - 1 - y };
        let tile = decode(data)?;
        let tile =
            image::imageops::resize(&tile, size, size, image::imageops::FilterType::Triangle);
        image::imageops::overlay(
            &mut canvas,
            &tile,
            ((x - x0) as f64 / f as f64 * 256.) as i64,
            ((y - y0) as f64 / f as f64 * 256.) as i64,
        );
    }
    Ok(Some(egui::ColorImage::from_rgba_unmultiplied(
        [256, 256],
        &canvas,
    )))
}
struct Request {
    key: Key,
    path: String,
    xyz: bool,
}
struct Reply {
    key: Key,
    image: Option<egui::ColorImage>,
    error: Option<String>,
    ms: f64,
    cancelled: bool,
}
struct Cache {
    texture: TextureHandle,
    used: u64,
}
pub struct Charts {
    pub view_slot: usize,
    interests: [HashSet<Key>; 2],
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    info_rx: Option<Receiver<Result<Info, String>>>,
    generation: Arc<AtomicU64>,
    wanted: Arc<Mutex<HashSet<Key>>>,
    cache: HashMap<Key, Cache>,
    pending: HashSet<Key>,
    missing: HashSet<Key>,
    pub info: Option<Info>,
    pub path: String,
    pub status: String,
    pub center: (f64, f64),
    pub zoom: f64,
    pub follow: bool,
    pub opacity: f32,
    pub loaded: u64,
    pub errors: u64,
    pub last_ms: f64,
    pub poll_max_ms: f64,
    tick: u64,
}
impl Default for Charts {
    fn default() -> Self {
        let (tx, req) = bounded::<Request>(64);
        let (out, rx) = bounded(64);
        let generation = Arc::new(AtomicU64::new(0));
        let wanted = Arc::new(Mutex::new(HashSet::new()));
        for _ in 0..4 {
            let (req, out, current, wanted) =
                (req.clone(), out.clone(), generation.clone(), wanted.clone());
            std::thread::spawn(move || {
                let mut path = String::new();
                let mut db = None;
                let mut gd = None;
                while let Ok(r) = req.recv() {
                    if r.key.generation != current.load(Ordering::Relaxed)
                        || !wanted.lock().unwrap().contains(&r.key)
                    {
                        let _ = out.send(Reply {
                            key: r.key,
                            image: None,
                            error: None,
                            ms: 0.,
                            cancelled: true,
                        });
                        continue;
                    }
                    let t = Instant::now();
                    let result = (|| -> anyhow::Result<Option<egui::ColorImage>> {
                        if path != r.path {
                            path = r.path.clone();
                            db = None;
                            gd = None;
                        }
                        if mb(&path) {
                            if db.is_none() {
                                let c = Connection::open_with_flags(
                                    &path,
                                    OpenFlags::SQLITE_OPEN_READ_ONLY
                                        | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                                )?;
                                c.busy_timeout(std::time::Duration::from_millis(100))?;
                                db = Some(c);
                            }
                            load(db.as_ref().unwrap(), r.key, r.xyz)
                        } else {
                            if gd.is_none() {
                                gd = Some(crate::gdal::Dataset::open(&path)?);
                            }
                            gd.as_mut().unwrap().tile(r.key)
                        }
                    })();
                    let (image, error) = match result {
                        Ok(v) => (v, None),
                        Err(e) => (None, Some(e.to_string())),
                    };
                    if out
                        .send(Reply {
                            key: r.key,
                            image,
                            error,
                            ms: t.elapsed().as_secs_f64() * 1000.,
                            cancelled: false,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        Self {
            tx,
            rx,
            info_rx: None,
            generation,
            view_slot: 0,
            interests: Default::default(),
            wanted,
            cache: HashMap::new(),
            pending: HashSet::new(),
            missing: HashSet::new(),
            info: None,
            path: String::new(),
            status: "Choose a local chart".into(),
            center: world(52., 4.),
            zoom: 14.,
            follow: true,
            opacity: 1.,
            loaded: 0,
            errors: 0,
            last_ms: 0.,
            poll_max_ms: 0.,
            tick: 0,
        }
    }
}
impl Charts {
    pub fn clear_interest(&mut self, slot: usize) {
        self.interests[slot].clear();
        *self.wanted.lock().unwrap() = self
            .interests
            .iter()
            .flat_map(|s| s.iter().copied())
            .collect();
    }
    pub fn open(&mut self, path: String) {
        if path.trim().is_empty() {
            return;
        }
        self.path = path.clone();
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pending.clear();
        self.missing.clear();
        self.wanted.lock().unwrap().clear();
        self.interests.iter_mut().for_each(|v| v.clear());
        self.info = None;
        self.status = "Opening chart in worker…".into();
        let (tx, rx) = bounded(1);
        self.info_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(metadata(&path).map_err(|e| e.to_string()));
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        let t = Instant::now();
        self.tick += 1;
        if let Some(rx) = &self.info_rx
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(i) => {
                    self.status = format!("{} · zoom {}–{}", i.name, i.min, i.max);
                    self.info = Some(i);
                    self.cache.clear();
                }
                Err(e) => {
                    self.status = e;
                    self.errors += 1;
                }
            }
            self.info_rx = None;
        }
        for _ in 0..8 {
            let Ok(r) = self.rx.try_recv() else { break };
            if r.key.generation != self.generation.load(Ordering::Relaxed) {
                continue;
            }
            self.pending.remove(&r.key);
            if r.cancelled {
                continue;
            }
            self.last_ms = r.ms;
            if let Some(img) = r.image {
                let texture = ctx.load_texture(
                    format!("tile/{:?}", r.key),
                    img,
                    egui::TextureOptions::LINEAR,
                );
                self.cache.insert(
                    r.key,
                    Cache {
                        texture,
                        used: self.tick,
                    },
                );
                self.loaded += 1;
            } else {
                self.missing.insert(r.key);
                if let Some(e) = r.error {
                    self.status = e;
                    self.errors += 1;
                }
            }
            if t.elapsed().as_millis() >= 3 {
                break;
            }
        }
        if self.missing.len() > 8192 {
            self.missing.clear()
        }
        while self.cache.len() > 384 {
            let k = *self.cache.iter().min_by_key(|(_, v)| v.used).unwrap().0;
            self.cache.remove(&k);
        }
        self.poll_max_ms = self.poll_max_ms.max(t.elapsed().as_secs_f64() * 1000.);
    }
    pub fn fit(&mut self) {
        if let Some(b) = self.info.as_ref().and_then(|i| i.bounds) {
            let a = world(b[1], b[0]);
            let c = world(b[3], b[2]);
            self.center = ((a.0 + c.0) / 2., (a.1 + c.1) / 2.);
            let span = (c.0 - a.0).abs().max((c.1 - a.1).abs()).max(1e-8);
            self.zoom = (2. / span).log2().clamp(0., 22.);
            self.follow = false;
        }
    }
    fn screen_raw(&self, r: Rect, p: (f64, f64), a: f64) -> Pos2 {
        let scale = 256. * 2f64.powf(self.zoom);
        let (dx, dy) = (p.0 - self.center.0, p.1 - self.center.1);
        let (c, s) = (a.to_radians().cos(), a.to_radians().sin());
        r.center()
            + Vec2::new(
                ((dx * c + dy * s) * scale) as f32,
                ((-dx * s + dy * c) * scale) as f32,
            )
    }
    pub fn screen(&self, r: Rect, p: (f64, f64), a: f64) -> Pos2 {
        self.screen_raw(
            r,
            (
                self.center.0 + (p.0 - self.center.0 + 0.5).rem_euclid(1.) - 0.5,
                p.1,
            ),
            a,
        )
    }
    pub fn point(&self, r: Rect, p: Pos2, a: f64) -> (f64, f64) {
        let d = p - r.center();
        let scale = 256. * 2f64.powf(self.zoom);
        let (c, s) = (a.to_radians().cos(), a.to_radians().sin());
        (
            self.center.0 + (d.x as f64 * c - d.y as f64 * s) / scale,
            self.center.1 + (d.x as f64 * s + d.y as f64 * c) / scale,
        )
    }
    pub fn navigate(&mut self, ui: &egui::Ui, response: &egui::Response, a: f64) {
        let r = response.rect;
        // Pinch gestures (touch screens, trackpads) arrive as a multiplicative zoom delta.
        let pinch = ui.input(|i| i.zoom_delta());
        let pinching = (pinch - 1.).abs() > 1e-4;
        if response.hovered() || pinching {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let change = if pinching {
                (pinch as f64).log2()
            } else {
                scroll as f64 * 0.004
            };
            if change.abs() > 1e-4 {
                let p = ui
                    .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
                    .filter(|p| r.contains(*p))
                    .unwrap_or(r.center());
                let b = self.point(r, p, a);
                self.zoom = (self.zoom + change).clamp(0., 22.);
                let c = self.point(r, p, a);
                self.center.0 = (self.center.0 + b.0 - c.0).rem_euclid(1.);
                self.center.1 = (self.center.1 + b.1 - c.1).clamp(0., 1.);
                self.follow = false;
            }
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            let d = ui.input(|i| i.pointer.delta());
            let c = self.point(r, r.center() - d, a);
            self.center = (c.0.rem_euclid(1.), c.1.clamp(0., 1.));
            self.follow = false;
        }
    }
    fn request(&mut self, k: Key) {
        if self.cache.contains_key(&k) || self.missing.contains(&k) || self.pending.contains(&k) {
            return;
        }
        if self
            .tx
            .try_send(Request {
                key: k,
                path: self.path.clone(),
                xyz: self.info.as_ref().is_some_and(|i| i.xyz),
            })
            .is_ok()
        {
            self.pending.insert(k);
        }
    }
    fn paint(
        &self,
        p: &egui::Painter,
        r: Rect,
        a: f64,
        id: egui::TextureId,
        pts: [(f64, f64); 4],
        uv: Rect,
    ) {
        let u = [
            uv.left_top(),
            uv.right_top(),
            uv.right_bottom(),
            uv.left_bottom(),
        ];
        let mut m = egui::Mesh::with_texture(id);
        for i in 0..4 {
            m.vertices.push(egui::epaint::Vertex {
                pos: self.screen_raw(r, pts[i], a),
                uv: u[i],
                color: Color32::WHITE.linear_multiply(self.opacity),
            });
        }
        m.indices.extend([0, 1, 2, 0, 2, 3]);
        p.add(egui::Shape::mesh(m));
    }
    pub fn draw(&mut self, ui: &egui::Ui, r: Rect, a: f64) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 0., Color32::from_rgb(9, 27, 40));
        let Some(info) = &self.info else { return };
        let z = (self.zoom.floor() as u8).min(info.max);
        let n = (1u32 << z) as f64;
        let corners = [
            r.left_top(),
            r.right_top(),
            r.left_bottom(),
            r.right_bottom(),
        ]
        .map(|p| self.point(r, p, a));
        let x0 = corners
            .iter()
            .map(|p| p.0 * n)
            .fold(f64::INFINITY, f64::min)
            .floor() as i64;
        let x1 = corners
            .iter()
            .map(|p| p.0 * n)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil() as i64;
        let y0 = corners
            .iter()
            .map(|p| p.1 * n)
            .fold(f64::INFINITY, f64::min)
            .floor()
            .max(0.) as i64;
        let y1 = corners
            .iter()
            .map(|p| p.1 * n)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .min(n) as i64;
        if (x1 - x0) * (y1 - y0) > 1600 {
            return;
        }
        let generation = self.generation.load(Ordering::Relaxed);
        let mut tiles = vec![];
        let mut wanted = HashSet::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let k = Key {
                    generation,
                    z,
                    x: x.rem_euclid(n as i64) as u32,
                    y: y as u32,
                };
                tiles.push((k, x, y));
                for dz in 0..=z.min(3) {
                    wanted.insert(Key {
                        generation,
                        z: z - dz,
                        x: k.x >> dz,
                        y: k.y >> dz,
                    });
                }
            }
        }
        self.interests[self.view_slot] = wanted;
        *self.wanted.lock().unwrap() = self
            .interests
            .iter()
            .flat_map(|s| s.iter().copied())
            .collect();
        tiles.sort_by_key(|(_, x, y)| {
            ((*x as f64 / n - self.center.0).hypot(*y as f64 / n - self.center.1) * 1e6) as i64
        });
        for (k, x, y) in tiles {
            self.request(k);
            let mut found = None;
            for dz in 0..=z {
                let key = Key {
                    generation,
                    z: z - dz,
                    x: k.x >> dz,
                    y: k.y >> dz,
                };
                if self.cache.contains_key(&key) {
                    found = Some((key, dz));
                    break;
                }
                if dz > 0 && dz <= 3 {
                    self.request(key);
                }
            }
            if let Some((key, dz)) = found {
                let c = self.cache.get_mut(&key).unwrap();
                c.used = self.tick;
                let id = c.texture.id();
                let f = (1u32 << dz) as f32;
                let u = (k.x % (1u32 << dz)) as f32 / f;
                let v = (k.y % (1u32 << dz)) as f32 / f;
                self.paint(
                    &p,
                    r,
                    a,
                    id,
                    [
                        (x as f64 / n, y as f64 / n),
                        ((x + 1) as f64 / n, y as f64 / n),
                        ((x + 1) as f64 / n, (y + 1) as f64 / n),
                        (x as f64 / n, (y + 1) as f64 / n),
                    ],
                    Rect::from_min_max(Pos2::new(u, v), Pos2::new(u + 1. / f, v + 1. / f)),
                );
            } else {
                let keys: Vec<Key> = self
                    .cache
                    .keys()
                    .copied()
                    .filter(|c| {
                        c.generation == generation
                            && c.z > z
                            && c.z <= z + 4
                            && (c.x >> (c.z - z)) == k.x
                            && (c.y >> (c.z - z)) == k.y
                    })
                    .collect();
                for key in keys {
                    let c = self.cache.get_mut(&key).unwrap();
                    c.used = self.tick;
                    let id = c.texture.id();
                    let f = 2f64.powi(key.z as i32);
                    let shift = (x - k.x as i64) as f64 / n;
                    let x = key.x as f64 / f + shift;
                    let y = key.y as f64 / f;
                    self.paint(
                        &p,
                        r,
                        a,
                        id,
                        [
                            (x, y),
                            (x + 1. / f, y),
                            (x + 1. / f, y + 1. / f),
                            (x, y + 1. / f),
                        ],
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    );
                }
            }
        }
    }
    pub fn metrics(&self) -> String {
        format!(
            "{} GPU tiles · {} queued · {} gaps\nLast tile {:.1} ms · UI upload max {:.1} ms",
            self.cache.len(),
            self.pending.len(),
            self.missing.len(),
            self.last_ms,
            self.poll_max_ms
        )
    }
}
pub fn benchmark(path: &str) -> anyhow::Result<serde_json::Value> {
    let mut c = Charts::default();
    c.open(path.into());
    c.center = world(52., 4.);
    c.zoom = 12.;
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut first = None;
    let mut last = Instant::now();
    let mut before = 0;
    let dual = crate::has("--benchmark-dual");
    let frame = |c: &mut Charts| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(800.))),
                ..Default::default()
            },
            |ctx| {
                c.poll(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    if dual {
                        ui.columns(2, |views| {
                            c.view_slot = 0;
                            c.draw(&views[0], views[0].max_rect(), 0.);
                            let z = c.zoom;
                            c.zoom -= 2.;
                            c.view_slot = 1;
                            c.draw(&views[1], views[1].max_rect(), 0.);
                            c.zoom = z;
                        });
                    } else {
                        c.draw(ui, ui.max_rect(), 0.);
                    }
                });
            },
        );
    };
    loop {
        frame(&mut c);
        if c.loaded > 0 && first.is_none() {
            first = Some(start.elapsed().as_secs_f64() * 1000.);
        }
        if c.loaded != before {
            before = c.loaded;
            last = Instant::now();
        }
        if c.info.is_some()
            && c.pending.is_empty()
            && c.loaded > 0
            && last.elapsed().as_millis() > 200
        {
            break;
        }
        anyhow::ensure!(
            start.elapsed().as_secs() < 30,
            "Benchmark timed out: {}",
            c.status
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let loaded = c.loaded;
    let center = c.center;
    let mut times = vec![];
    for i in 0..500 {
        c.center.0 = center.0 + (i as f64 / 20.).sin() * 0.000001;
        let t = Instant::now();
        frame(&mut c);
        times.push(t.elapsed().as_secs_f64() * 1000.);
    }
    times.sort_by(f64::total_cmp);
    Ok(
        serde_json::json!({"scope":"CPU chart frame dispatch only; excludes physical GPU, Windows drivers and radar hardware","chart":path,"viewport_px":[800,800],"views":if dual{2}else{1},"independent_view_interests":c.interests.iter().map(|v|v.len()).collect::<Vec<_>>(),"workers":4,"cache_limit_mib":96,"first_tile_ms":first,"warm_frames":500,"warm_p50_ms":times[250],"warm_p95_ms":times[475],"warm_max_ms":times[499],"additional_warm_tile_loads":c.loaded-loaded,"cached_tiles":c.cache.len(),"errors":c.errors,"max_ui_poll_ms":c.poll_max_ms}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mercator() {
        for (a, b) in [(52., 4.), (-80., 179.9)] {
            let (x, y) = world(a, b);
            let (c, d) = latlon(x, y);
            assert!((a - c).abs() < 1e-8 && (b - d).abs() < 1e-8);
        }
    }
    #[test]
    fn rows_and_overview() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE tiles(zoom_level INT,tile_column INT,tile_row INT,tile_data BLOB)",
        )
        .unwrap();
        let image = image::RgbaImage::from_pixel(256, 256, image::Rgba([22, 44, 66, 255]));
        let mut bytes = std::io::Cursor::new(vec![]);
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        c.execute("INSERT INTO tiles VALUES(2,1,2,?1)", [bytes.into_inner()])
            .unwrap();
        let k = Key {
            generation: 1,
            z: 2,
            x: 1,
            y: 1,
        };
        assert_eq!(
            load(&c, k, false).unwrap().unwrap().pixels[0],
            Color32::from_rgb(22, 44, 66)
        );
        assert!(load(&c, k, true).unwrap().is_none());
        let k = Key {
            generation: 1,
            z: 1,
            x: 0,
            y: 0,
        };
        assert!(load(&c, k, false).unwrap().is_some());
    }
}
