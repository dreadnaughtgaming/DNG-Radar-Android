//! Source-aware NMEA routing. Each SEU channel has its own identity and parser.
use crate::{
    input::Ais,
    model::{Shared, now},
    nav::Navigator,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    net::{TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Transport {
    Serial,
    TcpClient,
    TcpListen,
    Udp,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Role {
    Mixed,
    Navigation,
    Compass,
    Depth,
    Ais,
    Auxiliary,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Input {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub transport: Transport,
    pub address: String,
    pub port: u16,
    pub serial_port: String,
    pub baud: u32,
    pub role: Role,
    pub priority: u16,
    pub timeout_s: f64,
    pub required: bool,
    pub seu_unit: String,
    pub seu_channel: String,
}
impl Default for Input {
    fn default() -> Self {
        Self {
            id: format!("sensor-{:08x}", rand::random::<u32>()),
            name: "New sensor / SEU channel".into(),
            enabled: false,
            transport: Transport::TcpClient,
            address: "192.168.1.50".into(),
            port: 10111,
            serial_port: "COM4".into(),
            baud: 115200,
            role: Role::Mixed,
            priority: 10,
            timeout_s: 5.,
            required: false,
            seu_unit: String::new(),
            seu_channel: String::new(),
        }
    }
}
impl Input {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.id.is_empty()
                && self.id.len() <= 80
                && self
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
            "Invalid sensor ID"
        );
        anyhow::ensure!(
            !self.id.starts_with("legacy-") && self.id != "mayara",
            "Sensor ID is reserved"
        );
        anyhow::ensure!(
            self.name.len() <= 120 && self.seu_unit.len() <= 80 && self.seu_channel.len() <= 80,
            "Sensor labels are too long"
        );
        anyhow::ensure!(
            self.timeout_s.is_finite() && (1.0..=300.).contains(&self.timeout_s),
            "Sensor freshness must be 1–300 seconds"
        );
        if self.enabled {
            match self.transport {
                Transport::Serial => {
                    anyhow::ensure!(!self.serial_port.trim().is_empty(), "Choose a serial port");
                    anyhow::ensure!(
                        [4800, 9600, 19200, 38400, 57600, 115200, 230400].contains(&self.baud),
                        "Unsupported sensor baud rate"
                    );
                }
                _ => {
                    anyhow::ensure!(self.port >= 1024, "Sensor port must be 1024–65535");
                    anyhow::ensure!(
                        !self.address.trim().is_empty()
                            && self.address.len() <= 253
                            && !self.address.contains(['/', '\n', '\r', '\0']),
                        "Invalid sensor host/address"
                    );
                    if self.transport != Transport::TcpClient {
                        self.address.parse::<std::net::IpAddr>()?;
                    }
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reading {
    pub value: f64,
    pub unit: String,
    pub timestamp: f64,
    pub source: String,
    pub sentence: String,
    pub offset_m: Option<f64>,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct SensorStatus {
    pub id: String,
    pub name: String,
    pub role: String,
    pub transport: String,
    pub enabled: bool,
    pub required: bool,
    pub priority: u16,
    pub health: String,
    pub age_s: Option<f64>,
    pub valid_lines: u64,
    pub invalid_lines: u64,
    pub last_error: String,
    pub seu_unit: String,
    pub seu_channel: String,
    pub properties: Vec<String>,
}
struct Record {
    cfg: Input,
    epoch: u64,
    created: f64,
    last: f64,
    valid: u64,
    invalid: u64,
    error: String,
    nav: Navigator,
    values: BTreeMap<String, Reading>,
}
impl Record {
    fn new(cfg: Input, epoch: u64, t: f64) -> Self {
        Self {
            cfg,
            epoch,
            created: t,
            last: 0.,
            valid: 0,
            invalid: 0,
            error: String::new(),
            nav: Navigator::default(),
            values: BTreeMap::new(),
        }
    }
}
#[derive(Default)]
pub struct Hub {
    records: BTreeMap<String, Record>,
    last_position: Option<(String, f64)>,
}
fn virtual_input(id: &str, name: &str, enabled: bool) -> Input {
    Input {
        id: id.into(),
        name: name.into(),
        enabled,
        priority: 100,
        timeout_s: 5.,
        role: Role::Mixed,
        ..Input::default()
    }
}
impl Hub {
    pub fn configure_virtual(&mut self, c: &crate::model::Config) {
        for input in [
            virtual_input("legacy-com", "Legacy COM input", c.serial_enabled),
            virtual_input("legacy-udp", "Legacy UDP input", c.udp_enabled),
            Input {
                priority: 200,
                ..virtual_input("mayara", "Mayara navigation", !c.demo)
            },
        ] {
            self.records
                .entry(input.id.clone())
                .and_modify(|r| r.cfg = input.clone())
                .or_insert_with(|| Record::new(input, 0, now()));
        }
    }
    fn register(&mut self, input: Input, epoch: u64) {
        self.records
            .insert(input.id.clone(), Record::new(input, epoch, now()));
    }
    pub fn disable(&mut self, id: &str) {
        if let Some(r) = self.records.get_mut(id) {
            r.cfg.enabled = false;
        }
    }
    pub fn error(&mut self, id: &str, epoch: u64, text: String) {
        if let Some(r) = self.records.get_mut(id)
            && r.epoch == epoch
        {
            r.error = text;
        }
    }
    pub fn navigation(&mut self, path: &str, value: &serde_json::Value, t: f64) {
        let r = self.records.entry("mayara".into()).or_insert_with(|| {
            Record::new(
                Input {
                    priority: 200,
                    ..virtual_input("mayara", "Mayara navigation", true)
                },
                0,
                t,
            )
        });
        if !r.cfg.enabled {
            return;
        }
        r.last = now();
        r.valid += 1;
        match path {
            "navigation.position" => {
                if let (Some(a), Some(b)) =
                    (value["latitude"].as_f64(), value["longitude"].as_f64())
                {
                    r.nav.fix(a, b, t);
                } else {
                    r.nav.own.invalid = true;
                }
            }
            "navigation.headingTrue" => {
                if let Some(v) = value.as_f64().filter(|v| v.is_finite()) {
                    r.nav.own.heading = Some(v.to_degrees().rem_euclid(360.));
                    r.nav.own.heading_time = t;
                }
            }
            "navigation.speedOverGround" => {
                if let Some(v) = value.as_f64().filter(|v| v.is_finite() && *v >= 0.) {
                    r.nav.own.speed = Some(v);
                    r.nav.own.motion_time = t;
                }
            }
            "navigation.courseOverGroundTrue" => {
                if let Some(v) = value.as_f64().filter(|v| v.is_finite()) {
                    r.nav.own.course = Some(v.to_degrees().rem_euclid(360.));
                    r.nav.own.motion_time = t;
                }
            }
            _ => {}
        }
    }
    pub fn compose(&mut self, nav: &mut Navigator, t: f64) {
        let mut records: Vec<&Record> = self.records.values().filter(|r| r.cfg.enabled).collect();
        records.sort_by_key(|r| (r.cfg.priority, r.cfg.id.clone()));
        let position = records.iter().copied().find(|r| {
            !r.nav.own.invalid
                && r.nav.own.lat.is_some()
                && t - r.nav.own.fix_time <= r.cfg.timeout_s
        });
        if let Some(r) = position {
            let n = &r.nav.own;
            let tag = (r.cfg.id.clone(), n.fix_time);
            if self.last_position.as_ref() != Some(&tag) {
                if n.motion_time >= n.fix_time - r.cfg.timeout_s {
                    nav.own.speed = n.speed;
                    nav.own.course = n.course;
                    nav.own.motion_time = n.motion_time;
                }
                nav.fix(n.lat.unwrap(), n.lon.unwrap(), n.fix_time);
                nav.own.position_source = r.cfg.id.clone();
                self.last_position = Some(tag);
            }
        } else if records
            .iter()
            .any(|r| r.nav.own.invalid && r.cfg.id == nav.own.position_source)
        {
            nav.own.invalid = true;
        }
        let heading = records.iter().copied().find(|r| {
            r.nav.own.heading.is_some() && t - r.nav.own.heading_time <= r.cfg.timeout_s.min(5.)
        });
        if let Some(r) = heading {
            nav.own.heading = r.nav.own.heading;
            nav.own.heading_time = r.nav.own.heading_time;
            nav.own.heading_source = r.cfg.id.clone();
        } else {
            nav.own.heading = None;
            nav.own.heading_time = 0.;
            nav.own.heading_source.clear();
        }
    }
    pub fn snapshot(&self, t: f64) -> (Vec<SensorStatus>, BTreeMap<String, Reading>) {
        let mut statuses = vec![];
        let mut best: BTreeMap<String, (u16, Reading)> = BTreeMap::new();
        for r in self.records.values() {
            let age = (r.last > 0.).then_some((t - r.last).max(0.));
            let health = if !r.cfg.enabled {
                "Disabled"
            } else if r.last == 0. {
                if t - r.created < r.cfg.timeout_s {
                    "Waiting"
                } else {
                    "No data"
                }
            } else if age.unwrap() > r.cfg.timeout_s {
                "Stale"
            } else {
                "Online"
            };
            statuses.push(SensorStatus {
                id: r.cfg.id.clone(),
                name: r.cfg.name.clone(),
                role: format!("{:?}", r.cfg.role),
                transport: format!("{:?}", r.cfg.transport),
                enabled: r.cfg.enabled,
                required: r.cfg.required,
                priority: r.cfg.priority,
                health: health.into(),
                age_s: age,
                valid_lines: r.valid,
                invalid_lines: r.invalid,
                last_error: r.error.clone(),
                seu_unit: r.cfg.seu_unit.clone(),
                seu_channel: r.cfg.seu_channel.clone(),
                properties: r.values.keys().cloned().collect(),
            });
            if r.cfg.enabled {
                for (k, v) in &r.values {
                    if t - v.timestamp <= r.cfg.timeout_s && v.value.is_finite() {
                        let replace = best.get(k).is_none_or(|(p, old)| {
                            r.cfg.priority < *p
                                || (r.cfg.priority == *p && v.timestamp > old.timestamp)
                        });
                        if replace {
                            best.insert(k.clone(), (r.cfg.priority, v.clone()));
                        }
                    }
                }
            }
        }
        let mut values: BTreeMap<String, Reading> =
            best.into_iter().map(|(k, (_, v))| (k, v)).collect();
        for r in self.records.values().filter(|r| r.cfg.enabled) {
            for (k, v) in &r.values {
                if t - v.timestamp <= r.cfg.timeout_s {
                    values.insert(format!("{}::{}", r.cfg.id, k), v.clone());
                }
            }
        }
        (statuses, values)
    }
}
fn property(
    r: &mut Record,
    key: &str,
    value: f64,
    unit: &str,
    stamp: f64,
    sentence: &str,
    offset: Option<f64>,
) {
    if value.is_finite() && r.values.len() < 64 {
        r.values.insert(
            key.into(),
            Reading {
                value,
                unit: unit.into(),
                timestamp: stamp,
                source: r.cfg.id.clone(),
                sentence: sentence.into(),
                offset_m: offset,
            },
        );
    }
}
pub fn ingest(s: &Shared, ais: &mut Ais, id: &str, epoch: Option<u64>, line: &str) {
    let mut hub = s.hub.lock().unwrap();
    let Some(r) = hub.records.get_mut(id) else {
        return;
    };
    if !r.cfg.enabled || epoch.is_some_and(|v| v != r.epoch) {
        return;
    }
    s.quality.lock().unwrap().receive(id, now());
    let Some(start) = line.find(['$', '!']) else {
        r.invalid += 1;
        s.quality.lock().unwrap().reject(
            id,
            "Validation",
            None,
            "Missing NMEA sentence prefix",
            line,
        );
        return;
    };
    let line = line[start..].trim();
    let valid = crate::nav::checksum(line);

    if !valid {
        r.invalid += 1;
        s.quality.lock().unwrap().reject(
            id,
            "Validation",
            None,
            "NMEA checksum missing or invalid",
            line,
        );
        return;
    }
    if !line.starts_with('!') {
        let samples = match crate::quality::nmea_samples(line) {
            Ok(v) => v,
            Err(e) => {
                r.invalid += 1;
                if e.contains("invalid fix") {
                    r.nav.own.invalid = true;
                }
                s.quality
                    .lock()
                    .unwrap()
                    .reject(id, "Validation", None, e, line);
                return;
            }
        };
        if !s.quality.lock().unwrap().check(id, &samples, now(), line) {
            r.invalid += 1;
            return;
        }
    }
    r.last = now();
    r.valid += 1;
    r.error.clear();
    if line.starts_with('!') {
        let role = r.cfg.role;
        drop(hub);
        if matches!(role, Role::Mixed | Role::Ais) {
            ais.ingest_from(line, s, id);
        }
        return;
    }
    let body = line[1..].split('*').next().unwrap_or("");
    let p: Vec<&str> = body.split(',').collect();
    let k = p[0].get(p[0].len().saturating_sub(3)..).unwrap_or("");
    let t = now();
    let num = |i: usize| {
        p.get(i)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    if matches!(r.cfg.role, Role::Mixed | Role::Navigation | Role::Compass) {
        let allowed = r.cfg.role != Role::Compass || k == "HDT";
        if allowed {
            r.nav.nmea(line, t);
        }
    }
    if matches!(r.cfg.role, Role::Mixed | Role::Depth | Role::Auxiliary) {
        match k {
            "DPT" => {
                if let Some(d) = num(1).filter(|v| *v >= 0. && *v < 12000.) {
                    property(r, "depth.transducer_m", d, "m", t, k, num(2));
                }
            }
            "DBT" => {
                let d = if p.get(4) == Some(&"M") { num(3) } else { None }.or_else(|| {
                    if p.get(2) == Some(&"f") {
                        num(1).map(|v| v * 0.3048)
                    } else {
                        None
                    }
                });
                if let Some(d) = d.filter(|v| *v >= 0. && *v < 12000.) {
                    property(r, "depth.transducer_m", d, "m", t, k, None);
                }
            }
            "MTW" if p.get(2) == Some(&"C") => {
                if let Some(v) = num(1) {
                    property(r, "temperature.water_c", v, "°C", t, k, None);
                }
            }
            "MWV" if p.get(5) == Some(&"A") => {
                if let Some(v) = num(3) {
                    let speed = match p.get(4).copied() {
                        Some("N") => Some(v * 0.514444),
                        Some("K") => Some(v / 3.6),
                        Some("M") => Some(v),
                        _ => None,
                    };
                    if let Some(v) = speed.filter(|v| *v >= 0.) {
                        property(r, "wind.speed_mps", v, "m/s", t, k, None);
                    }
                }
            }
            "ROT" if p.get(2) == Some(&"A") => {
                if let Some(v) = num(1) {
                    property(r, "turn.rate_deg_s", v / 60., "°/s", t, k, None);
                }
            }
            "VHW" => {
                if let Some(v) = num(5) {
                    property(r, "speed.water_mps", v * 0.514444, "m/s", t, k, None);
                }
            }
            "XDR" => {
                for f in p[1..].chunks(4) {
                    if f.len() != 4 {
                        continue;
                    }
                    if let Ok(v) = f[1].parse::<f64>() {
                        let key = match (f[0], f[2]) {
                            ("U", "V") => "voltage.volts",
                            ("C", "C") => "temperature.c",
                            ("P", "B") => "pressure.bar",
                            _ => continue,
                        };
                        property(r, key, v, f[2], t, k, None);
                    }
                }
            }
            _ => {}
        }
    }
}
struct Worker {
    input: Input,
    stop: Arc<AtomicBool>,
}
#[derive(Default)]
pub struct Workers {
    items: BTreeMap<String, Worker>,
    epoch: u64,
}
impl Workers {
    pub fn sync(&mut self, s: &Arc<Shared>, inputs: &[Input]) {
        let ids: Vec<String> = self.items.keys().cloned().collect();
        for id in ids {
            let unchanged = inputs
                .iter()
                .any(|i| i.enabled && i.id == id && *i == self.items[&id].input);
            if !unchanged {
                self.items
                    .remove(&id)
                    .unwrap()
                    .stop
                    .store(true, Ordering::Relaxed);
                s.hub.lock().unwrap().disable(&id);
            }
        }
        s.hub.lock().unwrap().records.retain(|id, _| {
            id.starts_with("legacy-") || id == "mayara" || inputs.iter().any(|i| &i.id == id)
        });
        for input in inputs {
            if self.items.contains_key(&input.id) {
                continue;
            }
            if !input.enabled {
                s.hub
                    .lock()
                    .unwrap()
                    .records
                    .entry(input.id.clone())
                    .and_modify(|r| r.cfg = input.clone())
                    .or_insert_with(|| Record::new(input.clone(), 0, now()));
                continue;
            }
            self.epoch += 1;
            let epoch = self.epoch;
            s.hub.lock().unwrap().register(input.clone(), epoch);
            let stop = Arc::new(AtomicBool::new(false));
            let (s2, i, flag) = (s.clone(), input.clone(), stop.clone());
            std::thread::spawn(move || worker(s2, i, epoch, flag));
            self.items.insert(
                input.id.clone(),
                Worker {
                    input: input.clone(),
                    stop,
                },
            );
        }
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        for w in self.items.values() {
            w.stop.store(true, Ordering::Relaxed);
        }
    }
}
fn read_stream<R: Read>(
    stream: &mut R,
    s: &Shared,
    i: &Input,
    e: u64,
    stop: &AtomicBool,
    ais: &mut Ais,
) -> std::io::Result<()> {
    let mut buffer = String::new();
    let mut bytes = [0u8; 4096];
    while !stop.load(Ordering::Relaxed) && !s.stop.load(Ordering::Relaxed) {
        match stream.read(&mut bytes) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "Sensor stream closed",
                ));
            }
            Ok(n) => {
                buffer.push_str(&String::from_utf8_lossy(&bytes[..n]));
                while let Some(p) = buffer.find('\n') {
                    let line = buffer[..p].trim().to_owned();
                    buffer.drain(..=p);
                    ingest(s, ais, &i.id, Some(e), &line);
                }
                if buffer.len() > 8192 {
                    buffer.clear();
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
fn worker(s: Arc<Shared>, i: Input, e: u64, stop: Arc<AtomicBool>) {
    let mut ais = Ais::default();
    while !stop.load(Ordering::Relaxed) && !s.stop.load(Ordering::Relaxed) {
        let result = (|| -> anyhow::Result<()> {
            s.log(
                "Sensors",
                format!("Connecting {} ({:?})", i.name, i.transport),
            );
            match i.transport {
                Transport::Serial => {
                    let mut port = serialport::new(&i.serial_port, i.baud)
                        .timeout(Duration::from_millis(200))
                        .open()?;
                    read_stream(&mut port, &s, &i, e, &stop, &mut ais)?;
                }
                Transport::TcpClient => {
                    use std::net::ToSocketAddrs;
                    let address = (i.address.as_str(), i.port)
                        .to_socket_addrs()?
                        .next()
                        .ok_or_else(|| anyhow::anyhow!("No sensor address"))?;
                    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
                    stream.set_read_timeout(Some(Duration::from_millis(200)))?;
                    read_stream(&mut stream, &s, &i, e, &stop, &mut ais)?;
                }
                Transport::TcpListen => {
                    let listener = TcpListener::bind((i.address.as_str(), i.port))?;
                    listener.set_nonblocking(true)?;
                    while !stop.load(Ordering::Relaxed) && !s.stop.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                stream.set_read_timeout(Some(Duration::from_millis(200)))?;
                                if let Err(error) =
                                    read_stream(&mut stream, &s, &i, e, &stop, &mut ais)
                                {
                                    s.log("Sensors", format!("{}: {error}", i.name));
                                }
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(100))
                            }
                            Err(error) => return Err(error.into()),
                        }
                    }
                }
                Transport::Udp => {
                    let socket = UdpSocket::bind((i.address.as_str(), i.port))?;
                    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
                    let mut bytes = [0u8; 8192];
                    while !stop.load(Ordering::Relaxed) && !s.stop.load(Ordering::Relaxed) {
                        match socket.recv_from(&mut bytes) {
                            Ok((n, _)) => {
                                for line in String::from_utf8_lossy(&bytes[..n]).lines() {
                                    ingest(&s, &mut ais, &i.id, Some(e), line)
                                }
                            }
                            Err(error)
                                if matches!(
                                    error.kind(),
                                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                                ) => {}
                            Err(error) => return Err(error.into()),
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            s.hub.lock().unwrap().error(&i.id, e, error.to_string());
            s.log("Sensors", format!("{}: {error}", i.name));
        }
        for _ in 0..20 {
            if stop.load(Ordering::Relaxed) || s.stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sentence(b: &str) -> String {
        format!("${b}*{:02X}", b.bytes().fold(0, |a, b| a ^ b))
    }
    #[test]
    fn depth_is_source_aware() {
        let (s, _) = Shared::new(crate::model::Config::default());
        let i = Input {
            id: "depth1".into(),
            enabled: true,
            role: Role::Depth,
            ..Default::default()
        };
        s.hub.lock().unwrap().register(i, 1);
        ingest(
            &s,
            &mut Ais::default(),
            "depth1",
            Some(1),
            &sentence("SDDPT,7.5,-1.2"),
        );
        let (_, v) = s.hub.lock().unwrap().snapshot(now());
        assert_eq!(v["depth.transducer_m"].value, 7.5);
        assert_eq!(v["depth.transducer_m"].offset_m, Some(-1.2));
        ingest(
            &s,
            &mut Ais::default(),
            "depth1",
            Some(0),
            &sentence("SDDPT,99.0,0"),
        );
        assert_eq!(
            s.hub.lock().unwrap().snapshot(now()).1["depth.transducer_m"].value,
            7.5
        );
    }
    #[test]
    fn priority_then_fallback() {
        let mut h = Hub::default();
        for (id, p) in [("main", 10), ("backup", 20)] {
            h.register(
                Input {
                    id: id.into(),
                    enabled: true,
                    priority: p,
                    ..Default::default()
                },
                1,
            );
        }
        h.records.get_mut("main").unwrap().nav.fix(52., 4., 100.);
        h.records.get_mut("backup").unwrap().nav.fix(53., 4., 104.);
        let mut n = Navigator::default();
        h.compose(&mut n, 104.);
        assert_eq!(n.own.lat, Some(52.));
        h.compose(&mut n, 106.);
        assert_eq!(n.own.lat, Some(53.));
        h.compose(&mut n, 112.);
        assert_eq!(n.own.fix_time, 104.);
    }
}
