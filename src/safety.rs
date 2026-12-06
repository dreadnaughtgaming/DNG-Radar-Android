//! Advisory depth and chart look-ahead. Unknown coverage is never reported clear.
use crate::{model::Own, sensors::Reading};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SafetyConfig {
    pub enabled: bool,
    pub draft_m: Option<f64>,
    pub clearance_m: f64,
    pub transducer_below_waterline_m: Option<f64>,
    pub use_dpt_offset: bool,
    pub look_ahead: bool,
    pub enc_path: String,
    pub beam_m: Option<f64>,
    pub corridor_margin_m: f64,
    pub horizon_s: f64,
    pub water_level_m: Option<f64>,
    pub datum_confirmed: bool,
    pub squat_margin_m: f64,
    pub length_m: f64,
    pub turn_radius_m: f64,
    pub max_speed_kn: f64,
    pub ccrp_from_stern_m: f64,
    pub gps_forward_of_ccrp_m: f64,
    pub gps_starboard_of_ccrp_m: f64,
    pub envelope_speed_property: String,
}
impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            draft_m: None,
            clearance_m: 1.,
            transducer_below_waterline_m: None,
            use_dpt_offset: true,
            look_ahead: false,
            enc_path: String::new(),
            beam_m: None,
            corridor_margin_m: 10.,
            horizon_s: 120.,
            water_level_m: None,
            datum_confirmed: false,
            squat_margin_m: 0.,
            length_m: 20.,
            turn_radius_m: 30.,
            max_speed_kn: 30.,
            ccrp_from_stern_m: 10.,
            gps_forward_of_ccrp_m: 0.,
            gps_starboard_of_ccrp_m: 0.,
            envelope_speed_property: String::new(),
        }
    }
}
impl SafetyConfig {
    pub fn validate(&self) -> anyhow::Result<()> {
        for (v, min, max) in [
            (self.clearance_m, 0., 20.),
            (self.corridor_margin_m, 0., 500.),
            (self.horizon_s, 5., 600.),
            (self.squat_margin_m, 0., 10.),
            (self.length_m, 0.1, 500.),
            (self.turn_radius_m, 0., 5000.),
            (self.max_speed_kn, 0.1, 150.),
            (self.ccrp_from_stern_m, 0., self.length_m),
            (self.gps_forward_of_ccrp_m, -500., 500.),
            (self.gps_starboard_of_ccrp_m, -100., 100.),
        ] {
            anyhow::ensure!(
                v.is_finite() && (min..=max).contains(&v),
                "Invalid anti-grounding setting"
            );
        }
        for v in [self.draft_m, self.beam_m, self.transducer_below_waterline_m]
            .into_iter()
            .flatten()
        {
            anyhow::ensure!(
                v.is_finite() && (0.0..=100.).contains(&v),
                "Invalid vessel dimension"
            );
        }
        if let Some(v) = self.water_level_m {
            anyhow::ensure!(
                v.is_finite() && (-20.0..=30.).contains(&v),
                "Invalid water-level allowance"
            );
        }
        if self.enabled {
            anyhow::ensure!(
                self.draft_m.is_some_and(|v| v > 0.),
                "Enter the vessel’s draft before arming anti-grounding"
            );
            if self.look_ahead {
                anyhow::ensure!(
                    self.beam_m.is_some_and(|v| v > 0.)
                        && self.water_level_m.is_some()
                        && self.datum_confirmed,
                    "Look-ahead needs beam, a water level and confirmed chart datum"
                );
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChartAssessment {
    pub status: String,
    pub detail: String,
    pub hazards: u32,
    pub checked_at: f64,
    pub required_chart_depth_m: f64,
    pub corridor: Vec<(f64, f64)>,
}
impl Default for ChartAssessment {
    fn default() -> Self {
        Self {
            status: "Unavailable".into(),
            detail: "Chart look-ahead is not armed".into(),
            hazards: 0,
            checked_at: 0.,
            required_chart_depth_m: 0.,
            corridor: vec![],
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SafetyState {
    pub armed: bool,
    pub depth_m: Option<f64>,
    pub clearance_m: Option<f64>,
    pub minimum_clearance_m: Option<f64>,
    pub depth_source: String,
    pub depth_status: String,
    pub depth_age_s: Option<f64>,
    pub chart: ChartAssessment,
    #[serde(default)]
    pub envelope: Vec<(f64, f64)>,
    #[serde(default)]
    pub envelope_status: String,
}
pub fn measured(c: &SafetyConfig, values: &BTreeMap<String, Reading>, t: f64) -> SafetyState {
    let mut state = SafetyState {
        armed: c.enabled,
        minimum_clearance_m: c.enabled.then_some(c.clearance_m),
        depth_status: if c.enabled {
            "No fresh depth data"
        } else {
            "Not armed"
        }
        .into(),
        ..Default::default()
    };
    if let Some(d) = values.get("depth.transducer_m") {
        state.depth_m = Some(d.value);
        state.depth_source = d.source.clone();
        state.depth_age_s = Some((t - d.timestamp).max(0.));
        let offset = if c.use_dpt_offset {
            d.offset_m.filter(|v| v.abs() > 1e-8)
        } else {
            None
        };
        state.clearance_m = if let Some(off) = offset {
            if off < 0. {
                Some(d.value + off)
            } else {
                c.draft_m.map(|draft| d.value + off - draft)
            }
        } else {
            c.transducer_below_waterline_m
                .zip(c.draft_m)
                .map(|(below, draft)| d.value + below - draft)
        };
        state.depth_status = if state.clearance_m.is_some() {
            "Depth and reference available"
        } else {
            "Depth received; draft/transducer reference required"
        }
        .into();
    }
    state
}
#[derive(Clone)]
struct Request {
    key: String,
    path: String,
    corridor: Vec<(f64, f64)>,
    required: f64,
    lat: f64,
    lon: f64,
    course: f64,
    speed: f64,
    time: f64,
}
struct Reply {
    request: Request,
    assessment: ChartAssessment,
}
pub struct Guard {
    tx: crossbeam_channel::Sender<Request>,
    rx: crossbeam_channel::Receiver<Reply>,
    last: Option<Reply>,
    last_request: f64,
    pending: bool,
}
impl Default for Guard {
    fn default() -> Self {
        let (tx, requests) = crossbeam_channel::bounded::<Request>(1);
        let (out, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let mut current = String::new();
            let mut dataset = None;
            while let Ok(r) = requests.recv() {
                let result = (|| -> anyhow::Result<ChartAssessment> {
                    if r.path != current {
                        dataset = None;
                        current = r.path.clone();
                    }
                    if dataset.is_none() {
                        dataset = Some(crate::gdal::Dataset::open(&r.path)?);
                    }
                    dataset.as_mut().unwrap().grounding(&r.corridor, r.required)
                })();
                let mut assessment = match result {
                    Ok(a) => a,
                    Err(e) => ChartAssessment {
                        status: "Unavailable".into(),
                        detail: e.to_string(),
                        ..Default::default()
                    },
                };
                assessment.corridor = r.corridor.clone();
                assessment.required_chart_depth_m = r.required;
                assessment.checked_at = crate::model::now();
                let _ = out.try_send(Reply {
                    request: r,
                    assessment,
                });
            }
        });
        Self {
            tx,
            rx,
            last: None,
            last_request: 0.,
            pending: false,
        }
    }
}
impl Guard {
    pub fn evaluate(
        &mut self,
        c: &SafetyConfig,
        display_chart: &str,
        own: &Own,
        t: f64,
    ) -> ChartAssessment {
        while let Ok(r) = self.rx.try_recv() {
            self.pending = false;
            self.last = Some(r);
        }
        if !c.enabled || !c.look_ahead {
            self.last = None;
            return ChartAssessment {
                status: "Not armed".into(),
                detail: "Chart look-ahead is not armed".into(),
                ..Default::default()
            };
        }
        let path = if c.enc_path.trim().is_empty() {
            display_chart
        } else {
            &c.enc_path
        };
        let unavailable = |message: &str| ChartAssessment {
            status: "Unavailable".into(),
            detail: message.into(),
            ..Default::default()
        };
        if c.validate().is_err() {
            return unavailable(
                "Vessel dimensions, water level and chart datum must be configured",
            );
        }
        if !path.to_ascii_lowercase().ends_with(".000") {
            return unavailable(
                "Choose an S-57 ENC .000 for depth look-ahead; raster charts have no usable depth areas",
            );
        }
        if own.status != "GPS" || own.age > 3. {
            return unavailable(
                "Fresh measured GPS required; chart look-ahead is unavailable during DR/GPS loss",
            );
        }
        let (Some(lat), Some(lon), Some(speed)) = (own.lat, own.lon, own.speed) else {
            return unavailable("Own position and ground speed are required");
        };
        let course = if speed >= 0.5 {
            let Some(c) = own.course else {
                return unavailable("Ground course required while moving");
            };
            c
        } else {
            own.orientation.unwrap_or(0.)
        };
        if !speed.is_finite() || speed < 0. || speed > c.max_speed_kn * 0.514444 {
            return unavailable("Invalid own-ship speed");
        }
        let key = format!("{}:{}", path, serde_json::to_string(c).unwrap_or_default());
        let half = c.beam_m.unwrap_or(0.) / 2. + c.corridor_margin_m;
        let heading = own.orientation.unwrap_or(course);
        let origin = crate::nav::destination(lat, lon, heading + 180., c.gps_forward_of_ccrp_m);
        let origin =
            crate::nav::destination(origin.0, origin.1, heading - 90., c.gps_starboard_of_ccrp_m);
        let mut geometry = c.clone();
        geometry.gps_forward_of_ccrp_m = 0.;
        geometry.gps_starboard_of_ccrp_m = 0.;
        let corridor = envelope(&geometry, origin.0, origin.1, course, speed);
        if corridor.iter().any(|p| (p.1 - lon).abs() > 180.) {
            return unavailable("Look-ahead across the antimeridian is unsupported");
        }
        if !self.pending && t - self.last_request >= 1. {
            let request = Request {
                key: key.clone(),
                path: path.into(),
                corridor: corridor.clone(),
                required: c.draft_m.unwrap() + c.clearance_m + c.squat_margin_m
                    - c.water_level_m.unwrap(),
                lat,
                lon,
                course,
                speed,
                time: t,
            };
            if self.tx.try_send(request).is_ok() {
                self.pending = true;
                self.last_request = t;
            }
        }
        if let Some(last) = &self.last {
            let (d, _) = crate::nav::bearing(lat, lon, last.request.lat, last.request.lon);
            let angle = (course - last.request.course + 180.).rem_euclid(360.) - 180.;
            if last.request.key == key
                && t - last.request.time <= 5.
                && d <= half.max(10.)
                && angle.abs() <= 5.
                && (speed - last.request.speed).abs() <= 1.
            {
                return last.assessment.clone();
            }
        }
        unavailable("Assessing chart corridor; no current verified assessment")
    }
}
/// Configurable advisory envelope, not a hydrodynamic turn prediction.
pub fn envelope(c: &SafetyConfig, lat: f64, lon: f64, course: f64, speed: f64) -> Vec<(f64, f64)> {
    let beam = c.beam_m.unwrap_or(0.);
    if !c.enabled
        || beam <= 0.
        || c.validate().is_err()
        || !speed.is_finite()
        || speed < 0.
        || speed > c.max_speed_kn * 0.514444
    {
        return vec![];
    }
    let origin = crate::nav::destination(lat, lon, course + 180., c.gps_forward_of_ccrp_m);
    let origin =
        crate::nav::destination(origin.0, origin.1, course - 90., c.gps_starboard_of_ccrp_m);
    let aft = crate::nav::destination(
        origin.0,
        origin.1,
        course + 180.,
        c.ccrp_from_stern_m + c.corridor_margin_m,
    );
    let front = crate::nav::destination(
        origin.0,
        origin.1,
        course,
        c.length_m - c.ccrp_from_stern_m + speed * c.horizon_s + c.corridor_margin_m,
    );
    let near = beam / 2. + c.corridor_margin_m;
    let far = near + c.turn_radius_m * (speed / (c.max_speed_kn * 0.514444)).clamp(0., 1.);
    let left = crate::nav::destination(aft.0, aft.1, course - 90., near);
    vec![
        left,
        crate::nav::destination(front.0, front.1, course - 90., far),
        crate::nav::destination(front.0, front.1, course + 90., far),
        crate::nav::destination(aft.0, aft.1, course + 90., near),
        left,
    ]
}
pub fn visual_envelope(
    c: &SafetyConfig,
    own: &Own,
    values: &BTreeMap<String, Reading>,
    time: f64,
) -> (Vec<(f64, f64)>, String) {
    if !c.enabled {
        return (vec![], "Not armed".into());
    }
    let (Some(lat), Some(lon)) = (own.lat, own.lon) else {
        return (vec![], "Position unavailable".into());
    };
    if own.age > 120. {
        return (vec![], "Position too old for grounding envelope".into());
    }
    let (speed, source) = if c.envelope_speed_property.is_empty() {
        (
            own.speed,
            if own.status == "GPS" {
                "GPS ground speed"
            } else {
                "Estimated ground speed"
            },
        )
    } else {
        let r = values
            .get(&c.envelope_speed_property)
            .filter(|r| time - r.timestamp <= 3.);
        (
            r.and_then(|r| match r.unit.as_str() {
                "m/s" => Some(r.value),
                "kn" | "knots" => Some(r.value * 0.514444),
                _ => None,
            }),
            c.envelope_speed_property.as_str(),
        )
    };
    let Some(speed) = speed else {
        return (vec![], "Selected speed sensor unavailable".into());
    };
    let Some(course) = own.orientation.or(own.course) else {
        return (vec![], "Heading / movement direction unavailable".into());
    };
    let polygon = envelope(c, lat, lon, course, speed);
    let status = if polygon.is_empty() {
        "Vessel geometry or speed outside configured bounds".into()
    } else {
        format!(
            "Envelope · {source} · {:.1} kn · {} · advisory geometry",
            speed / 0.514444,
            own.status
        )
    };
    (polygon, status)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn reading(off: Option<f64>) -> BTreeMap<String, Reading> {
        BTreeMap::from([(
            "depth.transducer_m".into(),
            Reading {
                value: 8.,
                unit: "m".into(),
                timestamp: 100.,
                source: "depth1".into(),
                sentence: "DPT".into(),
                offset_m: off,
            },
        )])
    }
    #[test]
    fn envelope_scales_with_speed_turn_radius_and_ccrp() {
        let c = SafetyConfig {
            enabled: true,
            draft_m: Some(2.),
            beam_m: Some(6.),
            ..Default::default()
        };
        let still = envelope(&c, 52., 4., 0., 0.);
        let fast = envelope(&c, 52., 4., 0., 10.);
        assert_eq!(still.len(), 5);
        assert!(fast[1].0 > still[1].0);
        assert!(
            crate::nav::bearing(fast[1].0, fast[1].1, fast[2].0, fast[2].1).0
                > crate::nav::bearing(still[1].0, still[1].1, still[2].0, still[2].1).0
        );
        let mut shifted = c.clone();
        shifted.gps_forward_of_ccrp_m = 20.;
        assert!(envelope(&shifted, 52., 4., 0., 10.)[1].0 < fast[1].0);
        assert!(envelope(&c, 52., 4., 0., 1000.).is_empty());
    }
    #[test]
    fn envelope_needs_fresh_selected_speed() {
        let c = SafetyConfig {
            enabled: true,
            draft_m: Some(2.),
            beam_m: Some(6.),
            envelope_speed_property: "speed.water_mps".into(),
            ..Default::default()
        };
        let own = Own {
            lat: Some(52.),
            lon: Some(4.),
            orientation: Some(0.),
            speed: Some(5.),
            age: 0.,
            status: "GPS".into(),
            ..Default::default()
        };
        assert!(
            visual_envelope(&c, &own, &BTreeMap::new(), 100.)
                .0
                .is_empty()
        );
        let mut values = BTreeMap::new();
        values.insert(
            "speed.water_mps".into(),
            Reading {
                value: 4.,
                unit: "m/s".into(),
                timestamp: 100.,
                source: "log".into(),
                sentence: "VHW".into(),
                offset_m: None,
            },
        );
        assert_eq!(visual_envelope(&c, &own, &values, 101.).0.len(), 5);
        assert!(visual_envelope(&c, &own, &values, 104.).0.is_empty());
        assert_ne!(
            Guard::default().evaluate(&c, "", &own, 101.).status,
            "Clear"
        );
    }
    #[test]
    fn positive_waterline_and_negative_keel_offsets() {
        let c = SafetyConfig {
            enabled: true,
            draft_m: Some(3.),
            ..Default::default()
        };
        assert_eq!(measured(&c, &reading(Some(1.)), 100.).clearance_m, Some(6.));
        assert_eq!(
            measured(&c, &reading(Some(-2.)), 100.).clearance_m,
            Some(6.)
        );
        assert!(measured(&c, &reading(None), 100.).clearance_m.is_none());
        let c = SafetyConfig {
            transducer_below_waterline_m: Some(1.),
            ..c
        };
        assert_eq!(measured(&c, &reading(None), 100.).clearance_m, Some(6.));
    }
    #[test]
    fn missing_chart_or_dr_never_clear() {
        let mut guard = Guard::default();
        let c = SafetyConfig {
            enabled: true,
            draft_m: Some(2.),
            look_ahead: true,
            beam_m: Some(5.),
            water_level_m: Some(0.),
            datum_confirmed: true,
            ..Default::default()
        };
        let own = Own {
            lat: Some(52.),
            lon: Some(4.),
            speed: Some(4.),
            course: Some(0.),
            status: "DR".into(),
            ..Default::default()
        };
        assert_eq!(
            guard.evaluate(&c, "chart.000", &own, 100.).status,
            "Unavailable"
        );
        assert_eq!(
            guard.evaluate(&c, "chart.mbtiles", &own, 100.).status,
            "Unavailable"
        );
    }
    #[test]
    fn no_arming_with_unknown_vessel_parameters() {
        assert!(
            SafetyConfig {
                enabled: true,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
