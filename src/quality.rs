//! Transactional sensor admission. Rejected values never update accepted baselines.
use crate::model::now;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
pub const PROPERTIES: &[&str] = &[
    "position",
    "latitude.degrees",
    "longitude.degrees",
    "speed.knots",
    "speed.water_knots",
    "wind.speed_knots",
    "course.degrees",
    "heading.degrees",
    "depth.transducer_m",
    "depth.offset_m",
    "bearing.degrees",
    "distance.meters",
    "temperature.water_c",
    "temperature.c",
    "voltage.volts",
    "pressure.bar",
    "turn.rate_deg_s",
];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RangeRule {
    pub id: String,
    pub enabled: bool,
    pub source: String,
    pub property: String,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub max_rate: Option<f64>,
    pub frozen_after_s: Option<f64>,
    pub reference: String,
    pub disagreement: Option<f64>,
}
impl Default for RangeRule {
    fn default() -> Self {
        Self {
            id: format!("check-{:08x}", rand::random::<u32>()),
            enabled: false,
            source: "*".into(),
            property: "speed.knots".into(),
            minimum: Some(0.),
            maximum: Some(100.),
            max_rate: None,
            frozen_after_s: None,
            reference: String::new(),
            disagreement: None,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QualityConfig {
    pub enabled: bool,
    pub max_speed_kn: f64,
    pub max_position_speed_kn: f64,
    pub position_slack_m: f64,
    pub max_age_s: f64,
    pub future_tolerance_s: f64,
    pub rules: Vec<RangeRule>,
}
impl Default for QualityConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_speed_kn: 120.,
            max_position_speed_kn: 120.,
            position_slack_m: 50.,
            max_age_s: 30.,
            future_tolerance_s: 2.,
            rules: vec![],
        }
    }
}
impl QualityConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        for (v, lo, hi) in [
            (self.max_speed_kn, 1., 1000.),
            (self.max_position_speed_kn, 1., 1000.),
            (self.position_slack_m, 0., 10000.),
            (self.max_age_s, 1., 3600.),
            (self.future_tolerance_s, 0., 60.),
        ] {
            anyhow::ensure!(
                v.is_finite() && v >= lo && v <= hi,
                "Invalid sensor admission parameter"
            );
        }
        anyhow::ensure!(self.rules.len() <= 128, "At most 128 validation rules");
        let mut ids = std::collections::BTreeSet::new();
        for r in &self.rules {
            anyhow::ensure!(
                !r.enabled || PROPERTIES.contains(&r.property.as_str()),
                "Unknown validation property"
            );
            anyhow::ensure!(
                r.property != "position" || (r.minimum.is_none() && r.maximum.is_none()),
                "Position is a latitude/longitude pair; use jump speed, rate or reference disagreement instead of scalar min/max"
            );

            anyhow::ensure!(
                ids.insert(&r.id)
                    && !r.id.is_empty()
                    && r.id.len() <= 80
                    && r.source.len() <= 128
                    && r.reference.len() <= 128
                    && r.property.len() <= 80,
                "Invalid validation rule identity"
            );
            for v in [
                r.minimum,
                r.maximum,
                r.max_rate,
                r.frozen_after_s,
                r.disagreement,
            ]
            .into_iter()
            .flatten()
            {
                anyhow::ensure!(v.is_finite(), "Validation bounds must be finite");
            }
            anyhow::ensure!(
                r.minimum.zip(r.maximum).is_none_or(|(a, b)| a <= b),
                "Minimum must not exceed maximum"
            );
            for v in [r.max_rate, r.frozen_after_s, r.disagreement]
                .into_iter()
                .flatten()
            {
                anyhow::ensure!(
                    v > 0.,
                    "Rates, freeze periods and disagreement limits must be positive"
                );
            }
            anyhow::ensure!(
                !r.enabled || !r.property.is_empty(),
                "Choose a validation property"
            );
            anyhow::ensure!(
                r.disagreement.is_none() || !r.reference.is_empty(),
                "Disagreement check needs a reference source"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct Sample {
    pub property: String,
    pub value: Value,
    pub unit: String,
}
impl Sample {
    pub fn scalar(key: &str, v: f64, unit: &str) -> Self {
        Self {
            property: key.into(),
            value: json!(v),
            unit: unit.into(),
        }
    }
    pub fn position(a: f64, b: f64) -> Self {
        Self {
            property: "position".into(),
            value: json!([a, b]),
            unit: "latitude, longitude °; differences m".into(),
        }
    }
    fn number(&self) -> Option<f64> {
        self.value.as_f64()
    }
    fn pos(&self) -> Option<(f64, f64)> {
        Some((self.value[0].as_f64()?, self.value[1].as_f64()?))
    }
    fn distance(&self, other: &Self) -> Option<f64> {
        if let (Some(a), Some(b)) = (self.number(), other.number()) {
            let d = (a - b).abs();
            Some(if self.property.ends_with(".degrees") {
                d.rem_euclid(360.).min(360. - d.rem_euclid(360.))
            } else {
                d
            })
        } else {
            let (a, b) = self.pos()?;
            let (c, d) = other.pos()?;
            Some(crate::nav::bearing(a, b, c, d).0)
        }
    }
}
#[derive(Clone)]
struct Baseline {
    sample: Sample,
    stamp: f64,
    changed: f64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Heartbeat {
    pub source: String,
    pub received: u64,
    pub accepted: u64,
    pub rejected: u64,
    pub last_received: f64,
    pub last_accepted: f64,
    pub last_rejected: f64,
    pub last_reason: String,
    pub rate_hz: f64,
    pub health: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub time: f64,
    pub source: String,
    pub category: String,
    pub passed: bool,
    pub property: String,
    pub value: Value,
    pub unit: String,
    pub reason: String,
    pub raw: String,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct QualitySnapshot {
    pub heartbeats: Vec<Heartbeat>,
    pub events: Vec<Event>,
    pub rejected_total: u64,
}
pub struct Engine {
    config: QualityConfig,
    baselines: BTreeMap<(String, String), Baseline>,
    hearts: BTreeMap<String, Heartbeat>,
    arrivals: BTreeMap<String, VecDeque<f64>>,
    events: VecDeque<Event>,
    rejected: u64,
}
impl Engine {
    pub fn new(config: QualityConfig) -> Self {
        Self {
            config,
            baselines: BTreeMap::new(),
            hearts: BTreeMap::new(),
            arrivals: BTreeMap::new(),
            events: VecDeque::new(),
            rejected: 0,
        }
    }
    pub fn configure(&mut self, c: QualityConfig) {
        self.config = c;
    }
    fn health_id(source: &str) -> &str {
        source
            .split("/ais/")
            .next()
            .unwrap_or(source)
            .split("/track/")
            .next()
            .unwrap_or(source)
    }
    pub fn receive(&mut self, source: &str, t: f64) {
        let id = Self::health_id(source).to_owned();
        if self.hearts.len() >= 256 && !self.hearts.contains_key(&id) {
            return;
        }
        let h = self.hearts.entry(id.clone()).or_insert_with(|| Heartbeat {
            source: id.clone(),
            ..Default::default()
        });
        h.received += 1;
        h.last_received = t;
        let a = self.arrivals.entry(id).or_default();
        a.push_back(t);
        while a.len() > 512 || a.front().is_some_and(|v| t - v > 10.) {
            a.pop_front();
        }
    }
    fn event(
        &mut self,
        source: &str,
        category: &str,
        passed: bool,
        sample: Option<&Sample>,
        reason: String,
        raw: &str,
    ) {
        self.events.push_back(Event {
            time: now(),
            source: source.chars().take(128).collect(),
            category: category.into(),
            passed,
            property: sample.map(|s| s.property.clone()).unwrap_or_default(),
            value: sample.map(|s| s.value.clone()).unwrap_or(Value::Null),
            unit: sample.map(|s| s.unit.clone()).unwrap_or_default(),
            reason,
            raw: if passed {
                String::new()
            } else {
                raw.chars().take(240).collect()
            },
        });
        while self.events.len() > 240 {
            if let Some(i) = self.events.iter().position(|e| e.passed) {
                self.events.remove(i);
            } else {
                self.events.pop_front();
            }
        }
    }
    pub fn reject(
        &mut self,
        source: &str,
        category: &str,
        sample: Option<&Sample>,
        reason: impl Into<String>,
        raw: &str,
    ) -> bool {
        let reason = reason.into();
        self.rejected += 1;
        let id = Self::health_id(source).to_owned();
        if let Some(h) = self.hearts.get_mut(&id) {
            h.rejected += 1;
            h.last_rejected = now();
            h.last_reason = reason.clone();
        }
        self.event(source, category, false, sample, reason, raw);
        false
    }
    pub fn check(&mut self, source: &str, samples: &[Sample], stamp: f64, raw: &str) -> bool {
        let mut expanded = samples.to_vec();
        for v in samples {
            if let Some((a, b)) = v.pos() {
                expanded.push(Sample::scalar("latitude.degrees", a, "°"));
                expanded.push(Sample::scalar("longitude.degrees", b, "°"));
            }
        }
        let samples = expanded.as_slice();
        let t = now();
        if self.baselines.len().saturating_add(
            samples
                .iter()
                .filter(|v| {
                    !self
                        .baselines
                        .contains_key(&(source.into(), v.property.clone()))
                })
                .count(),
        ) > 65536
        {
            return self.reject(source,"Integrity",None,"Admission baseline capacity reached; restart/review source churn before accepting new identities",raw);
        }
        if !stamp.is_finite()
            || stamp > t + self.config.future_tolerance_s
            || t - stamp > self.config.max_age_s
        {
            return self.reject(
                source,
                "Integrity",
                None,
                "Timestamp too old, invalid or in the future",
                raw,
            );
        }
        for sample in samples {
            let num = sample.number();
            let pos = sample.pos();
            if num.is_none() && pos.is_none() {
                return self.reject(
                    source,
                    "Validation",
                    Some(sample),
                    "Non-numeric or non-finite value",
                    raw,
                );
            }
            if let Some((a, b)) = pos {
                if !a.is_finite() || !b.is_finite() || a.abs() > 90. || b.abs() > 180. {
                    return self.reject(
                        source,
                        "Validation",
                        Some(sample),
                        "Latitude/longitude outside physical bounds",
                        raw,
                    );
                }
            }
            if let Some(v) = num {
                let bounds = match sample.property.as_str() {
                    "speed.knots" | "speed.water_knots" | "wind.speed_knots" => Some((
                        0.,
                        if self.config.enabled {
                            self.config.max_speed_kn
                        } else {
                            1000.
                        },
                    )),
                    "heading.degrees" | "course.degrees" | "bearing.degrees" => Some((0., 360.)),
                    "depth.transducer_m" => Some((0., 12000.)),
                    "depth.offset_m" => Some((-100., 100.)),
                    "distance.meters" => Some((0., 2000000.)),
                    _ => None,
                };
                if bounds.is_some_and(|(a, b)| v < a || v > b) {
                    return self.reject(
                        source,
                        "Validation",
                        Some(sample),
                        format!("Value outside {:?} {}", bounds.unwrap(), sample.unit),
                        raw,
                    );
                }
            }
            let old = self
                .baselines
                .get(&(source.into(), sample.property.clone()));
            if old.is_some_and(|o| stamp < o.stamp) {
                return self.reject(
                    source,
                    "Integrity",
                    Some(sample),
                    "Out-of-order timestamp; accepted baseline retained",
                    raw,
                );
            }
            if self.config.enabled {
                if let (Some(old), Some(_)) = (old, pos) {
                    let allowed = self.config.position_slack_m
                        + self.config.max_position_speed_kn
                            * 0.514444
                            * (stamp - old.stamp).max(0.);
                    let distance = sample.distance(&old.sample).unwrap_or(f64::INFINITY);
                    if distance > allowed {
                        return self.reject(source,"Plausibility",Some(sample),format!("Position jump {distance:.1} m exceeds {allowed:.1} m at configured speed/slack"),raw);
                    }
                }
                let rules: Vec<_> = self
                    .config
                    .rules
                    .iter()
                    .filter(|r| {
                        r.enabled
                            && r.property == sample.property
                            && (r.source == "*"
                                || r.source == source
                                || source.starts_with(&(r.source.clone() + "/ais/")))
                    })
                    .cloned()
                    .collect();
                for r in rules {
                    if num.is_some_and(|v| {
                        r.minimum.is_some_and(|a| v < a) || r.maximum.is_some_and(|b| v > b)
                    }) {
                        return self.reject(
                            source,
                            "Validation",
                            Some(sample),
                            format!(
                                "{}: expected {:?}..{:?} {}",
                                r.id, r.minimum, r.maximum, sample.unit
                            ),
                            raw,
                        );
                    }
                    if let Some(old) = old {
                        let delta = sample.distance(&old.sample).unwrap_or(0.);
                        if r.max_rate
                            .is_some_and(|v| delta > v * (stamp - old.stamp).max(0.))
                        {
                            return self.reject(
                                source,
                                "Plausibility",
                                Some(sample),
                                format!("{}: change rate exceeds {:?} units/s", r.id, r.max_rate),
                                raw,
                            );
                        }
                        if r.frozen_after_s
                            .is_some_and(|v| delta < 1e-9 && stamp - old.changed >= v)
                        {
                            return self.reject(
                                source,
                                "Integrity",
                                Some(sample),
                                format!(
                                    "{}: unchanged value exceeds configured freeze period",
                                    r.id
                                ),
                                raw,
                            );
                        }
                    }
                    if let Some(limit) = r.disagreement {
                        let reference = self
                            .baselines
                            .get(&(r.reference.clone(), sample.property.clone()));
                        if reference.is_none_or(|v| t - v.stamp > self.config.max_age_s) {
                            return self.reject(
                                source,
                                "Integrity",
                                Some(sample),
                                format!(
                                    "{}: trusted reference {} unavailable/stale",
                                    r.id, r.reference
                                ),
                                raw,
                            );
                        }
                        let difference = sample
                            .distance(&reference.unwrap().sample)
                            .unwrap_or(f64::INFINITY);
                        if difference > limit {
                            return self.reject(
                                source,
                                "Integrity",
                                Some(sample),
                                format!(
                                    "{}: difference {difference:.3} exceeds {limit:.3} against {}",
                                    r.id, r.reference
                                ),
                                raw,
                            );
                        }
                    }
                }
            }
        }
        // Commit every baseline together only after the whole sentence/message passes.
        for sample in samples {
            let key = (source.into(), sample.property.clone());
            let changed = self
                .baselines
                .get(&key)
                .filter(|b| sample.distance(&b.sample).unwrap_or(1.) < 1e-9)
                .map(|b| b.changed)
                .unwrap_or(stamp);
            if self.baselines.len() < 65536 || self.baselines.contains_key(&key) {
                self.baselines.insert(
                    key,
                    Baseline {
                        sample: sample.clone(),
                        stamp,
                        changed,
                    },
                );
            }
        }
        if let Some(h) = self.hearts.get_mut(Self::health_id(source)) {
            h.accepted += 1;
            h.last_accepted = t;
        }
        for category in ["Validation", "Plausibility", "Integrity"] {
            self.event(
                source,
                category,
                true,
                None,
                if self.config.enabled {
                    "Applicable configured checks passed"
                } else {
                    "Format/physical bounds checked; optional rules disabled"
                }
                .into(),
                "",
            );
        }
        true
    }
    pub fn snapshot(&self, t: f64) -> QualitySnapshot {
        let heartbeats = self
            .hearts
            .iter()
            .map(|(id, h)| {
                let mut h = h.clone();
                h.rate_hz = self
                    .arrivals
                    .get(id)
                    .map(|a| a.iter().filter(|v| t - **v <= 10.).count() as f64 / 10.)
                    .unwrap_or(0.);
                h.health = if t - h.last_received > 5. {
                    "No heartbeat"
                } else if h.last_rejected >= h.last_accepted && h.rejected > 0 {
                    "Receiving rejected data"
                } else if h.last_accepted == 0. {
                    "Receiving; no accepted reading"
                } else {
                    "Receiving accepted data"
                }
                .into();
                h
            })
            .collect();
        // Reserve space for failures so rapid healthy traffic cannot hide them.
        let mut events: Vec<_> = self
            .events
            .iter()
            .rev()
            .filter(|e| !e.passed)
            .take(60)
            .cloned()
            .collect();
        events.extend(
            self.events
                .iter()
                .rev()
                .filter(|e| e.passed)
                .take(20)
                .cloned(),
        );
        events.sort_by(|a, b| b.time.total_cmp(&a.time));
        QualitySnapshot {
            heartbeats,
            events,
            rejected_total: self.rejected,
        }
    }
}
fn value(p: &[&str], i: usize) -> Result<f64, String> {
    p.get(i)
        .ok_or_else(|| format!("Missing field {i}"))?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("Invalid numeric field {i}"))
}
fn coordinate(v: &str, dir: &str, lat: bool) -> Result<f64, String> {
    if !(if lat {
        ["N", "S"].contains(&dir)
    } else {
        ["E", "W"].contains(&dir)
    }) {
        return Err("Invalid coordinate hemisphere".into());
    }
    let n = v.parse::<f64>().map_err(|_| "Invalid coordinate")?;
    if !n.is_finite() || n < 0. || n % 100. >= 60. {
        return Err("Invalid coordinate degrees/minutes".into());
    }
    Ok(((n / 100.).floor() + n % 100. / 60.) * if dir == "S" || dir == "W" { -1. } else { 1. })
}
pub fn nmea_samples(line: &str) -> Result<Vec<Sample>, String> {
    let p: Vec<_> = line[1..]
        .split('*')
        .next()
        .unwrap_or("")
        .split(',')
        .collect();
    let k = p[0].get(p[0].len().saturating_sub(3)..).unwrap_or("");
    let mut out = vec![];
    let scalar = |out: &mut Vec<Sample>,
                  key: &str,
                  i: usize,
                  unit: &str,
                  factor: f64|
     -> Result<(), String> {
        out.push(Sample::scalar(key, value(&p, i)? * factor, unit));
        Ok(())
    };
    let position = |a: usize, b: usize| -> Result<Sample, String> {
        Ok(Sample::position(
            coordinate(p.get(a).unwrap_or(&""), p.get(a + 1).unwrap_or(&""), true)?,
            coordinate(p.get(b).unwrap_or(&""), p.get(b + 1).unwrap_or(&""), false)?,
        ))
    };
    match k {
        "RMC" => {
            if p.get(2) != Some(&"A") {
                return Err("GPS instrument reports invalid fix".into());
            }
            out.push(position(3, 5)?);
            if p.get(7).is_some_and(|v| !v.is_empty()) {
                scalar(&mut out, "speed.knots", 7, "kn", 1.)?;
            }
            if p.get(8).is_some_and(|v| !v.is_empty()) {
                scalar(&mut out, "course.degrees", 8, "° true", 1.)?;
            }
        }
        "GGA" => {
            if p.get(6).and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) == 0 {
                return Err("GPS instrument reports invalid fix".into());
            }
            out.push(position(2, 4)?);
        }
        "VTG" => {
            scalar(&mut out, "course.degrees", 1, "° true", 1.)?;
            scalar(&mut out, "speed.knots", 5, "kn", 1.)?;
        }
        "HDT" => {
            if p.get(2) != Some(&"T") {
                return Err("HDT must be true heading".into());
            }
            scalar(&mut out, "heading.degrees", 1, "° true", 1.)?;
        }
        "DPT" => {
            scalar(&mut out, "depth.transducer_m", 1, "m", 1.)?;
            if p.get(2).is_some_and(|v| !v.is_empty()) {
                scalar(&mut out, "depth.offset_m", 2, "m", 1.)?;
            }
        }
        "DBT" => {
            if p.get(4) == Some(&"M") {
                scalar(&mut out, "depth.transducer_m", 3, "m", 1.)?;
            } else if p.get(2) == Some(&"f") {
                scalar(&mut out, "depth.transducer_m", 1, "m", 0.3048)?;
            } else {
                return Err("Unsupported DBT units".into());
            }
        }
        "MTW" => {
            scalar(&mut out, "temperature.water_c", 1, "°C", 1.)?;
        }
        "MWV" => {
            if p.get(5) != Some(&"A") {
                return Err("Wind instrument reports invalid reading".into());
            }
            let f = match p.get(4) {
                Some(&"N") => 1.,
                Some(&"M") => 1. / 0.514444,
                Some(&"K") => 1. / 1.852,
                _ => return Err("Unknown wind units".into()),
            };
            scalar(&mut out, "wind.speed_knots", 3, "kn", f)?;
        }
        "ROT" => {
            if p.get(2) != Some(&"A") {
                return Err("Invalid turn-rate flag".into());
            }
            scalar(&mut out, "turn.rate_deg_s", 1, "°/s", 1. / 60.)?;
        }
        "VHW" => {
            scalar(&mut out, "speed.water_knots", 5, "kn", 1.)?;
        }
        "XDR" => {
            for f in p[1..].chunks(4) {
                if f.len() != 4 {
                    return Err("Incomplete XDR field group".into());
                }
                let key = match (f[0], f[2]) {
                    ("U", "V") => "voltage.volts",
                    ("C", "C") => "temperature.c",
                    ("P", "B") => "pressure.bar",
                    _ => continue,
                };
                let v = f[1]
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or("Invalid XDR number")?;
                out.push(Sample::scalar(key, v, f[2]));
            }
        }
        _ => {}
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gps_bounds_reject_whole_transaction() {
        let cfg = QualityConfig {
            rules: vec![RangeRule {
                enabled: true,
                property: "latitude.degrees".into(),
                minimum: Some(51.),
                maximum: Some(53.),
                ..Default::default()
            }],
            ..Default::default()
        };
        cfg.validate().unwrap();
        let mut e = Engine::new(cfg);
        let t = now();
        assert!(e.check(
            "gps",
            &[
                Sample::position(52., 4.),
                Sample::scalar("speed.knots", 5., "kn")
            ],
            t,
            "good"
        ));
        assert!(!e.check(
            "gps",
            &[
                Sample::position(54., 4.),
                Sample::scalar("speed.knots", 6., "kn")
            ],
            t + 0.1,
            "bad"
        ));
        assert_eq!(
            e.baselines[&("gps".into(), "speed.knots".into())]
                .sample
                .value,
            serde_json::json!(5.)
        );
    }
    #[test]
    fn depth_bounds_apply_only_to_selected_source() {
        let cfg = QualityConfig {
            rules: vec![RangeRule {
                enabled: true,
                source: "depth-port".into(),
                property: "depth.transducer_m".into(),
                minimum: Some(0.5),
                maximum: Some(100.),
                ..Default::default()
            }],
            ..Default::default()
        };
        cfg.validate().unwrap();
        let mut e = Engine::new(cfg);
        let t = now();
        assert!(!e.check(
            "depth-port",
            &[Sample::scalar("depth.transducer_m", 101., "m")],
            t,
            "bad"
        ));
        assert!(e.check(
            "depth-other",
            &[Sample::scalar("depth.transducer_m", 101., "m")],
            t,
            "good"
        ));
        assert!(e.check(
            "depth-port",
            &[Sample::scalar("depth.transducer_m", 2., "m")],
            t,
            "good"
        ));
    }
    #[test]
    fn rejected_jump_does_not_poison_baseline() {
        let mut e = Engine::new(Default::default());
        let t = now();
        e.receive("gps", t);
        assert!(e.check("gps", &[Sample::position(52., 4.)], t - 1., ""));
        assert!(!e.check("gps", &[Sample::position(53., 4.)], t, "bad"));
        assert!(e.check("gps", &[Sample::position(52.00001, 4.)], t, ""));
        assert_eq!(e.snapshot(t).rejected_total, 1);
    }
    #[test]
    fn sentence_atomicity() {
        let mut e = Engine::new(Default::default());
        let t = now();
        e.receive("gps", t);
        assert!(!e.check(
            "gps",
            &[
                Sample::position(52., 4.),
                Sample::scalar("speed.knots", 10000., "kn")
            ],
            t,
            ""
        ));
        assert!(e.baselines.is_empty());
    }
    #[test]
    fn range_rate_freeze_and_reference() {
        let mut c = QualityConfig::default();
        c.rules = vec![RangeRule {
            enabled: true,
            source: "depth".into(),
            property: "depth.transducer_m".into(),
            minimum: Some(1.),
            maximum: Some(50.),
            max_rate: Some(2.),
            frozen_after_s: Some(1.),
            ..Default::default()
        }];
        let mut e = Engine::new(c);
        let t = now();
        e.receive("depth", t);
        assert!(e.check(
            "depth",
            &[Sample::scalar("depth.transducer_m", 10., "m")],
            t - 2.,
            ""
        ));
        assert!(!e.check(
            "depth",
            &[Sample::scalar("depth.transducer_m", 30., "m")],
            t - 1.,
            ""
        ));
        assert!(!e.check(
            "depth",
            &[Sample::scalar("depth.transducer_m", 10., "m")],
            t,
            ""
        ));
        assert!(e.check(
            "depth",
            &[Sample::scalar("depth.transducer_m", 11., "m")],
            t,
            ""
        ));
    }
    #[test]
    fn timestamps_and_missing_reference_fail_closed() {
        let mut c = QualityConfig::default();
        c.rules.push(RangeRule {
            enabled: true,
            source: "b".into(),
            property: "heading.degrees".into(),
            reference: "a".into(),
            disagreement: Some(10.),
            minimum: None,
            maximum: None,
            ..Default::default()
        });
        let mut e = Engine::new(c);
        let t = now();
        assert!(!e.check("b", &[Sample::scalar("heading.degrees", 1., "°")], t, ""));
        assert!(e.check("a", &[Sample::scalar("heading.degrees", 359., "°")], t, ""));
        assert!(e.check("b", &[Sample::scalar("heading.degrees", 1., "°")], t, ""));
        assert!(!e.check(
            "b",
            &[Sample::scalar("heading.degrees", 1., "°")],
            t + 100.,
            ""
        ));
    }
}
