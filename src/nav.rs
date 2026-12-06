use crate::model::Own;
use geographiclib_rs::{DirectGeodesic, Geodesic, InverseGeodesic};
fn geodesic() -> &'static Geodesic {
    static GEO: std::sync::OnceLock<Geodesic> = std::sync::OnceLock::new();
    GEO.get_or_init(Geodesic::wgs84)
}
pub fn destination(a: f64, b: f64, t: f64, d: f64) -> (f64, f64) {
    let (lat, lon, _): (f64, f64, f64) = geodesic().direct(a, b, t, d);
    (lat, lon)
}
pub fn bearing(a: f64, b: f64, y: f64, x: f64) -> (f64, f64) {
    let (d, t, _, _): (f64, f64, f64, f64) = geodesic().inverse(a, b, y, x);
    (d, t.rem_euclid(360.))
}
pub fn checksum(line: &str) -> bool {
    let Some((s, c)) = line.trim().split_once('*') else {
        return false;
    };
    s.len() > 1
        && c.len() == 2
        && c.get(..2).and_then(|c| u8::from_str_radix(c, 16).ok())
            == Some(s.as_bytes()[1..].iter().fold(0, |a, b| a ^ b))
}
fn coord(s: &str, d: &str) -> Option<f64> {
    let v: f64 = s.parse().ok()?;
    if !v.is_finite() || v < 0. || v.rem_euclid(100.) >= 60. {
        return None;
    }
    Some(
        ((v / 100.).floor() + v.rem_euclid(100.) / 60.)
            * if d == "S" || d == "W" { -1. } else { 1. },
    )
}
#[derive(Default)]
pub struct Navigator {
    pub own: Own,
    previous: Option<(f64, f64, f64)>,
}
impl Navigator {
    pub fn fix(&mut self, a: f64, b: f64, t: f64) {
        if !a.is_finite() || !b.is_finite() || a.abs() > 90. || b.abs() > 180. {
            return;
        }
        if let Some((x, y, old)) = self.previous {
            let (d, c) = bearing(x, y, a, b);
            if d >= 10. {
                if t > old
                    && t - old < 30.
                    && d / (t - old) >= 0.5
                    && d / (t - old) < 100.
                    && (self.own.motion_time < t - 2.
                        || self.own.course.is_none()
                        || self.own.speed.is_none())
                {
                    let stale = self.own.motion_time < t - 2.;
                    if stale || self.own.course.is_none() {
                        self.own.course = Some(c);
                    }
                    if stale || self.own.speed.is_none() {
                        self.own.speed = Some(d / (t - old));
                    }
                    self.own.motion_time = t;
                }
                self.previous = Some((a, b, t));
            }
        } else {
            self.previous = Some((a, b, t));
        }
        self.own.lat = Some(a);
        self.own.lon = Some(b);
        self.own.fix_time = t;
        self.own.invalid = false;
    }
    pub fn nmea(&mut self, line: &str, t: f64) -> bool {
        let Some(i) = line.find('$') else {
            return false;
        };
        let line = line[i..].trim();
        if !checksum(line) {
            return false;
        }
        let p: Vec<&str> = line[1..].split('*').next().unwrap().split(',').collect();
        let k = p[0].get(p[0].len().saturating_sub(3)..).unwrap_or("");
        let num = |i: usize| {
            p.get(i)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        match k {
            "RMC" if p.len() > 9 => {
                if p[2] != "A" {
                    self.own.invalid = true;
                    return true;
                }
                if let (Some(a), Some(b)) = (coord(p[3], p[4]), coord(p[5], p[6])) {
                    self.own.speed = num(7)
                        .filter(|v| *v >= 0. && *v < 200.)
                        .map(|v| v * 0.514444);
                    self.own.course = num(8).filter(|v| *v >= 0. && *v <= 360.);
                    self.own.motion_time = t;
                    self.fix(a, b, t);
                }
            }
            "GGA" if p.len() > 6 => {
                if p[6].parse::<u8>().unwrap_or(0) == 0 {
                    self.own.invalid = true;
                } else if let (Some(a), Some(b)) = (coord(p[2], p[3]), coord(p[4], p[5])) {
                    self.fix(a, b, t);
                }
            }
            "HDT" if p.len() > 2 && p[2] == "T" => {
                if let Some(v) = num(1).filter(|v| *v >= 0. && *v <= 360.) {
                    self.own.heading = Some(v.rem_euclid(360.));
                    self.own.heading_time = t;
                }
            }
            "VTG" if p.len() > 7 => {
                self.own.course = num(1);
                self.own.speed = num(5).filter(|v| *v >= 0.).map(|v| v * 0.514444);
                self.own.motion_time = t;
            }
            _ => return false,
        }
        true
    }
    pub fn snapshot(&self, t: f64) -> Own {
        let mut n = self.own.clone();
        n.age = (t - n.fix_time).max(0.);
        let compass = n.heading.filter(|_| t - n.heading_time < 5.);
        let moving = n.speed.unwrap_or(0.) >= 0.5 && t - n.motion_time <= n.age + 5.;
        n.orientation = compass.or(if moving { n.course } else { None });
        n.estimated_heading = compass.is_none() && n.orientation.is_some();
        if n.lat.is_none() {
            n.status = "NO FIX".into();
            n.age = 0.;
            return n;
        }
        if n.age <= 3. && !n.invalid {
            n.status = "GPS".into();
            return n;
        }
        if moving && let (Some(a), Some(b), Some(c)) = (n.lat, n.lon, n.course) {
            let (a, b) = destination(a, b, c, n.speed.unwrap_or(0.) * n.age.min(120.));
            n.lat = Some(a);
            n.lon = Some(b);
        }
        n.status = if n.age > 120. {
            "HELD — GPS lost"
        } else if n.age >= 10. {
            "DR — GPS lost"
        } else {
            "DR"
        }
        .into();
        n
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dr_and_cap() {
        let mut n = Navigator::default();
        n.fix(52., 4., 100.);
        n.own.course = Some(0.);
        n.own.speed = Some(10.);
        n.own.motion_time = 100.;
        assert!(n.snapshot(110.).lat.unwrap() > 52.0008);
        assert_eq!(n.snapshot(110.).status, "DR — GPS lost");
        assert_eq!(n.snapshot(500.).lat, n.snapshot(220.).lat);
        n.fix(52.1, 4., 501.);
        assert_eq!(n.snapshot(501.).status, "GPS");
    }
    #[test]
    fn compass_priority() {
        let mut n = Navigator::default();
        n.own.heading = Some(90.);
        n.own.heading_time = 100.;
        n.own.course = Some(0.);
        n.own.speed = Some(4.);
        n.own.motion_time = 100.;
        assert_eq!(n.snapshot(101.).orientation, Some(90.));
        assert!(!n.snapshot(101.).estimated_heading);
        assert_eq!(n.snapshot(106.).orientation, Some(0.));
    }
    #[test]
    fn nmea_checked() {
        let mut n = Navigator::default();
        assert!(n.nmea(
            "[GPS] $GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A",
            100.
        ));
        assert!((n.own.lat.unwrap() - 48.1173).abs() < 1e-6);
        assert!(!n.nmea("$GPHDT,0,T*00", 100.));
        assert!(!n.nmea("$GPHDT,0,T*✓", 100.));
        let mut n = Navigator::default();
        n.fix(52., 4., 100.);
        n.own.speed = Some(2.);
        n.own.motion_time = 110.;
        n.fix(52.0002, 4., 110.);
        assert!(n.own.course.unwrap().abs() < 0.1);
        assert_eq!(n.own.speed, Some(2.));
    }
    #[test]
    fn geo_roundtrip() {
        let (a, b) = destination(0., 179.99, 90., 5000.);
        let (d, c) = bearing(0., 179.99, a, b);
        assert!(b < 0.);
        assert!((d - 5000.).abs() < 0.1 && (c - 90.).abs() < 0.1);
    }
}
