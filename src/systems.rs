//! Master-owned sensor, contact and alert state. Clients consume the same result.
use crate::model::{Shared, now};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Information,
    Warning,
    Critical,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Comparison {
    Below,
    Above,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub source_id: String,
    pub property: String,
    pub comparison: Comparison,
    pub limit: f64,
    pub hysteresis: f64,
    pub delay_s: f64,
    pub severity: Severity,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            id: format!("rule-{:08x}", rand::random::<u32>()),
            name: "New sensor rule".into(),
            enabled: false,
            source_id: String::new(),
            property: "voltage.volts".into(),
            comparison: Comparison::Below,
            limit: 12.,
            hysteresis: 0.3,
            delay_s: 0.,
            severity: Severity::Warning,
        }
    }
}
impl Rule {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.id.is_empty()
                && self.id.len() <= 80
                && self.name.len() <= 120
                && self.property.len() <= 80
                && self.source_id.len() <= 80,
            "Invalid alert rule labels"
        );
        anyhow::ensure!(
            self.limit.is_finite()
                && self.hysteresis.is_finite()
                && self.hysteresis >= 0.
                && self.delay_s.is_finite()
                && (0.0..=3600.).contains(&self.delay_s),
            "Invalid alert threshold/hysteresis/delay"
        );
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Alert {
    pub id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub source: String,
    pub active: bool,
    pub acknowledged: bool,
    pub first: f64,
    pub last: f64,
    pub cleared_at: Option<f64>,
    pub occurrences: u64,
}
#[derive(Default)]
pub struct Alerts {
    items: BTreeMap<String, Alert>,
    seen: BTreeSet<String>,
    delays: BTreeMap<String, f64>,
}
impl Alerts {
    pub fn begin(&mut self) {
        self.seen.clear();
    }
    pub fn active(&self, id: &str) -> bool {
        self.items.get(id).is_some_and(|a| a.active)
    }
    pub fn condition(
        &mut self,
        id: &str,
        severity: Severity,
        title: &str,
        detail: String,
        source: &str,
        active: bool,
        t: f64,
    ) {
        self.seen.insert(id.into());
        if active {
            let a = self.items.entry(id.into()).or_insert(Alert {
                id: id.into(),
                severity,
                title: title.into(),
                detail: detail.clone(),
                source: source.into(),
                active: false,
                acknowledged: false,
                first: t,
                last: t,
                cleared_at: None,
                occurrences: 0,
            });
            if !a.active {
                a.first = t;
                a.acknowledged = false;
                a.occurrences += 1;
            }
            if severity > a.severity {
                a.acknowledged = false;
            }
            a.severity = severity;
            a.title = title.into();
            a.detail = detail;
            a.source = source.into();
            a.active = true;
            a.last = t;
            a.cleared_at = None;
        } else if let Some(a) = self.items.get_mut(id) {
            if a.active {
                a.active = false;
                a.cleared_at = Some(t);
                a.last = t;
            }
        }
    }
    pub fn acknowledge(&mut self, id: &str) {
        if let Some(a) = self.items.get_mut(id) {
            a.acknowledged = true;
        }
    }
    pub fn acknowledge_all(&mut self) {
        for a in self.items.values_mut() {
            if a.active {
                a.acknowledged = true;
            }
        }
    }
    pub fn finish(&mut self, t: f64) -> Vec<Alert> {
        for (id, a) in &mut self.items {
            if a.active && !self.seen.contains(id) {
                a.active = false;
                a.cleared_at = Some(t);
            }
        }
        while self.items.len() > 256 {
            let key = self
                .items
                .iter()
                .filter(|(_, a)| !a.active)
                .min_by(|a, b| a.1.last.total_cmp(&b.1.last))
                .map(|(k, _)| k.clone());
            if let Some(k) = key {
                self.items.remove(&k);
            } else {
                break;
            }
        }
        let mut v: Vec<Alert> = self.items.values().cloned().collect();
        v.sort_by(|a, b| {
            b.active
                .cmp(&a.active)
                .then(b.severity.cmp(&a.severity))
                .then(b.first.total_cmp(&a.first))
        });
        v
    }
    fn rules(
        &mut self,
        rules: &[Rule],
        values: &BTreeMap<String, crate::sensors::Reading>,
        t: f64,
    ) {
        for rule in rules.iter().filter(|r| r.enabled) {
            let id = format!("rule:{}", rule.id);
            let key = if rule.source_id.is_empty() {
                rule.property.clone()
            } else {
                format!("{}::{}", rule.source_id, rule.property)
            };
            let old = self.active(&id);
            let Some(v) = values.get(&key) else {
                self.condition(
                    &id,
                    rule.severity,
                    &rule.name,
                    "No fresh measurement to confirm this rule’s recovery".into(),
                    &rule.source_id,
                    old,
                    t,
                );
                continue;
            };
            let threshold = rule.limit
                + if old {
                    match rule.comparison {
                        Comparison::Below => rule.hysteresis,
                        Comparison::Above => -rule.hysteresis,
                    }
                } else {
                    0.
                };
            let triggered = match rule.comparison {
                Comparison::Below => v.value < threshold,
                Comparison::Above => v.value > threshold,
            };
            let active = if triggered {
                let first = *self.delays.entry(id.clone()).or_insert(t);
                old || t - first >= rule.delay_s
            } else {
                self.delays.remove(&id);
                false
            };
            self.condition(
                &id,
                rule.severity,
                &rule.name,
                format!(
                    "{} = {:.3} {} (limit {:.3})",
                    rule.property, v.value, v.unit, rule.limit
                ),
                &v.source,
                active,
                t,
            );
        }
    }
}
pub async fn run(s: Arc<Shared>) {
    let mut workers = crate::sensors::Workers::default();
    let mut alerts = Alerts::default();
    let mut fusions = BTreeMap::<String, crate::fusion::Engine>::new();
    let mut guard = crate::safety::Guard::default();
    let mut timer = tokio::time::interval(std::time::Duration::from_millis(200));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        if s.stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let c = s.config.lock().unwrap().clone();
        workers.sync(&s, &c.inputs);
        let t = now();
        let (statuses, values) = {
            let mut h = s.hub.lock().unwrap();
            h.configure_virtual(&c);
            if !c.demo {
                h.compose(&mut s.nav.lock().unwrap(), t);
            }
            h.snapshot(t)
        };
        s.quality.lock().unwrap().configure(c.quality.clone());
        let children = s.radars.lock().unwrap().clone();
        // Mayara AIS and local AIS are shared own-vessel observations; each radar retains its own ARPA namespace.
        for child in children.values() {
            let ais = child.state.lock().unwrap().ais.clone();
            let mut root = s.state.lock().unwrap();
            for (id, v) in ais {
                if root.ais.get(&id).is_none_or(|o| {
                    v["received_time"].as_f64().unwrap_or(0.)
                        > o["received_time"].as_f64().unwrap_or(0.)
                }) {
                    root.ais.insert(id, v);
                }
            }
        }
        let state = s.snapshot();
        let commands: Vec<Value> = s.system_commands.lock().unwrap().drain(..).collect();
        for command in commands
            .iter()
            .filter(|v| v["kind"].as_str().unwrap_or("").starts_with("alert_"))
        {
            match command["kind"].as_str() {
                Some("alert_ack") => {
                    if let Some(id) = command["id"].as_str() {
                        alerts.acknowledge(id)
                    }
                }
                Some("alert_ack_all") => alerts.acknowledge_all(),
                _ => {}
            }
        }
        let mut contacts = vec![];
        let mut ids: Vec<String> = children.keys().cloned().collect();
        if ids.is_empty() {
            ids.push(state.radar_id.clone());
        }
        fusions.retain(|id, _| ids.contains(id));
        for id in ids {
            let view = state.view(&id);
            let fusion = fusions.entry(id.clone()).or_default();
            let _ = fusion.update(&view, &c.fusion, t);
            for command in commands.iter().filter(|v| {
                v["kind"].as_str().unwrap_or("").starts_with("fusion_")
                    && v["antenna_id"].as_str().unwrap_or(&state.radar_id) == id
            }) {
                if let Err(e) = fusion.command(command, &view) {
                    s.log("Contacts", format!("{id}: {e}"));
                }
            }
            let result = fusion.update(&view, &c.fusion, t);
            if let Some(child) = children.get(&id) {
                child.state.lock().unwrap().contacts = result.clone();
            }
            contacts.extend(result);
        }
        let mut safety = crate::safety::measured(&c.safety, &values, t);
        safety.chart = guard.evaluate(&c.safety, &c.chart, &state.own, t);
        (safety.envelope, safety.envelope_status) =
            crate::safety::visual_envelope(&c.safety, &state.own, &values, t);
        alerts.begin();
        let low = if c.safety.enabled {
            match safety.clearance_m {
                Some(v) => {
                    v < c.safety.clearance_m + if alerts.active("depth:low") { 0.3 } else { 0. }
                }
                None => alerts.active("depth:low"),
            }
        } else {
            false
        };
        alerts.condition(
            "depth:low",
            Severity::Critical,
            "Under-keel clearance",
            safety
                .clearance_m
                .map(|v| format!("Clearance {v:.2} m; minimum {:.2} m", c.safety.clearance_m))
                .unwrap_or_else(|| {
                    "Last shallow-water alarm; fresh depth/reference is unavailable".into()
                }),
            &safety.depth_source,
            low,
            t,
        );
        alerts.condition(
            "depth:unavailable",
            Severity::Warning,
            "Depth monitoring unavailable",
            safety.depth_status.clone(),
            &safety.depth_source,
            c.safety.enabled && safety.clearance_m.is_none(),
            t,
        );
        let chart_armed = c.safety.enabled && c.safety.look_ahead;
        let chart_danger = chart_armed
            && (safety.chart.status == "HAZARD"
                || (alerts.active("chart:hazard") && safety.chart.status != "Assessed"));
        alerts.condition(
            "chart:hazard",
            Severity::Critical,
            "Chart danger ahead",
            safety.chart.detail.clone(),
            "ENC",
            chart_danger,
            t,
        );
        alerts.condition(
            "chart:unavailable",
            Severity::Warning,
            "Chart look-ahead unavailable",
            safety.chart.detail.clone(),
            "ENC",
            chart_armed && safety.chart.status == "Unavailable",
            t,
        );
        for status in &statuses {
            alerts.condition(
                &format!("sensor:{}", status.id),
                Severity::Warning,
                "Required sensor unavailable",
                format!("{}: {} {}", status.name, status.health, status.last_error),
                &status.id,
                status.enabled
                    && status.required
                    && matches!(status.health.as_str(), "No data" | "Stale"),
                t,
            );
        }
        alerts.condition(
            "navigation:lost",
            if state.own.age > 120. {
                Severity::Critical
            } else {
                Severity::Warning
            },
            "GPS unavailable",
            format!(
                "{} · last measured fix {:.1} s ago",
                state.own.status, state.own.age
            ),
            &state.own.position_source,
            state.own.lat.is_some() && state.own.age >= 10.,
            t,
        );
        for contact in &contacts {
            if contact.status.contains("diverging") {
                alerts.condition(
                    &format!("contact:{}", contact.id),
                    Severity::Warning,
                    "AIS/ARPA association uncertain",
                    format!("{}: {}", contact.label, contact.status),
                    &contact.id,
                    true,
                    t,
                );
            }
        }
        alerts.rules(&c.alert_rules, &values, t);
        let messages = alerts.finish(t);
        for a in &messages {
            let old = state.alerts.iter().find(|v| v.id == a.id);
            if old.is_none_or(|o| {
                o.active != a.active
                    || o.acknowledged != a.acknowledged
                    || o.occurrences != a.occurrences
                    || o.severity != a.severity
            }) {
                s.log(
                    "Alerts",
                    format!(
                        "{} · {:?} · {} · {} · {}",
                        a.id,
                        a.severity,
                        if a.active { "ACTIVE" } else { "CLEARED" },
                        if a.acknowledged { "ACK" } else { "UNACK" },
                        a.detail
                    ),
                );
            }
        }
        for contact in contacts
            .iter()
            .filter(|c| c.radar_id.is_some() && c.ais_id.is_some())
        {
            if state
                .contacts
                .iter()
                .find(|v| v.id == contact.id)
                .is_none_or(|v| {
                    v.radar_id != contact.radar_id || v.association != contact.association
                })
            {
                s.log(
                    "Contacts",
                    format!(
                        "{} linked to {:?} ({})",
                        contact.label, contact.radar_id, contact.association
                    ),
                );
            }
        }
        let mut state = s.state.lock().unwrap();
        if children.is_empty() {
            state.contacts = contacts;
        }
        state.sensors = statuses;
        state.measurements = values;
        state.safety = safety;
        state.alerts = messages;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ack_does_not_clear_and_new_occurrence_rearms() {
        let mut a = Alerts::default();
        a.begin();
        a.condition(
            "depth",
            Severity::Critical,
            "Depth",
            "low".into(),
            "d",
            true,
            100.,
        );
        a.acknowledge("depth");
        assert!(a.items["depth"].active && a.items["depth"].acknowledged);
        a.condition(
            "depth",
            Severity::Critical,
            "Depth",
            "recovered".into(),
            "d",
            false,
            101.,
        );
        a.condition(
            "depth",
            Severity::Critical,
            "Depth",
            "low".into(),
            "d",
            true,
            102.,
        );
        assert!(!a.items["depth"].acknowledged);
        assert_eq!(a.items["depth"].occurrences, 2);
    }
    #[test]
    fn hysteresis_delay_and_stale_hold() {
        let rule = Rule {
            enabled: true,
            id: "v".into(),
            delay_s: 2.,
            ..Default::default()
        };
        let reading = |value| {
            BTreeMap::from([(
                "voltage.volts".into(),
                crate::sensors::Reading {
                    value,
                    unit: "V".into(),
                    source: "battery".into(),
                    timestamp: 100.,
                    sentence: "XDR".into(),
                    offset_m: None,
                },
            )])
        };
        let mut a = Alerts::default();
        a.rules(std::slice::from_ref(&rule), &reading(11.), 100.);
        assert!(!a.active("rule:v"));
        a.rules(std::slice::from_ref(&rule), &reading(11.), 103.);
        assert!(a.active("rule:v"));
        a.rules(std::slice::from_ref(&rule), &BTreeMap::new(), 104.);
        assert!(a.active("rule:v"));
        a.rules(std::slice::from_ref(&rule), &reading(12.1), 105.);
        assert!(a.active("rule:v"));
        a.rules(&[rule], &reading(12.4), 106.);
        assert!(!a.active("rule:v"));
    }
}
