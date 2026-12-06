//! Conservative identity association, not a second radar tracker.
use crate::model::{Own, State, track_position};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FusionConfig {
    pub enabled: bool,
    pub distance_m: f64,
    pub speed_delta_mps: f64,
    pub course_delta_deg: f64,
    pub confirmation_s: f64,
    pub radar_fresh_s: f64,
    pub ais_fresh_s: f64,
    pub release_s: f64,
    pub coast_s: f64,
}
impl Default for FusionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            distance_m: 75.,
            speed_delta_mps: 3.,
            course_delta_deg: 25.,
            confirmation_s: 3.,
            radar_fresh_s: 10.,
            ais_fresh_s: 45.,
            release_s: 5.,
            coast_s: 60.,
        }
    }
}
impl FusionConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        for (v, min, max) in [
            (self.distance_m, 10., 1000.),
            (self.speed_delta_mps, 0.1, 20.),
            (self.course_delta_deg, 1., 90.),
            (self.confirmation_s, 1., 60.),
            (self.radar_fresh_s, 1., 30.),
            (self.ais_fresh_s, 5., 180.),
            (self.release_s, 0., 30.),
            (self.coast_s, 0., 180.),
        ] {
            anyhow::ensure!(
                v.is_finite() && (min..=max).contains(&v),
                "Invalid AIS/ARPA association setting"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Contact {
    #[serde(default)]
    pub antenna_id: String,
    pub id: String,
    pub label: String,
    pub radar_id: Option<String>,
    pub ais_id: Option<String>,
    pub mmsi: Option<String>,
    pub lat: f64,
    pub lon: f64,
    pub speed_mps: Option<f64>,
    pub course_deg: Option<f64>,
    pub classification: String,
    pub association: String,
    pub status: String,
    pub position_source: String,
    pub position_age_s: f64,
    pub radar_age_s: Option<f64>,
    pub ais_age_s: Option<f64>,
    pub estimated: bool,
}
#[derive(Clone)]
struct Fix {
    id: String,
    label: String,
    mmsi: Option<String>,
    lat: f64,
    lon: f64,
    stamp: f64,
    speed: Option<f64>,
    course: Option<f64>,
    classification: String,
    relative: bool,
}
impl Fix {
    fn at(&self, t: f64, max: f64) -> (f64, f64) {
        if let (Some(v), Some(c)) = (self.speed, self.course) {
            crate::nav::destination(self.lat, self.lon, c, v * (t - self.stamp).clamp(0., max))
        } else {
            (self.lat, self.lon)
        }
    }
}
fn radar_fixes(s: &State) -> BTreeMap<String, Fix> {
    s.tracks
        .iter()
        .filter_map(|(id, v)| {
            if matches!(v["status"].as_str(), Some("lost" | "Lost" | "deleted")) {
                return None;
            }
            let (a, b) = track_position(v, &s.own)?;
            if !a.is_finite() || !b.is_finite() || a.abs() > 90. || b.abs() > 180. {
                return None;
            }
            Some((
                id.clone(),
                Fix {
                    id: id.clone(),
                    label: format!("ARPA {id}"),
                    mmsi: None,
                    lat: a,
                    lon: b,
                    stamp: v["received_time"].as_f64().unwrap_or(0.),
                    speed: v["motion"]["speed"]
                        .as_f64()
                        .or(v["sog_mps"].as_f64())
                        .filter(|v| v.is_finite() && *v >= 0.),
                    course: v["motion"]["course"]
                        .as_f64()
                        .map(f64::to_degrees)
                        .or(v["cog_deg"].as_f64()),
                    classification: v["classification"].as_str().unwrap_or("unknown").into(),
                    relative: v["position"]["latitude"].is_null() && v["latitude"].is_null(),
                },
            ))
        })
        .collect()
}
fn canonical_id(id: &str, v: &Value) -> String {
    let m = v["mmsi"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| v["mmsi"].as_u64().map(|v| v.to_string()))
        .or_else(|| {
            id.rsplit(':')
                .next()
                .filter(|v| v.len() == 9 && v.chars().all(|c| c.is_ascii_digit()))
                .map(str::to_owned)
        });
    m.unwrap_or_else(|| id.into())
}
fn ais_fixes(s: &State) -> BTreeMap<String, Fix> {
    let mut out: BTreeMap<String, Fix> = BTreeMap::new();
    let mut names = BTreeMap::new();
    for (id, v) in &s.ais {
        let key = canonical_id(id, v);
        if let Some(name) = v["name"].as_str().filter(|s| !s.trim().is_empty()) {
            names.insert(key.clone(), name.to_owned());
        }
        let (Some(a), Some(b)) = (
            v["navigation.position"]["latitude"].as_f64(),
            v["navigation.position"]["longitude"].as_f64(),
        ) else {
            continue;
        };
        if !a.is_finite() || !b.is_finite() || a.abs() > 90. || b.abs() > 180. {
            continue;
        }
        let stamp = v["position_time"]
            .as_f64()
            .or(v["received_time"].as_f64())
            .unwrap_or(0.);
        if out.get(&key).is_some_and(|f| f.stamp >= stamp) {
            continue;
        }
        out.insert(
            key.clone(),
            Fix {
                id: key.clone(),
                label: v["name"].as_str().unwrap_or(&key).into(),
                mmsi: (key.len() == 9 && key.chars().all(|c| c.is_ascii_digit())).then_some(key),
                lat: a,
                lon: b,
                stamp,
                speed: v["navigation.speedOverGround"]
                    .as_f64()
                    .filter(|v| v.is_finite() && *v >= 0.),
                course: v["navigation.courseOverGroundTrue"]
                    .as_f64()
                    .map(f64::to_degrees),
                classification: "unknown".into(),
                relative: false,
            },
        );
    }
    for (id, f) in &mut out {
        if let Some(name) = names.get(id) {
            f.label = name.clone();
        }
    }
    out
}
fn compatible(r: &Fix, a: &Fix, c: &FusionConfig, t: f64, own: &Own) -> bool {
    if t - r.stamp > c.radar_fresh_s
        || t - a.stamp > c.ais_fresh_s
        || own.status != "GPS"
        || (r.relative && own.orientation.is_none())
    {
        return false;
    }
    let (x, y) = r.at(t, c.radar_fresh_s);
    let (p, q) = a.at(t, c.ais_fresh_s);
    let (d, _) = crate::nav::bearing(x, y, p, q);
    let motion_known =
        r.speed.is_some() && a.speed.is_some() && r.course.is_some() && a.course.is_some();
    if d > if motion_known {
        c.distance_m
    } else {
        c.distance_m * 0.5
    } {
        return false;
    }
    if let (Some(x), Some(y)) = (r.speed, a.speed) {
        if (x - y).abs() > c.speed_delta_mps {
            return false;
        }
        if x > 0.8
            && y > 0.8
            && let (Some(p), Some(q)) = (r.course, a.course)
        {
            let delta = (p - q + 180.).rem_euclid(360.) - 180.;
            if delta.abs() > c.course_delta_deg {
                return false;
            }
        }
    }
    true
}
struct Pending {
    first: f64,
    last: f64,
    radar_stamp: f64,
    updates: u16,
}
struct Link {
    ais: String,
    manual: bool,
    bad_since: Option<f64>,
    status: String,
}
#[derive(Default)]
pub struct Engine {
    epoch: u64,
    links: BTreeMap<String, Link>,
    pending: BTreeMap<(String, String), Pending>,
    blocked: BTreeSet<(String, String)>,
    last_cfg: Option<FusionConfig>,
}
impl Engine {
    pub fn command(&mut self, v: &Value, s: &State) -> Result<(), String> {
        let radar = v["radar_id"]
            .as_str()
            .ok_or("Choose an ARPA track")?
            .to_owned();
        if !s.tracks.contains_key(&radar) {
            return Err("ARPA track no longer exists".into());
        }
        match v["kind"].as_str() {
            Some("fusion_reset") => {
                self.links.remove(&radar);
                self.blocked.retain(|(r, _)| *r != radar);
                self.pending.retain(|(r, _), _| *r != radar);
            }
            Some("fusion_split") => {
                let ais = v["ais_id"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| self.links.get(&radar).map(|l| l.ais.clone()))
                    .ok_or("Choose a linked AIS contact")?;
                self.links.remove(&radar);
                self.blocked.insert((radar, ais));
            }
            Some("fusion_link") => {
                let ais = v["ais_id"]
                    .as_str()
                    .ok_or("Choose an AIS contact")?
                    .to_owned();
                if !ais_fixes(s).contains_key(&ais) {
                    return Err("AIS contact no longer has a position".into());
                }
                self.links.retain(|_, l| l.ais != ais);
                self.blocked.remove(&(radar.clone(), ais.clone()));
                self.links.insert(
                    radar,
                    Link {
                        ais,
                        manual: true,
                        bad_since: None,
                        status: "confirmed".into(),
                    },
                );
            }
            _ => return Err("Unknown association command".into()),
        }
        Ok(())
    }
    pub fn update(&mut self, s: &State, c: &FusionConfig, t: f64) -> Vec<Contact> {
        if self.epoch != s.radar_epoch {
            self.epoch = s.radar_epoch;
            self.links.clear();
            self.pending.clear();
            self.blocked.clear();
        }
        if self.last_cfg.as_ref() != Some(c) {
            self.pending.clear();
            self.links.retain(|_, l| l.manual);
            self.last_cfg = Some(c.clone());
        }
        if !c.enabled {
            self.links.retain(|_, l| l.manual);
            self.pending.clear();
        }
        let radar = radar_fixes(s);
        let ais = ais_fixes(s);
        let mut possible = BTreeMap::<String, Vec<String>>::new();
        let mut reverse = BTreeMap::<String, Vec<String>>::new();
        if c.enabled {
            for (rid, r) in &radar {
                for (aid, a) in &ais {
                    if self.blocked.contains(&(rid.clone(), aid.clone())) {
                        continue;
                    }
                    if compatible(r, a, c, t, &s.own) {
                        possible.entry(rid.clone()).or_default().push(aid.clone());
                        reverse.entry(aid.clone()).or_default().push(rid.clone());
                    }
                }
            }
        }
        self.links.retain(|rid, l| {
            let r = radar.get(rid);
            let a = ais.get(&l.ais);
            let fresh_r = r.is_some_and(|r| t - r.stamp <= c.radar_fresh_s);
            let fresh_a = a.is_some_and(|a| t - a.stamp <= c.ais_fresh_s);
            let recent = r.is_some_and(|r| t - r.stamp <= c.radar_fresh_s + c.coast_s)
                || a.is_some_and(|a| t - a.stamp <= c.ais_fresh_s + c.coast_s);
            if !recent {
                return false;
            }
            let good = (l.manual
                && r.zip(a)
                    .is_some_and(|(r, a)| compatible(r, a, c, t, &s.own)))
                || possible
                    .get(rid)
                    .is_some_and(|v| v.len() == 1 && v[0] == l.ais)
                    && reverse
                        .get(&l.ais)
                        .is_some_and(|v| v.len() == 1 && v[0] == *rid);
            if good {
                l.bad_since = None;
                l.status = "confirmed".into();
                true
            } else if !fresh_r || !fresh_a {
                l.status = "coasting".into();
                l.bad_since.get_or_insert(t);
                t - l.bad_since.unwrap() <= c.coast_s
            } else {
                l.status = "diverging / ambiguous".into();
                let first = *l.bad_since.get_or_insert(t);
                l.manual || t - first < c.release_s
            }
        });
        let used_ais: BTreeSet<String> = self.links.values().map(|l| l.ais.clone()).collect();
        let mut candidates = BTreeSet::new();
        if c.enabled {
            for (rid, items) in &possible {
                if items.len() != 1
                    || self.links.contains_key(rid)
                    || used_ais.contains(&items[0])
                    || reverse.get(&items[0]).is_none_or(|v| v.len() != 1)
                {
                    continue;
                }
                let key = (rid.clone(), items[0].clone());
                candidates.insert(key.clone());
                let r = &radar[rid];
                let p = self.pending.entry(key.clone()).or_insert(Pending {
                    first: t,
                    last: t,
                    radar_stamp: r.stamp,
                    updates: 1,
                });
                if t - p.last > 2. {
                    p.first = t;
                    p.updates = 1;
                }
                if r.stamp != p.radar_stamp {
                    p.updates += 1;
                    p.radar_stamp = r.stamp;
                }
                p.last = t;
                let a = &ais[&items[0]];
                let unknown = r.speed.is_none()
                    || a.speed.is_none()
                    || r.course.is_none()
                    || a.course.is_none();
                let required = c.confirmation_s * if unknown { 2. } else { 1. };
                if t - p.first >= required && p.updates >= 3 {
                    self.links.insert(
                        rid.clone(),
                        Link {
                            ais: items[0].clone(),
                            manual: false,
                            bad_since: None,
                            status: "confirmed".into(),
                        },
                    );
                }
            }
        }
        self.pending
            .retain(|k, _| candidates.contains(k) && !self.links.contains_key(&k.0));
        let mut contacts = vec![];
        let mut used = BTreeSet::new();
        for (rid, l) in &self.links {
            let r = radar.get(rid);
            let a = ais.get(&l.ais);
            let selected = r.filter(|r| t - r.stamp <= c.radar_fresh_s).or(a).or(r);
            if let Some(f) = selected {
                let pos = f.at(
                    t,
                    if r.is_some_and(|r| r.id == f.id) {
                        c.radar_fresh_s
                    } else {
                        c.ais_fresh_s
                    },
                );
                contacts.push(Contact {
                    antenna_id: s.radar_id.clone(),
                    id: format!("ais:{}", l.ais),
                    label: a.map(|a| a.label.clone()).unwrap_or_else(|| l.ais.clone()),
                    radar_id: Some(rid.clone()),
                    ais_id: Some(l.ais.clone()),
                    mmsi: a.and_then(|a| a.mmsi.clone()),
                    lat: pos.0,
                    lon: pos.1,
                    speed_mps: f.speed,
                    course_deg: f.course,
                    classification: r
                        .map(|r| r.classification.clone())
                        .unwrap_or_else(|| "unknown".into()),
                    association: if l.manual { "operator" } else { "automatic" }.into(),
                    status: l.status.clone(),
                    position_source: if r.is_some_and(|r| r.id == f.id) {
                        "ARPA"
                    } else {
                        "AIS"
                    }
                    .into(),
                    position_age_s: (t - f.stamp).max(0.),
                    radar_age_s: r.map(|r| (t - r.stamp).max(0.)),
                    ais_age_s: a.map(|a| (t - a.stamp).max(0.)),
                    estimated: t - f.stamp > 0.5
                        || s.own.status != "GPS"
                        || s.own.estimated_heading,
                });
                used.insert(l.ais.clone());
            }
        }
        for (id, r) in &radar {
            if self.links.contains_key(id) || t - r.stamp > 60. {
                continue;
            }
            contacts.push(single(r, t, Some(id.clone()), None, s));
        }
        for (id, a) in &ais {
            if used.contains(id) || t - a.stamp > 180. {
                continue;
            }
            contacts.push(single(a, t, None, Some(id.clone()), s));
        }
        contacts.sort_by(|a, b| a.id.cmp(&b.id));
        contacts
    }
}
fn single(f: &Fix, t: f64, radar: Option<String>, ais: Option<String>, s: &State) -> Contact {
    let raw_radar = radar.is_some();
    Contact {
        antenna_id: s.radar_id.clone(),
        id: if raw_radar {
            format!("radar:{}:{}", s.radar_epoch, f.id)
        } else {
            format!("ais:{}", f.id)
        },
        label: f.label.clone(),
        radar_id: radar,
        ais_id: ais,
        mmsi: f.mmsi.clone(),
        lat: f.lat,
        lon: f.lon,
        speed_mps: f.speed,
        course_deg: f.course,
        classification: f.classification.clone(),
        association: "none".into(),
        status: if t - f.stamp > if raw_radar { 10. } else { 45. } {
            "stale"
        } else {
            "tracking"
        }
        .into(),
        position_source: if raw_radar { "ARPA" } else { "AIS" }.into(),
        position_age_s: (t - f.stamp).max(0.),
        radar_age_s: raw_radar.then_some((t - f.stamp).max(0.)),
        ais_age_s: (!raw_radar).then_some((t - f.stamp).max(0.)),
        estimated: s.own.status != "GPS" || s.own.estimated_heading,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture(t: f64) -> State {
        let mut s = State::default();
        s.own.status = "GPS".into();
        s.own.lat = Some(52.);
        s.own.lon = Some(4.);
        s.own.orientation = Some(0.);
        s.radar_epoch = 1;
        s.tracks.insert("r1".into(),json!({"position":{"latitude":52.001,"longitude":4.},"motion":{"speed":3.,"course":0.},"received_time":t}));
        s.ais.insert("123456789".into(),json!({"mmsi":"123456789","name":"Boat","navigation.position":{"latitude":52.001,"longitude":4.},"navigation.speedOverGround":3.,"navigation.courseOverGroundTrue":0.,"position_time":t}));
        s
    }
    #[test]
    fn manual_link_works_with_automatic_disabled() {
        let mut e = Engine::default();
        let c = FusionConfig {
            enabled: false,
            ..Default::default()
        };
        let s = fixture(100.);
        e.update(&s, &c, 100.);
        e.command(
            &json!({"kind":"fusion_link","radar_id":"r1","ais_id":"123456789"}),
            &s,
        )
        .unwrap();
        let out = e.update(&s, &c, 100.);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].association, "operator");
        assert_eq!(out[0].status, "confirmed");
    }
    #[test]
    fn sustained_match_single_contact() {
        let mut e = Engine::default();
        let c = FusionConfig::default();
        let mut out = vec![];
        for t in 100..105 {
            out = e.update(&fixture(t as f64), &c, t as f64);
        }
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].radar_id.as_deref(), Some("r1"));
        assert_eq!(out[0].mmsi.as_deref(), Some("123456789"));
    }
    #[test]
    fn close_ships_stay_separate() {
        let mut e = Engine::default();
        let c = FusionConfig::default();
        for t in 100..110 {
            let mut s = fixture(t as f64);
            s.tracks.insert("r2".into(), s.tracks["r1"].clone());
            assert_eq!(e.update(&s, &c, t as f64).len(), 3);
        }
    }
    #[test]
    fn stationary_repeated_snapshot_is_not_confirmation() {
        let mut e = Engine::default();
        let c = FusionConfig::default();
        let s = fixture(100.);
        for t in 100..108 {
            assert_eq!(e.update(&s, &c, t as f64).len(), 2);
        }
    }
    #[test]
    fn operator_split_and_epoch_reset() {
        let mut e = Engine::default();
        let c = FusionConfig::default();
        let mut s = fixture(100.);
        e.update(&s, &c, 100.);
        e.command(
            &json!({"kind":"fusion_link","radar_id":"r1","ais_id":"123456789"}),
            &s,
        )
        .unwrap();
        assert_eq!(e.update(&s, &c, 100.).len(), 1);
        e.command(&json!({"kind":"fusion_split","radar_id":"r1"}), &s)
            .unwrap();
        for t in 101..110 {
            s = fixture(t as f64);
            assert_eq!(e.update(&s, &c, t as f64).len(), 2);
        }
        s.radar_epoch = 2;
        e.update(&s, &c, 110.);
        assert!(e.blocked.is_empty());
    }
    #[test]
    fn stale_static_ais_is_not_a_position_refresh() {
        let mut s = fixture(100.);
        s.ais.get_mut("123456789").unwrap()["received_time"] = json!(200.);
        let mut e = Engine::default();
        let c = FusionConfig::default();
        for t in 200..205 {
            s.tracks.get_mut("r1").unwrap()["received_time"] = json!(t as f64);
            assert_eq!(e.update(&s, &c, t as f64).len(), 2);
        }
    }
}
