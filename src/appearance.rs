//! Display preferences belong to this workstation, never to the server's sensor configuration.
use eframe::egui::{self, Color32 as C};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Bridge,
    Daylight,
    NightAmber,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Preferences {
    theme: Theme,
}
impl Theme {
    pub const ALL: [Self; 3] = [Self::Bridge, Self::Daylight, Self::NightAmber];
    pub fn name(self) -> &'static str {
        match self {
            Self::Bridge => "Bridge blue",
            Self::Daylight => "Daylight",
            Self::NightAmber => "Night amber",
        }
    }
    pub fn read(dir: &Path) -> Self {
        std::fs::read(dir.join("appearance.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Preferences>(&b).ok())
            .unwrap_or_default()
            .theme
    }
    pub fn save(self, dir: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(dir)?;
        let path = dir.join("appearance.json");
        let temp = dir.join(format!("appearance-{:x}.tmp", rand::random::<u64>()));
        let result = (|| -> anyhow::Result<()> {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            f.write_all(&serde_json::to_vec_pretty(&Preferences { theme: self })?)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&temp, &path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temp);
        }
        result
    }
    pub fn install(self, ctx: &egui::Context) {
        let mut st = (*ctx.style()).clone();
        let rgb = C::from_rgb;
        let (mut v, bg, window, field, text, accent, normal, hover, select, warn) = match self {
            Self::Bridge => (
                egui::Visuals::dark(),
                rgb(8, 21, 32),
                rgb(11, 29, 43),
                rgb(10, 27, 40),
                rgb(188, 215, 235),
                rgb(110, 190, 224),
                rgb(24, 46, 62),
                rgb(30, 76, 96),
                rgb(20, 111, 132),
                rgb(255, 188, 77),
            ),
            Self::Daylight => (
                egui::Visuals::light(),
                rgb(228, 237, 242),
                rgb(249, 251, 252),
                rgb(255, 255, 255),
                rgb(22, 43, 55),
                rgb(4, 84, 111),
                rgb(208, 221, 227),
                rgb(181, 212, 221),
                rgb(149, 205, 220),
                rgb(132, 59, 0),
            ),
            Self::NightAmber => (
                egui::Visuals::dark(),
                rgb(19, 15, 12),
                rgb(30, 23, 18),
                rgb(22, 17, 13),
                rgb(221, 191, 150),
                rgb(230, 172, 100),
                rgb(53, 39, 29),
                rgb(80, 56, 33),
                rgb(106, 73, 39),
                rgb(255, 163, 97),
            ),
        };
        v.panel_fill = bg;
        v.window_fill = window;
        v.extreme_bg_color = field;
        v.override_text_color = Some(text);
        v.hyperlink_color = accent;
        v.warn_fg_color = warn;
        v.faint_bg_color = field;
        v.widgets.inactive.weak_bg_fill = normal;
        v.widgets.inactive.bg_fill = normal;
        v.widgets.hovered.weak_bg_fill = hover;
        v.widgets.hovered.bg_fill = hover;
        v.widgets.active.weak_bg_fill = select;
        v.widgets.active.bg_fill = select;
        v.selection.bg_fill = select;
        v.selection.stroke.color = text;
        st.visuals = v;
        st.spacing.button_padding = egui::vec2(12., 7.);
        st.spacing.item_spacing = egui::vec2(8., 7.);
        st.spacing.slider_width = 185.;
        ctx.set_theme(if self == Self::Daylight {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        ctx.set_style(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn station_theme_survives_reopen_without_touching_server_or_other_display() {
        let root = std::env::temp_dir().join(format!("dng-appearance-{:x}", rand::random::<u64>()));
        let a = root.join("A");
        let b = root.join("B");
        assert_eq!(Theme::read(&a), Theme::Bridge);
        Theme::Daylight.save(&a).unwrap();
        Theme::NightAmber.save(&b).unwrap();
        let ctx = egui::Context::default();
        Theme::read(&a).install(&ctx);
        assert!(!ctx.style().visuals.dark_mode);
        assert_eq!(Theme::read(&b), Theme::NightAmber);
        assert!(!a.join("config.json").exists());
        Theme::NightAmber.save(&a).unwrap();
        Theme::read(&a).install(&ctx);
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(ctx.style().visuals.panel_fill, C::from_rgb(19, 15, 12));
        std::fs::remove_dir_all(root).unwrap();
    }
}
