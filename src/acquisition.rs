//! Resolve manual acquisition only after new, unique, fresh upstream reports.
use crate::model::{Own, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Acquisition {
    pub status: String,
    pub track: Option<String>,
    pub lat: f64,
    pub lon: f64,
    pub requested: f64,
    pub epoch: u64,
    pub existing: BTreeSet<String>,
    pub candidate: Option<String>,
    pub candidate_stamp: f64,
}
pub fn begin(s: &mut State, id: &str, lat: f64, lon: f64, time: f64) -> anyhow::Result<()> {
    anyhow::ensure!(!id.is_empty() && id.len() <= 128, "Invalid marker identity");
    anyhow::ensure!(
        s.acquisitions.len() < 512 || s.acquisitions.contains_key(id),
        "Acquisition capacity reached"
    );
    s.acquisitions.insert(
        id.into(),
        Acquisition {
            status: "ACQUIRING".into(),
            lat,
            lon,
            requested: time,
            epoch: s.radar_epoch,
            existing: s.tracks.keys().cloned().collect(),
            ..Default::default()
        },
    );
    Ok(())
}
fn eligible(v: &Value, now: f64) -> bool {
    let t = v["received_time"].as_f64().unwrap_or(0.);
    now - t <= 5.
        && t <= now + 2.
        && !matches!(
            v["status"].as_str(),
            Some("lost" | "Lost" | "deleted" | "tentative" | "acquiring")
        )
}
pub fn update(s: &mut State, own: &Own, now: f64) {
    let mut options: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, a) in &mut s.acquisitions {
        if a.epoch != s.radar_epoch {
            a.status = "LOST · antenna session changed".into();
            a.track = None;
            continue;
        }
        if let Some(id) = &a.track {
            a.status = if s.tracks.get(id).is_some_and(|t| eligible(t, now)) {
                "TRACKING"
            } else {
                "LOST"
            }
            .into();
            continue;
        }
        if !matches!(a.status.as_str(), "ACQUIRING" | "AMBIGUOUS") {
            continue;
        }
        if now - a.requested > 30. {
            a.status = "NOT ACQUIRED · retry or identify track".into();
            continue;
        }
        let gate = 50. + 15. * (now - a.requested).clamp(0., 5.);
        let candidates = s
            .tracks
            .iter()
            .filter(|(id, t)| {
                !a.existing.contains(*id)
                    && eligible(t, now)
                    && t["received_time"].as_f64().unwrap_or(0.) >= a.requested
            })
            .filter(|(_, t)| {
                crate::model::track_position(t, own)
                    .is_some_and(|(lat, lon)| crate::nav::bearing(a.lat, a.lon, lat, lon).0 <= gate)
            })
            .map(|(id, _)| id.clone())
            .collect();
        options.insert(id.clone(), candidates);
    }
    for (marker, choices) in &options {
        let a = s.acquisitions.get_mut(marker).unwrap();
        let unique = choices.len() == 1
            && options.values().filter(|v| v.contains(&choices[0])).count() == 1
            && !s
                .markers
                .iter()
                .any(|m| m.id != *marker && m.track.as_ref() == choices.first());
        if !unique {
            a.candidate = None;
            a.status = if choices.is_empty() {
                "ACQUIRING"
            } else {
                "AMBIGUOUS"
            }
            .into();
            continue;
        }
        let id = &choices[0];
        let stamp = s.tracks[id]["received_time"].as_f64().unwrap_or(0.);
        if a.candidate.as_ref() == Some(id) && stamp > a.candidate_stamp {
            a.track = Some(id.clone());
            a.status = "TRACKING".into();
        } else if a.candidate.as_ref() != Some(id) {
            a.candidate = Some(id.clone());
            a.candidate_stamp = stamp;
        }
    }
    for m in &mut s.markers {
        if let Some(a) = s.acquisitions.get(&m.id) {
            m.track = a.track.clone();
            if let Some(t) = m.track.as_ref().and_then(|id| s.tracks.get_mut(id)) {
                t["classification"] = serde_json::json!(m.classification);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn target(t: f64) -> Value {
        json!({"received_time":t,"position":{"latitude":52.0001,"longitude":4.},"status":"tracking"})
    }
    #[test]
    fn waits_for_reports_then_detects_loss() {
        let mut s = State::default();
        begin(&mut s, "m", 52., 4., 100.).unwrap();
        s.tracks.insert("7".into(), target(101.));
        update(&mut s, &Own::default(), 101.);
        update(&mut s, &Own::default(), 102.);
        assert!(s.acquisitions["m"].track.is_none());
        s.tracks.insert("7".into(), target(103.));
        update(&mut s, &Own::default(), 103.);
        assert_eq!(s.acquisitions["m"].track.as_deref(), Some("7"));
        update(&mut s, &Own::default(), 110.);
        assert_eq!(s.acquisitions["m"].status, "LOST");
        s.radar_epoch += 1;
        update(&mut s, &Own::default(), 111.);
        assert!(s.acquisitions["m"].track.is_none());
    }
    #[test]
    fn old_and_ambiguous_targets_are_not_bound() {
        let mut s = State::default();
        s.tracks.insert("old".into(), target(100.));
        begin(&mut s, "m", 52., 4., 100.).unwrap();
        update(&mut s, &Own::default(), 101.);
        assert!(s.acquisitions["m"].candidate.is_none());
        s.tracks.insert("1".into(), target(101.));
        s.tracks.insert("2".into(), target(101.));
        update(&mut s, &Own::default(), 101.);
        assert_eq!(s.acquisitions["m"].status, "AMBIGUOUS");
        update(&mut s, &Own::default(), 131.);
        assert!(s.acquisitions["m"].status.starts_with("NOT ACQUIRED"));
    }
}
