use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
};
pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
pub fn dir() -> PathBuf {
    if let Some(p) = std::env::var_os("DNG_DATA_DIR") {
        return p.into();
    }
    if let Some(p) = crate::platform::data_dir() {
        return p;
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    let root = base.join("DirectNavigationGuidanceRust");
    if crate::role() == crate::Role::Client {
        root.join("Client")
    } else {
        root
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Output {
    pub enabled: bool,
    pub address: String,
    pub port: u16,
    pub adapter: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub key: String,
    pub listen: String,
    pub server_url: String,
    pub mayara_url: String,
    pub radar_id: String,
    pub managed: bool,
    pub interface: String,
    pub demo: bool,
    pub chart: String,
    pub serial_enabled: bool,
    pub serial_port: String,
    pub baud: u32,
    pub udp_enabled: bool,
    pub udp_port: u16,
    pub raw: Output,
    pub metadata: Output,
    pub sac: u8,
    pub sic: u8,
    pub inputs: Vec<crate::sensors::Input>,
    pub safety: crate::safety::SafetyConfig,
    pub fusion: crate::fusion::FusionConfig,
    pub alert_rules: Vec<crate::systems::Rule>,
    pub alerts_sound: bool,
    pub raw_radar_id: String,
    pub quality: crate::quality::QualityConfig,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            key: (0..32)
                .map(|_| format!("{:02x}", rand::random::<u8>()))
                .collect(),
            listen: "0.0.0.0:8765".into(),
            server_url: "http://127.0.0.1:8765".into(),
            mayara_url: "http://127.0.0.1:6502".into(),
            radar_id: String::new(),
            managed: false,
            interface: String::new(),
            demo: false,
            chart: String::new(),
            serial_enabled: false,
            serial_port: String::new(),
            baud: 115200,
            udp_enabled: true,
            udp_port: 10110,
            raw: Output {
                enabled: false,
                address: "239.192.0.10".into(),
                port: 55010,
                adapter: "0.0.0.0".into(),
            },
            metadata: Output {
                enabled: false,
                address: "239.192.0.11".into(),
                port: 55011,
                adapter: "0.0.0.0".into(),
            },
            sac: 0,
            sic: 1,
            inputs: vec![],
            safety: Default::default(),
            fusion: Default::default(),
            alert_rules: vec![],
            alerts_sound: true,
            raw_radar_id: String::new(),
            quality: Default::default(),
        }
    }
}
impl Config {
    pub fn load() -> Self {
        std::fs::read(dir().join("config.json"))
            .ok()
            .and_then(|v| serde_json::from_slice(&v).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> anyhow::Result<()> {
        self.validate()?;
        std::fs::create_dir_all(dir())?;
        let path = dir().join("config.json");
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
        }
        if path.exists() {
            std::fs::copy(&path, path.with_extension("bak"))?;
        }
        std::fs::rename(&temp, &path).or_else(|_| {
            std::fs::remove_file(&path)?;
            std::fs::rename(temp, path)
        })?;
        Ok(())
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.key.len() >= 16 && self.key.len() <= 256,
            "Connection key must contain 16–256 characters"
        );
        self.listen.parse::<std::net::SocketAddr>()?;
        for u in [&self.server_url, &self.mayara_url] {
            let u = reqwest::Url::parse(u)?;
            anyhow::ensure!(
                matches!(u.scheme(), "http" | "https")
                    && u.host_str().is_some()
                    && u.username().is_empty(),
                "Invalid HTTP URL"
            );
        }
        for o in [&self.raw, &self.metadata] {
            anyhow::ensure!(
                o.address.parse::<std::net::Ipv4Addr>()?.is_multicast(),
                "Use an IPv4 multicast address"
            );
            o.adapter.parse::<std::net::Ipv4Addr>()?;
            anyhow::ensure!(o.port >= 1024, "Invalid output port");
        }
        anyhow::ensure!(
            [4800, 9600, 19200, 38400, 57600, 115200, 230400].contains(&self.baud),
            "Unsupported baud rate"
        );
        anyhow::ensure!(
            !self.serial_enabled || !self.serial_port.trim().is_empty(),
            "Choose a COM port"
        );
        anyhow::ensure!(
            self.inputs.len() <= 32,
            "At most 32 sensor inputs are supported"
        );
        let mut ids = std::collections::HashSet::new();
        let mut listeners = std::collections::HashSet::new();
        for input in &self.inputs {
            input.validate()?;
            anyhow::ensure!(ids.insert(input.id.clone()), "Duplicate sensor ID");
            if input.enabled
                && matches!(
                    input.transport,
                    crate::sensors::Transport::Udp | crate::sensors::Transport::TcpListen
                )
            {
                let key = format!("{:?}:{}:{}", input.transport, input.address, input.port);
                anyhow::ensure!(listeners.insert(key), "Duplicate sensor listener");
                if self.udp_enabled && input.transport == crate::sensors::Transport::Udp {
                    anyhow::ensure!(
                        input.port != self.udp_port,
                        "Sensor UDP conflicts with legacy UDP input"
                    );
                }
            }
        }
        self.quality.validate()?;
        self.safety.validate()?;
        self.fusion.validate()?;
        anyhow::ensure!(self.alert_rules.len() <= 64, "At most 64 alert rules");
        let mut rules = std::collections::HashSet::new();
        for rule in &self.alert_rules {
            rule.validate()?;
            anyhow::ensure!(rules.insert(rule.id.clone()), "Duplicate alert rule ID");
        }
        Ok(())
    }
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
pub struct Own {
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub speed: Option<f64>,
    pub course: Option<f64>,
    pub heading: Option<f64>,
    pub fix_time: f64,
    pub motion_time: f64,
    pub heading_time: f64,
    pub invalid: bool,
    pub status: String,
    pub age: f64,
    pub orientation: Option<f64>,
    pub estimated_heading: bool,
    #[serde(default)]
    pub position_source: String,
    #[serde(default)]
    pub heading_source: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Marker {
    #[serde(default)]
    pub radar_id: String,
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    pub classification: String,
    pub shared: bool,
    pub track: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub demo_position: Option<[f64; 2]>,
    #[serde(default)]
    pub radar_id: String,
    #[serde(default)]
    pub radars: BTreeMap<String, RadarState>,
    pub protocol: String,
    pub status: String,
    pub online: bool,
    pub radar: String,
    pub controls: Value,
    pub caps: Value,
    pub own: Own,
    pub tracks: BTreeMap<String, Value>,
    pub ais: BTreeMap<String, Value>,
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub acquisitions: BTreeMap<String, crate::acquisition::Acquisition>,
    pub last_video: f64,
    pub raw_enabled: bool,
    pub metadata_enabled: bool,
    pub raw_skipped: u64,
    #[serde(default)]
    pub radar_epoch: u64,
    #[serde(default)]
    pub contacts: Vec<crate::fusion::Contact>,
    #[serde(default)]
    pub sensors: Vec<crate::sensors::SensorStatus>,
    #[serde(default)]
    pub measurements: BTreeMap<String, crate::sensors::Reading>,
    #[serde(default)]
    pub alerts: Vec<crate::systems::Alert>,
    #[serde(default)]
    pub safety: crate::safety::SafetyState,
}
impl Default for State {
    fn default() -> Self {
        Self {
            demo_position: None,
            protocol: "DNG-RUST/3".into(),
            radar_id: String::new(),
            radars: BTreeMap::new(),
            status: "Not connected".into(),
            online: false,
            radar: "Navico HALO".into(),
            controls: json!({}),
            caps: json!({}),
            own: Own::default(),
            tracks: BTreeMap::new(),
            ais: BTreeMap::new(),
            markers: vec![],
            acquisitions: BTreeMap::new(),
            last_video: 0.,
            raw_enabled: false,
            metadata_enabled: false,
            raw_skipped: 0,
            radar_epoch: 0,
            contacts: vec![],
            sensors: vec![],
            measurements: BTreeMap::new(),
            alerts: vec![],
            safety: Default::default(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct RadarState {
    pub id: String,
    pub name: String,
    pub status: String,
    pub online: bool,
    pub epoch: u64,
    pub controls: Value,
    pub caps: Value,
    pub tracks: BTreeMap<String, Value>,
    pub contacts: Vec<crate::fusion::Contact>,
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub acquisitions: BTreeMap<String, crate::acquisition::Acquisition>,
    pub last_video: f64,
}
impl State {
    pub fn view(&self, id: &str) -> Self {
        let mut s = self.clone();
        if let Some(r) = self.radars.get(id) {
            s.radar_id = id.into();
            s.radar = r.name.clone();
            s.status = r.status.clone();
            s.online = r.online;
            s.radar_epoch = r.epoch;
            s.controls = r.controls.clone();
            s.caps = r.caps.clone();
            s.tracks = r.tracks.clone();
            s.contacts = r.contacts.clone();
            s.markers = r.markers.clone();
            s.acquisitions = r.acquisitions.clone();
            s.last_video = r.last_video;
        } else if !id.is_empty() && id != self.radar_id {
            s.radar_id = id.into();
            s.radar = id.into();
            s.online = false;
            s.status = "Selected antenna unavailable".into();
            s.caps = json!({});
            s.controls = json!({});
            s.tracks.clear();
            s.contacts.clear();
            s.markers.clear();
            s.acquisitions.clear();
            s.last_video = 0.;
        }
        s
    }
}
pub struct Shared {
    pub config: Mutex<Config>,
    pub state: Mutex<State>,
    pub nav: Arc<Mutex<crate::nav::Navigator>>,
    pub context: Mutex<String>,
    pub logs: Mutex<BTreeMap<String, VecDeque<String>>>,
    pub video: tokio::sync::broadcast::Sender<Vec<u8>>,
    pub commands: tokio::sync::mpsc::Sender<Value>,
    pub stop: Arc<std::sync::atomic::AtomicBool>,
    pub hub: Arc<Mutex<crate::sensors::Hub>>,
    pub quality: Arc<Mutex<crate::quality::Engine>>,
    pub radars: Mutex<BTreeMap<String, Arc<Shared>>>,
    pub system_commands: Mutex<VecDeque<Value>>,
    pub operator_notice: Mutex<Option<String>>,
}
impl Shared {
    pub fn new(c: Config) -> (Arc<Self>, tokio::sync::mpsc::Receiver<Value>) {
        let (video, _) = tokio::sync::broadcast::channel(2048);
        let (commands, rx) = tokio::sync::mpsc::channel(128);
        let mut hub = crate::sensors::Hub::default();
        hub.configure_virtual(&c);
        (
            Arc::new(Self {
                quality: Arc::new(Mutex::new(crate::quality::Engine::new(c.quality.clone()))),
                radars: Mutex::new(BTreeMap::new()),
                config: Mutex::new(c),
                state: Mutex::new(State::default()),
                nav: Arc::new(Mutex::new(crate::nav::Navigator::default())),
                context: Mutex::new("vessels.self".into()),
                logs: Mutex::new(BTreeMap::new()),
                video,
                commands,
                stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                hub: Arc::new(Mutex::new(hub)),
                system_commands: Mutex::new(VecDeque::new()),
                operator_notice: Mutex::new(None),
            }),
            rx,
        )
    }
    pub fn child(parent: &Arc<Self>, c: Config) -> Arc<Self> {
        let (child, _) = Self::new(c);
        let mut child = Arc::try_unwrap(child).ok().unwrap();
        child.nav = parent.nav.clone();
        child.hub = parent.hub.clone();
        child.quality = parent.quality.clone();
        child.stop = parent.stop.clone();
        Arc::new(child)
    }
    pub fn target(self: &Arc<Self>, id: &str) -> Option<Arc<Self>> {
        if id.is_empty() {
            let default = self.config.lock().unwrap().radar_id.clone();
            let rs = self.radars.lock().unwrap();
            rs.get(&default)
                .or_else(|| rs.values().next())
                .cloned()
                .or_else(|| Some(self.clone()))
        } else {
            self.radars
                .lock()
                .unwrap()
                .get(id)
                .cloned()
                .or_else(|| (self.state.lock().unwrap().radar_id == id).then(|| self.clone()))
        }
    }
    pub fn log(&self, ch: &str, msg: impl AsRef<str>) {
        let mut logs = self.logs.lock().unwrap();
        let q = logs.entry(ch.into()).or_default();
        for l in msg.as_ref().lines() {
            q.push_back(format!(
                "{} {}",
                chrono::Utc::now().format("%H:%M:%S"),
                l.chars().take(2000).collect::<String>()
            ));
            while q.len() > 400 {
                q.pop_front();
            }
        }
    }
    pub fn snapshot(&self) -> State {
        let own = self.nav.lock().unwrap().snapshot(now());
        let mut locked = self.state.lock().unwrap();
        crate::acquisition::update(&mut locked, &own, now());
        let tracks = locked.tracks.clone();
        for m in &mut locked.markers {
            if let Some(id) = &m.track
                && let Some(t) = tracks.get(id)
                && now() - t["received_time"].as_f64().unwrap_or(0.) <= 15.
            {
                if let Some((a, b)) = track_position(t, &own) {
                    m.lat = a;
                    m.lon = b;
                }
            }
        }
        let mut s = locked.clone();
        drop(locked);
        s.own = own.clone();
        let c = self.config.lock().unwrap();
        let default = c.radar_id.clone();
        s.radars = self
            .radars
            .lock()
            .unwrap()
            .iter()
            .map(|(id, r)| {
                let mut v = r.state.lock().unwrap();
                crate::acquisition::update(&mut v, &own, now());
                {
                    let State {
                        tracks, markers, ..
                    } = &mut *v;
                    for m in markers {
                        if let Some(t) = m.track.as_ref().and_then(|id| tracks.get(id)) {
                            if now() - t["received_time"].as_f64().unwrap_or(0.) <= 15. {
                                if let Some((a, b)) = track_position(t, &own) {
                                    m.lat = a;
                                    m.lon = b;
                                }
                            }
                        }
                    }
                }
                (
                    id.clone(),
                    RadarState {
                        id: id.clone(),
                        name: v.radar.clone(),
                        status: v.status.clone(),
                        online: v.online,
                        epoch: v.radar_epoch,
                        controls: v.controls.clone(),
                        caps: v.caps.clone(),
                        tracks: v.tracks.clone(),
                        contacts: v.contacts.clone(),
                        markers: v.markers.clone(),
                        acquisitions: v.acquisitions.clone(),
                        last_video: v.last_video,
                    },
                )
            })
            .collect();
        if let Some(id) = s
            .radars
            .get_key_value(&default)
            .or_else(|| s.radars.iter().next())
            .map(|(id, _)| id.clone())
        {
            s = s.view(&id);
        }
        s.raw_enabled = c.raw.enabled;
        s.metadata_enabled = c.metadata.enabled;
        s
    }
    pub fn status(&self, msg: impl Into<String>) {
        let m = msg.into();
        let mut s = self.state.lock().unwrap();
        if s.status != m {
            self.log("Network", &m);
            s.status = m;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_antenna_never_borrows_another_radar() {
        let mut s = State::default();
        s.radar_id = "A".into();
        s.online = true;
        s.tracks.insert("r1".into(), json!({}));
        let missing = s.view("B");
        assert!(!missing.online);
        assert!(missing.tracks.is_empty());
        assert_eq!(missing.radar_id, "B");
    }
    #[test]
    fn child_marker_follows_its_own_radar_in_metadata() {
        let (root, _) = Shared::new(Config::default());
        let child = Shared::child(&root, Config::default());
        {
            let mut s = child.state.lock().unwrap();
            s.radar_id = "A".into();
            s.tracks.insert(
                "r1".into(),
                json!({"position":{"latitude":52.01,"longitude":4.02},"received_time":now()}),
            );
            s.markers.push(Marker {
                radar_id: "A".into(),
                id: "m".into(),
                lat: 0.,
                lon: 0.,
                label: "test".into(),
                classification: "unknown".into(),
                shared: true,
                track: Some("r1".into()),
            });
        }
        root.radars.lock().unwrap().insert("A".into(), child);
        let s = root.snapshot();
        assert_eq!(s.radars["A"].markers[0].lat, 52.01);
        assert_eq!(s.markers[0].lon, 4.02);
    }
    #[test]
    fn reject_bad_outputs() {
        let mut c = Config::default();
        assert!(c.validate().is_ok());
        c.raw.address = "127.0.0.1".into();
        assert!(c.validate().is_err());
        c = Config::default();
        c.serial_enabled = true;
        assert!(c.validate().is_err());
    }
    #[test]
    fn unique_keys() {
        assert_ne!(Config::default().key, Config::default().key);
    }
}

pub fn track_position(t: &Value, own: &Own) -> Option<(f64, f64)> {
    let p = t.get("position").unwrap_or(t);
    if let (Some(a), Some(b)) = (
        p["latitude"].as_f64().or(p["lat"].as_f64()),
        p["longitude"].as_f64().or(p["lon"].as_f64()),
    ) {
        return Some((a, b));
    }
    Some(crate::nav::destination(
        own.lat?,
        own.lon?,
        p["bearing"].as_f64()?.to_degrees(),
        p["distance"].as_f64()?,
    ))
}
