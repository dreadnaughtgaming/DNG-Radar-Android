use crate::model::{Shared, now};
use serde_json::json;
use std::{collections::HashMap, sync::Arc, time::Duration};
#[derive(Default)]
pub(crate) struct Ais {
    parts: HashMap<String, (Vec<String>, f64)>,
}
fn bits(p: &str) -> Option<Vec<u8>> {
    let mut b = vec![];
    for c in p.bytes() {
        let mut v = c.checked_sub(48)?;
        if !((48..=87).contains(&c) || (96..=119).contains(&c)) {
            return None;
        }
        if v >= 40 {
            v -= 8
        }
        if v >= 64 {
            return None;
        }
        for i in (0..6).rev() {
            b.push((v >> i) & 1)
        }
    }
    Some(b)
}
fn unsigned(b: &[u8], p: usize, n: usize) -> u64 {
    b.get(p..p + n)
        .unwrap_or(&[])
        .iter()
        .fold(0, |v, c| (v << 1) | (*c as u64))
}
fn signed(b: &[u8], p: usize, n: usize) -> i64 {
    let v = unsigned(b, p, n) as i64;
    if v & (1i64 << (n - 1)) != 0 {
        v - (1i64 << n)
    } else {
        v
    }
}
fn text(b: &[u8], p: usize, n: usize) -> String {
    (0..n)
        .map(|i| {
            let v = unsigned(b, p + i * 6, 6) as u8;
            if v < 32 { (v + 64) as char } else { v as char }
        })
        .collect::<String>()
        .trim_matches(['@', ' '])
        .into()
}
impl Ais {
    #[cfg(test)]
    pub(crate) fn ingest(&mut self, line: &str, s: &Shared) {
        self.ingest_from(line, s, "ais")
    }
    pub(crate) fn ingest_from(&mut self, line: &str, s: &Shared, source: &str) {
        let Some(i) = line.find('!') else { return };
        let line = line[i..].trim();
        if !crate::nav::checksum(line) {
            return;
        }
        let p: Vec<&str> = line.split('*').next().unwrap().split(',').collect();
        if p.len() != 7 || (!p[0].ends_with("VDM") && !p[0].ends_with("VDO")) {
            return;
        }
        let (count, index) = (
            p[1].parse::<usize>().unwrap_or(0),
            p[2].parse::<usize>().unwrap_or(0),
        );
        if count == 0 || count > 9 || index == 0 || index > count {
            return;
        }
        let payload = if count == 1 {
            p[5].into()
        } else {
            self.parts.retain(|_, (_, t)| now() - *t < 10.);
            if self.parts.len() > 32 {
                self.parts.clear()
            }
            let k = format!("{}:{}:{}", p[0], p[3], p[4]);
            if index == 1 {
                self.parts
                    .insert(k.clone(), (vec![String::new(); count], now()));
            }
            let Some((parts, _)) = self.parts.get_mut(&k) else {
                return;
            };
            if parts.len() != count {
                return;
            }
            parts[index - 1] = p[5].into();
            if parts.iter().any(String::is_empty) {
                return;
            }
            let v = parts.join("");
            self.parts.remove(&k);
            v
        };
        let Some(b) = bits(&payload) else { return };
        if b.len() < 38 {
            return;
        }
        let kind = unsigned(&b, 0, 6);
        let mmsi = unsigned(&b, 8, 30).to_string();
        let mut state = s.state.lock().unwrap();
        if state.ais.len() >= 4096 && !state.ais.contains_key(&mmsi) {
            return;
        }
        let mut a = state
            .ais
            .get(&mmsi)
            .cloned()
            .unwrap_or_else(|| json!({"mmsi":mmsi}));
        a["received_time"] = json!(now());
        let offset = match kind {
            1..=3 if b.len() >= 168 => Some((61, 89, 50, 116, 128)),
            18 | 19 if b.len() >= 168 => Some((57, 85, 46, 112, 124)),
            _ => None,
        };
        if let Some((x, y, speed, course, heading)) = offset {
            if let Some(a) = a.as_object_mut() {
                for key in [
                    "navigation.speedOverGround",
                    "navigation.courseOverGroundTrue",
                    "navigation.headingTrue",
                ] {
                    a.remove(key);
                }
            }

            let lon = signed(&b, x, 28) as f64 / 600000.;
            let lat = signed(&b, y, 27) as f64 / 600000.;
            if lat.abs() > 90. || lon.abs() > 180. {
                s.quality.lock().unwrap().reject(
                    source,
                    "Validation",
                    Some(&crate::quality::Sample::position(lat, lon)),
                    "AIS position unavailable or outside bounds",
                    line,
                );
                return;
            }

            if lat.abs() <= 90. && lon.abs() <= 180. {
                a["navigation.position"] = json!({"latitude":lat,"longitude":lon});
                a["position_time"] = json!(now());
            }
            let speed = unsigned(&b, speed, 10);
            if speed < 1023 {
                a["navigation.speedOverGround"] = json!(speed as f64 / 10. * 0.514444);
            }
            let course = unsigned(&b, course, 12);
            if course < 3600 {
                a["navigation.courseOverGroundTrue"] = json!((course as f64 / 10.).to_radians());
            }
            let heading = unsigned(&b, heading, 9);
            if heading < 360 {
                a["navigation.headingTrue"] = json!((heading as f64).to_radians());
            }
        }
        if kind == 5 && b.len() >= 424 {
            a["name"] = json!(text(&b, 112, 20));
            a["classification"] = json!(unsigned(&b, 232, 8));
        }
        if kind == 24 && b.len() >= 160 && unsigned(&b, 38, 2) == 0 {
            a["name"] = json!(text(&b, 40, 20));
        }
        let mut samples = vec![];
        if offset.is_some() {
            if let (Some(lat), Some(lon)) = (
                a["navigation.position"]["latitude"].as_f64(),
                a["navigation.position"]["longitude"].as_f64(),
            ) {
                samples.push(crate::quality::Sample::position(lat, lon));
            }
            if let Some(v) = a["navigation.speedOverGround"].as_f64() {
                samples.push(crate::quality::Sample::scalar(
                    "speed.knots",
                    v / 0.514444,
                    "kn",
                ));
            }
        }
        if !s
            .quality
            .lock()
            .unwrap()
            .check(&format!("{source}/ais/{mmsi}"), &samples, now(), line)
        {
            return;
        }
        state.ais.insert(mmsi, a);
    }
}
fn line(s: &Shared, ais: &mut Ais, text: &str, ch: &str) {
    let id = if ch == "Serial" {
        "legacy-com"
    } else {
        "legacy-udp"
    };
    crate::sensors::ingest(s, ais, id, None, text);
}
pub fn serial(s: Arc<Shared>) {
    std::thread::spawn(move || {
        let mut port: Option<Box<dyn serialport::SerialPort>> = None;
        let mut key = String::new();
        let mut buffer = String::new();
        let mut retry = 0.;
        let mut ais = Ais::default();
        loop {
            if s.stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let c = s.config.lock().unwrap().clone();
            if !c.serial_enabled {
                port = None;
                key.clear();
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            let next = format!("{}:{}", c.serial_port, c.baud);
            if next != key {
                key = next;
                port = None;
                buffer.clear();
            }
            if port.is_none() {
                if now() < retry {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                match serialport::new(&c.serial_port, c.baud)
                    .timeout(Duration::from_millis(100))
                    .open()
                {
                    Ok(p) => {
                        port = Some(p);
                        s.log(
                            "Serial",
                            format!("Opened {} at {} 8N1", c.serial_port, c.baud),
                        );
                    }
                    Err(e) => {
                        s.log("Serial", e.to_string());
                        retry = now() + 3.;
                        continue;
                    }
                }
            }
            let mut b = [0; 2048];
            match port.as_mut().unwrap().read(&mut b) {
                Ok(n) => {
                    buffer.push_str(&String::from_utf8_lossy(&b[..n]));
                    while let Some(i) = buffer.find('\n') {
                        let text = buffer[..i].trim().to_owned();
                        buffer.drain(..=i);
                        line(&s, &mut ais, &text, "Serial");
                    }
                    if buffer.len() > 8192 {
                        buffer.clear()
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => {
                    s.log("Serial", e.to_string());
                    port = None;
                    retry = now() + 3.;
                }
            }
        }
    });
}
pub async fn udp(s: Arc<Shared>) {
    let c = s.config.lock().unwrap().clone();
    if !c.udp_enabled {
        return;
    }
    let socket = match tokio::net::UdpSocket::bind(("0.0.0.0", c.udp_port)).await {
        Ok(v) => v,
        Err(e) => {
            s.log("NMEA", e.to_string());
            return;
        }
    };
    let mut ais = Ais::default();
    let mut b = [0; 8192];
    loop {
        match socket.recv_from(&mut b).await {
            Ok((n, _)) => {
                for text in String::from_utf8_lossy(&b[..n]).lines() {
                    line(&s, &mut ais, text, "NMEA")
                }
            }
            Err(e) => {
                s.log("NMEA", e.to_string());
                break;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ais_checked() {
        let (s, _) = Shared::new(crate::model::Config::default());
        let body = "AIVDM,1,1,,A,15Muq?P0000G?t@E>4p@0?vN0<0l,0";
        let sum = body.bytes().fold(0, |a, b| a ^ b);
        Ais::default().ingest(&format!("!{body}*{sum:02X}"), &s);
        assert_eq!(s.state.lock().unwrap().ais.len(), 1);
    }
}
