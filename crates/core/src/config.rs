//! What the app remembers between runs: the last settings, the look, and the
//! presets people saved.

use crate::options::{Taken, TextSize};
use crate::settings::{Settings, patched, to_map};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::Path;

/// A trim belongs to the files it was made for. Presets do keep these.
const NOT_KEPT: &[&str] = &[
    "trim_start", "trim_end", "cut_only", "gif_start", "gif_len", "keep", "gif_keep", "gif_style", "canvas",
    "img_grade",
];
/// The same when these follow the first video.
const SUITED: &[&str] = &["crf", "preset", "audio"];

/// How the app itself behaves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// Width and height of the window.
    pub window: Option<(f32, f32)>,
    /// Width of the settings on the right.
    pub panel: Option<f32>,
    /// Of the accent, in degrees.
    pub hue: f32,
    pub text_size: TextSize,
    /// Show what comes out above the queue.
    pub preview: bool,
    /// Make a piece for real to show that.
    pub compare: bool,
    /// Be in the right-click menu of the file manager.
    pub right_click: bool,
    /// Say so when a batch is done and the window isn't in front.
    pub notify: bool,
    /// Play a sound then.
    pub sound: bool,
    /// Show the new files in their folder when a batch is done.
    pub reveal: bool,
    pub taken: Taken,
    /// Set quality and audio to suit the first video.
    pub suit: bool,
    /// Look for a new version at the start.
    pub updates: bool,
}

/// The purple of laxy.nl.
pub const PURPLE: f32 = 291.0;

impl Default for Prefs {
    fn default() -> Self {
        Self {
            window: None, panel: None, hue: PURPLE, text_size: TextSize::Normal, preview: true, compare: true,
            right_click: false, notify: true, sound: false, reveal: false, taken: Taken::Ask, suit: true,
            updates: true,
        }
    }
}

pub struct Config {
    pub settings: Settings,
    pub prefs: Prefs,
    pub presets: Map<String, Value>,
    /// Everything that was in the file. What this version doesn't know is
    /// written back untouched, so going back to v1 loses nothing.
    raw: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_raw(Map::new())
    }
}

impl Config {
    /// A missing or damaged file gives the defaults.
    pub fn load(file: &Path) -> Self {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        Self::from_raw(serde_json::from_str(&text).unwrap_or_default())
    }

    fn from_raw(raw: Map<String, Value>) -> Self {
        // Version 1 had names for six colors.
        let named = match raw.get("accent").and_then(Value::as_str) {
            Some("Blue") => 258.0,
            Some("Green") => 155.0,
            Some("Teal") => 202.0,
            Some("Rose") => 356.0,
            Some("Amber") => 76.0,
            _ => PURPLE,
        };
        let prefs = patched(&Prefs { hue: named, ..Default::default() }, &raw);
        let mut settings = Settings::default();
        settings.patch(&kept(raw.clone(), &prefs));
        let mut presets = raw.get("presets").and_then(Value::as_object).cloned().unwrap_or_default();
        presets.retain(|_, preset| preset.is_object());
        Self { settings, prefs, presets, raw }
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let mut map = self.raw.clone();
        map.extend(kept(self.settings.to_map(), &self.prefs));
        map.extend(to_map(&self.prefs));
        map.insert("presets".into(), json!(self.presets));
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Swapped in whole: half a file would wipe every saved preset.
        let part = file.with_added_extension("tmp");
        std::fs::write(&part, format!("{:#}", Value::Object(map)))?;
        std::fs::rename(part, file)
    }

    /// Everything as it was on the first day, except the presets.
    pub fn reset(&mut self) {
        let Prefs { window, panel, .. } = self.prefs;
        self.prefs = Prefs { window, panel, ..Default::default() };
        self.settings = Settings { tool: self.settings.tool, ..Default::default() };
    }
}

/// The settings that are remembered until the next time.
fn kept(mut map: Map<String, Value>, prefs: &Prefs) -> Map<String, Value> {
    let suited = if prefs.suit { SUITED } else { &[] };
    map.retain(|key, _| !NOT_KEPT.contains(&key.as_str()) && !suited.contains(&key.as_str()));
    map
}

/// The presets that come with the app. A preset only changes what it names.
pub fn builtin_presets() -> Vec<(&'static str, Map<String, Value>)> {
    let presets = [
        ("Discord Nitro · under 1 GB", json!({"mode": "Target size", "size": "1000", "codec": "H.265 (recommended)"})),
        ("Discord · under 20 MB", json!({"mode": "Target size", "size": "20", "codec": "H.265 (recommended)"})),
        ("Archive · top quality", json!({"mode": "Best quality", "codec": "H.265 (recommended)", "crf": 18, "preset": "slow"})),
        ("Smallest file · AV1", json!({"mode": "Target size", "size": "25", "codec": "AV1 (smallest, modern devices)"})),
    ];
    let whole = |preset: Value| {
        let mut map = preset.as_object().cloned().unwrap_or_default();
        map.insert("tab".into(), "Compress".into());
        map
    };
    presets.into_iter().map(|(name, preset)| (name, whole(preset))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Codec, Goal, Tool};

    #[test]
    fn a_v1_file_survives_a_round_trip() {
        let file = std::env::temp_dir().join(format!("laxy_config_{}.json", std::process::id()));
        let v1 = json!({"geometry": "869x1030+1+2", "tab": "GIF", "accent": "Teal", "crf": 30,
                        "gpu_ok": {"nvenc": true}, "presets": {"Mine": {"crf": 20}, "bad": 1}});
        std::fs::write(&file, v1.to_string()).unwrap();
        let mut config = Config::load(&file);
        assert_eq!((config.settings.tool, config.prefs.hue), (Tool::Gif, 202.0));
        assert_eq!(config.settings.crf, Settings::default().crf, "quality is not remembered");
        config.settings.tool = Tool::Audio;
        config.prefs.window = Some((1000.0, 700.0));
        config.save(&file).unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((&raw["geometry"], &raw["tab"]), (&v1["geometry"], &json!("Audio")));
        assert_eq!((&raw["gpu_ok"], &raw["presets"]), (&v1["gpu_ok"], &json!({"Mine": {"crf": 20}})));
        assert_eq!((&raw["accent"], &raw["crf"]), (&v1["accent"], &v1["crf"]), "v1 finds its own values back");
        assert_eq!(Config::load(&file).prefs.window, Some((1000.0, 700.0)));
        // Quality is remembered once it doesn't follow the first video.
        (config.prefs.suit, config.settings.crf) = (false, 19);
        config.save(&file).unwrap();
        assert_eq!(Config::load(&file).settings.crf, 19);
        config.reset();
        assert_eq!((config.settings.crf, config.settings.tool), (Settings::default().crf, Tool::Audio));
        assert!(config.presets.contains_key("Mine") && config.prefs.window.is_some());
        std::fs::write(&file, "{ half").unwrap();
        assert_eq!(Config::load(&file).settings, Settings::default());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn every_builtin_preset_applies_in_full() {
        for (name, preset) in builtin_presets() {
            let mut s = Settings::default();
            s.patch(&preset);
            let after = s.to_map();
            assert!(preset.iter().all(|(key, value)| after.get(key) == Some(value)), "{name}");
        }
        let mut s = Settings::default();
        s.patch(&builtin_presets()[3].1);
        assert_eq!((s.goal, s.codec), (Goal::Target, Codec::Av1));
    }
}
