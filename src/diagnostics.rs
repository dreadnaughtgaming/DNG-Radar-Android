use crate::{
    model::{Shared, now},
    quality::QualitySnapshot,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

pub type Channels = BTreeMap<String, VecDeque<String>>;
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Diagnostics {
    pub quality: QualitySnapshot,
    pub channels: Channels,
}
#[derive(Default, Clone, Copy, Eq, PartialEq)]
pub enum Page {
    #[default]
    Application,
    Heartbeat,
    Validation,
    Plausibility,
    Integrity,
    Failed,
}
impl Page {
    pub const ALL: [Self; 6] = [
        Self::Application,
        Self::Heartbeat,
        Self::Validation,
        Self::Plausibility,
        Self::Integrity,
        Self::Failed,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "Application",
            Self::Heartbeat => "Heartbeat",
            Self::Validation => "Validation",
            Self::Plausibility => "Plausibility",
            Self::Integrity => "Integrity",
            Self::Failed => "Failed checks",
        }
    }
}
pub fn application_channel(name: &str) -> bool {
    let leaf = name.rsplit('/').next().unwrap_or(name).trim();
    !leaf.is_empty()
        && !Page::ALL
            .iter()
            .any(|p| p.label().eq_ignore_ascii_case(leaf))
        && !leaf.eq_ignore_ascii_case("Application logs")
}
pub fn channels(s: &Shared) -> Channels {
    s.logs
        .lock()
        .unwrap()
        .iter()
        .filter(|(key, _)| application_channel(key))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
pub fn snapshot(s: &Shared) -> Diagnostics {
    Diagnostics {
        quality: s.quality.lock().unwrap().snapshot(now()),
        channels: channels(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn application_channels_do_not_repeat_quality_pages_from_any_origin() {
        let (s, _) = Shared::new(Default::default());
        for name in [
            "Heartbeat",
            "Validation",
            "Remote / Plausibility",
            "remote / VALIDATION",
            "Integrity",
            "A / Failed checks",
            "Mayara stdout",
            "Server",
        ] {
            s.log(name, "sample");
        }
        let d = snapshot(&s);
        assert_eq!(
            d.channels.keys().map(String::as_str).collect::<Vec<_>>(),
            ["Mayara stdout", "Server"]
        );
        assert_eq!(
            Page::ALL
                .iter()
                .map(|p| p.label())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            6
        );
    }
}
