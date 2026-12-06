//! Operator controls are gated by the selected source's identity and advertised capabilities.
use crate::model::State;
use serde_json::{Value, json};

pub const NM: u32 = 1852;
const HALO24_MAX: u32 = 48 * NM;
// Provisional HALO24 metre requests when the radar has not published a step table.
// The displayed range is always the one the source actually reports.
const HALO_FALLBACK: &[u32] = &[
    50, 116, 231, 463, 926, 1389, 1852, 2778, 3704, 5556, 7408, 11112, 14816, 22224, 29632, 44448,
    59264, 66672, 88896,
];
pub fn annotate(mut caps: Value, discovery: &Value) -> Value {
    if caps.is_object() {
        caps["dngSource"] = json!({"model":discovery.get("model"),"address":discovery.get("radarIpAddress"),"replay":discovery["replay"].as_bool().unwrap_or(false)});
    }
    caps
}
fn model24(value: &str) -> bool {
    // Ignore punctuation/spaces in model names; never mistake a 240/2400 or a generic HALO for a 24.
    let clean: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    clean
        .strip_prefix("NAVICO")
        .or_else(|| clean.strip_prefix("SIMRAD"))
        .unwrap_or(&clean)
        .strip_prefix("HALO24")
        .is_some_and(|rest| rest.is_empty() || matches!(rest, "A" | "B"))
}
fn is_halo24(s: &State) -> bool {
    for m in [
        s.controls["modelName"]["value"].as_str(),
        s.caps["dngSource"]["model"].as_str(),
    ]
    .into_iter()
    .flatten()
    {
        if model24(m) {
            return true;
        }
        if !matches!(
            m.trim().to_ascii_uppercase().as_str(),
            "" | "HALO" | "UNKNOWN"
        ) {
            return false;
        }
    }
    model24(&s.radar) || model24(&s.radar_id)
}
fn number(v: &Value) -> Option<u32> {
    v.as_f64()
        .filter(|n| n.is_finite() && *n > 0. && *n <= u32::MAX as f64 && n.fract() == 0.)
        .map(|n| n as u32)
}
fn enum_id(v: &Value) -> Option<i32> {
    v.as_f64()
        .filter(|n| n.fract() == 0. && *n >= 0. && *n <= i32::MAX as f64)
        .map(|n| n as i32)
}
fn numbers(v: &Value) -> Vec<u32> {
    let mut n: Vec<_> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(number)
        .collect();
    n.sort_unstable();
    n.dedup();
    n
}
pub fn writable(s: &State, key: &str) -> bool {
    s.online
        && s.caps["dngSource"]["replay"] != true
        && s.caps["controls"][key]["isReadOnly"] != true
        && s.controls[key]["allowed"] != false
}
pub fn modes(s: &State) -> Vec<(i32, String)> {
    let def = &s.caps["controls"]["mode"];
    let mut m: Vec<_> = def["descriptions"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let n = k.parse::<i32>().ok()?;
            let label = v.as_str()?.trim();
            if label.is_empty()
                || n < 0
                || def["validValues"]
                    .as_array()
                    .is_some_and(|a| !a.iter().any(|v| enum_id(v) == Some(n)))
                || def["minValue"].as_f64().is_some_and(|min| (n as f64) < min)
                || def["maxValue"].as_f64().is_some_and(|max| (n as f64) > max)
            {
                return None;
            }
            Some((n, label.to_string()))
        })
        .collect();
    m.sort_by_key(|v| v.0);
    m
}
pub fn reported_mode(controls: &Value, caps: &Value) -> Option<String> {
    let val = &controls["mode"]["value"];
    let id = enum_id(val).or_else(|| val.as_str()?.parse::<i32>().ok());
    id.and_then(|n| {
        caps["controls"]["mode"]["descriptions"]
            .get(n.to_string())?
            .as_str()
    })
    .or_else(|| val.as_str())
    .map(str::to_owned)
}
pub fn mode_label(name: &str) -> &str {
    if name.eq_ignore_ascii_case("Harbor") || name.eq_ignore_ascii_case("Harbour") {
        "Harbour · close navigation"
    } else {
        name
    }
}
fn bird(controls: &Value, caps: &Value) -> bool {
    reported_mode(controls, caps).is_some_and(|name| name.eq_ignore_ascii_case("Bird"))
}
fn unit_matches(a: &Value, b: &Value, ca: &Value, cb: &Value) -> bool {
    let serial = |c: &Value| {
        c["serialNumber"]["value"]
            .as_str()
            .filter(|v| !v.is_empty() && *v != "0")
            .map(str::to_owned)
    };
    if let (Some(x), Some(y)) = (serial(ca), serial(cb)) {
        return x == y;
    }
    let addr = |v: &Value| {
        v["dngSource"]["address"]
            .as_str()?
            .parse::<std::net::Ipv4Addr>()
            .ok()
            .filter(|ip| !ip.is_unspecified())
    };
    addr(a).is_some_and(|addr_a| Some(addr_a) == addr(b))
}
fn both_bird(s: &State) -> bool {
    is_halo24(s)
        && bird(&s.controls, &s.caps)
        && s.caps["hasDualRange"] == true
        && s.radars.iter().any(|(id, r)| {
            id != &s.radar_id
                && r.online
                && r.caps["hasDualRange"] == true
                && unit_matches(&s.caps, &r.caps, &s.controls, &r.controls)
                && bird(&r.controls, &r.caps)
        })
}
pub struct Ranges {
    pub choices: Vec<u32>,
    pub model_max: Option<u32>,
    pub dual_bird: bool,
}
impl Ranges {
    pub fn for_source(s: &State) -> Self {
        let model_max = is_halo24(s).then_some(HALO24_MAX);
        let dual_bird = both_bird(s);
        let d = &s.caps["controls"]["range"];
        let max = [
            model_max,
            dual_bird.then_some(24 * NM),
            number(&s.caps["maxRange"]),
            number(&d["maxValue"]),
        ]
        .into_iter()
        .flatten()
        .min();
        let min = [
            model_max.map(|_| 50),
            number(&s.caps["minRange"]),
            number(&d["minValue"]),
        ]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(1);
        let mut listed = numbers(&s.caps["supportedRanges"]);
        let allowed = numbers(&d["validValues"]);
        if listed.is_empty() {
            listed = allowed
        } else if !allowed.is_empty() {
            listed.retain(|n| allowed.binary_search(n).is_ok())
        }
        let has_list = [&s.caps["supportedRanges"], &d["validValues"]]
            .iter()
            .any(|v| v.as_array().is_some_and(|a| !a.is_empty()));
        if !has_list && let Some(cap) = max {
            if model_max.is_some() {
                listed = HALO_FALLBACK.to_vec();
            }
            // Unknown model: only offer endpoints actually declared by the source.
            listed.push(cap);
            if min > 1
                || number(&s.caps["minRange"]) == Some(1)
                || number(&d["minValue"]) == Some(1)
            {
                listed.push(min);
            }
            listed.sort_unstable();
            listed.dedup();
        }
        listed.retain(|n| *n >= min && max.is_none_or(|v| *n <= v));
        Self {
            choices: listed,
            model_max,
            dual_bird,
        }
    }
}
pub fn format_range(m: u32) -> String {
    if m >= NM && m % NM == 0 {
        format!("{} NM · {m} m", m / NM)
    } else if m >= NM {
        format!("{:.2} NM · {m} m", m as f64 / NM as f64)
    } else {
        format!("{m} m")
    }
}
pub fn check(s: &State, id: &str, value: &Value) -> anyhow::Result<()> {
    anyhow::ensure!(
        writable(s, id),
        "This control is unavailable or read-only on the selected radar"
    );
    match id {
        "range" => anyhow::ensure!(
            number(&value["value"]).is_some_and(|m| Ranges::for_source(s).choices.contains(&m)),
            "Range is outside the available steps for this radar and mode"
        ),
        "mode" => anyhow::ensure!(
            enum_id(&value["value"]).is_some_and(|i| modes(s).iter().any(|(n, _)| *n == i)),
            "Mode is not advertised by this radar"
        ),
        _ => {}
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn halo() -> State {
        let mut s = State::default();
        s.online = true;
        s.radar = "Jeffrey's dome".into();
        s.caps = annotate(json!({}), &json!({"model":"HALO24"}));
        s
    }
    #[test]
    fn limits_use_identity_and_the_intersection_of_hardware_steps() {
        let mut s = halo();
        assert_eq!(Ranges::for_source(&s).choices.last(), Some(&88896));
        s.caps["supportedRanges"] = json!([177792, 88896, 7408, 1852, 50, 0, 50]);
        s.caps["controls"] = json!({"range":{"validValues":[50,1852,7408,88896],"maxValue":7408}});
        assert_eq!(Ranges::for_source(&s).choices, vec![50, 1852, 7408]);
        assert!(check(&s, "range", &json!({"value":88896})).is_err());
        s.caps["controls"]["range"] = json!({"validValues":[463]});
        assert!(Ranges::for_source(&s).choices.is_empty());
        s.caps = annotate(
            json!({"maxRange":120000,"supportedRanges":[88896,120000]}),
            &json!({"model":"HALO2000"}),
        );
        s.radar = "HALO24".into();
        assert_eq!(Ranges::for_source(&s).choices.last(), Some(&120000));
        s.caps = json!({});
        s.radar = "Unknown scanner".into();
        assert!(Ranges::for_source(&s).choices.is_empty());
    }
    #[test]
    fn modes_come_from_each_source_and_disallowed_writes_fail() {
        let mut s = halo();
        s.caps["controls"]["mode"] =
            json!({"descriptions":{"2":"Harbor","9":"Bird","16":"Weather"},"validValues":[2,9]});
        s.controls["mode"] = json!({"value":9});
        assert_eq!(reported_mode(&s.controls, &s.caps).as_deref(), Some("Bird"));
        assert_eq!(modes(&s), vec![(2, "Harbor".into()), (9, "Bird".into())]);
        assert!(check(&s, "mode", &json!({"value":5})).is_err());
        s.controls["mode"]["allowed"] = json!(false);
        assert!(check(&s, "mode", &json!({"value":9})).is_err());
        s.controls["mode"]["allowed"] = json!(true);
        s.caps["dngSource"]["replay"] = json!(true);
        assert!(!writable(&s, "mode"));
    }
}
