//! One struct for every control in the app. The interface edits it directly,
//! the planner reads it, and it is the config file and preset format too.

use crate::grade::Grade;
use crate::layers::{Canvas, Color};
use crate::options::*;
use crate::text::parse_time;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// Field names are the keys v1 wrote, so its config and presets still load.
/// Text fields stay as typed; the methods below turn them into numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(rename = "tab")]
    pub tool: Tool,
    #[serde(rename = "mode")]
    pub goal: Goal,
    pub outdir: String,
    pub advanced: bool,

    pub codec: Codec,
    pub hardware: Hardware,
    pub crf: u32,
    pub preset: Preset,
    pub size: String,
    pub parts: Parts,
    pub resolution: Resolution,
    pub fps: Fps,
    pub audio: AudioMode,
    /// 1 leaves it as it is.
    pub volume: f64,
    pub audio_track: AudioTrack,
    pub rotate: Rotate,
    pub crop: Crop,
    pub denoise: Denoise,
    pub speed: Speed,
    pub cut_only: bool,
    /// Go down in resolution when a size limit is too tight for the original.
    pub shrink_to_fit: bool,
    #[serde(skip)]
    pub subtitles: Subtitles,
    /// Put the whole queue in one file, in its order.
    #[serde(skip)]
    pub join: bool,

    /// The range that counts for every file, when they share one.
    #[serde(flatten)]
    pub cut: Cut,

    #[serde(rename = "dither")]
    pub gif_dither: GifDither,
    pub gif_format: GifFormat,
    pub gif_speed: GifSpeed,
    pub gif_direction: GifDirection,
    pub gif_colors: GifColors,
    /// 1 to 100, for the formats that lose something.
    pub gif_quality: u32,
    pub gif_size: GifSize,
    pub gif_custom_w: String,
    pub gif_custom_h: String,
    pub gif_dedupe: bool,
    pub gif_max: ImgMax,
    pub gif_fit: GifFit,
    /// Seconds that each still picture shows.
    pub gif_still: String,
    /// Seconds that parts of a loop take to fade into each other.
    pub gif_blend: f64,
    pub gif_style: GifStyle,

    pub img_format: ImgFormat,
    pub img_quality: ImgQuality,
    pub img_resize: ImgResize,
    pub img_max: ImgMax,
    pub img_rotate: Rotate,
    pub img_strip: bool,
    pub img_grade: Grade,
    pub img_custom_w: String,
    pub img_custom_h: String,
    pub img_fit: GifFit,
    /// These go from 0 to 1, and 0 changes nothing.
    pub img_denoise: f64,
    pub img_corners: f64,
    pub img_border: f64,
    pub img_border_color: Color,

    pub aud_format: AudFormat,
    pub aud_quality: AudQuality,
    pub aud_speed: Speed,
    pub aud_track: AudioTrack,
    pub aud_normalize: bool,

    pub dl_resolution: DlResolution,
    pub dl_cookies: DlCookies,
    pub dl_audio: bool,
    #[serde(skip)]
    pub dl_playlist: bool,
}

/// How a whole loop looks. The numbers without a unit go from 0 to 1, and 0
/// changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GifStyle {
    pub grade: Grade,
    pub rotate: Rotate,
    /// Make one color see-through.
    pub clear: bool,
    pub clear_color: Color,
    /// How much a color may differ and still count.
    pub clear_reach: f64,
    pub corners: f64,
    pub border: f64,
    pub border_color: Color,
    /// Seconds.
    pub fade_in: f64,
    pub fade_out: f64,
    pub pause: f64,
    pub plays: GifPlays,
}

impl Default for GifStyle {
    fn default() -> Self {
        Self {
            grade: Grade::default(),
            rotate: Rotate::Off,
            clear: false,
            clear_color: [0, 255, 0],
            clear_reach: 0.3,
            corners: 0.0,
            border: 0.0,
            border_color: [255; 3],
            fade_in: 0.0,
            fade_out: 0.0,
            pause: 0.0,
            plays: GifPlays::Forever,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Subtitles {
    #[default]
    Off,
    /// A subtitle file with the same name next to each video.
    Auto,
    File(PathBuf),
}

/// A start and an optional end, in seconds.
pub type Trim = (f64, Option<f64>);

/// Which part of a file to use and what to write on it, as typed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub trim_start: String,
    pub trim_end: String,
    pub gif_start: String,
    pub gif_len: String,
    /// More parts of the same file, as (start, end) and (start, length).
    pub keep: Vec<(String, String)>,
    pub gif_keep: Vec<(String, String)>,
    /// What is on a loop or a picture, and on a video.
    pub canvas: Canvas,
    pub film: Canvas,
}

impl Default for Cut {
    fn default() -> Self {
        Self {
            trim_start: String::new(),
            trim_end: String::new(),
            gif_start: "0".into(),
            gif_len: "5".into(),
            keep: Vec::new(),
            gif_keep: Vec::new(),
            canvas: Canvas::default(),
            film: Canvas::default(),
        }
    }
}

/// `Ok(None)` when both fields are empty.
fn range(start: &str, end: &str) -> Result<Option<Trim>, &'static str> {
    const BAD: &str = "Trim times must be seconds or mm:ss (e.g. 1:30).";
    let field = |text: &str| match text.trim() {
        "" => Ok(None),
        t => parse_time(t).map(Some).ok_or(BAD),
    };
    let (start, end) = (field(start)?.unwrap_or(0.0), field(end)?);
    if end.is_some_and(|end| end <= start) {
        return Err("Trim end must be after trim start.");
    }
    Ok((start > 0.0 || end.is_some()).then_some((start, end)))
}

/// A GIF clip as (start, length).
fn clip(start: &str, length: &str) -> Result<(f64, f64), &'static str> {
    let field = |text: &str| match text.trim() {
        "" => Some(0.0),
        t => parse_time(t),
    };
    match (field(start), field(length)) {
        (Some(_), Some(len)) if len <= 0.0 => Err("Clip length must be greater than 0."),
        (Some(start), Some(len)) => Ok((start, len)),
        _ => Err("Enter a valid clip start and length (seconds or mm:ss)."),
    }
}

impl Cut {
    /// What was put on the file, for this tool. A loop has a clock of its own, so a
    /// video keeps what is on it apart.
    pub fn on(&self, tool: Tool) -> &Canvas {
        if tool == Tool::Compress { &self.film } else { &self.canvas }
    }

    pub fn on_mut(&mut self, tool: Tool) -> &mut Canvas {
        if tool == Tool::Compress { &mut self.film } else { &mut self.canvas }
    }

    /// The parts to keep, in the order of the file. None at all means all of it.
    pub fn parts(&self) -> Result<Vec<Trim>, &'static str> {
        let mut parts = Vec::new();
        for (start, end) in &self.keep {
            parts.extend(range(start, end)?);
        }
        parts.extend(range(&self.trim_start, &self.trim_end)?);
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Parts that overlap become one, or the same seconds would play twice.
        parts.dedup_by(|next, last| {
            let touches = last.1.is_none_or(|end| next.0 <= end);
            if touches {
                last.1 = last.1.zip(next.1).map(|(a, b)| a.max(b));
            }
            touches
        });
        Ok(parts)
    }

    /// The clips of a GIF as (start, length), in the order of the file.
    pub fn clips(&self) -> Result<Vec<(f64, f64)>, &'static str> {
        let more = self.gif_keep.iter().map(|(start, length)| clip(start, length));
        let mut clips = more.collect::<Result<Vec<_>, _>>()?;
        clips.push(clip(&self.gif_start, &self.gif_len)?);
        clips.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(clips)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tool: Tool::Compress,
            goal: Goal::Quality,
            outdir: String::new(),
            advanced: false,
            codec: Codec::H265,
            hardware: Hardware::Cpu,
            crf: 23,
            preset: Preset::Slow,
            size: "1000".into(),
            parts: Parts::Auto,
            resolution: Resolution::Keep,
            fps: Fps::Keep,
            audio: AudioMode::Aac128,
            volume: 1.0,
            audio_track: AudioTrack::Auto,
            rotate: Rotate::Off,
            crop: Crop::Off,
            denoise: Denoise::Off,
            speed: Speed::X1,
            cut_only: false,
            shrink_to_fit: true,
            subtitles: Subtitles::Off,
            join: false,
            cut: Cut::default(),
            gif_dither: GifDither::On,
            gif_format: GifFormat::Gif,
            gif_speed: GifSpeed::X1,
            gif_direction: GifDirection::Forward,
            gif_colors: GifColors::C256,
            gif_quality: 85,
            gif_size: GifSize::Max480,
            gif_custom_w: String::new(),
            gif_custom_h: String::new(),
            gif_dedupe: false,
            gif_max: ImgMax::Off,
            gif_fit: GifFit::Fill,
            gif_still: "1".into(),
            gif_blend: 0.0,
            gif_style: GifStyle::default(),
            img_format: ImgFormat::Webp,
            img_quality: ImgQuality::Balanced,
            img_resize: ImgResize::Keep,
            img_max: ImgMax::Off,
            img_rotate: Rotate::Off,
            img_strip: false,
            img_grade: Grade::default(),
            img_custom_w: String::new(),
            img_custom_h: String::new(),
            img_fit: GifFit::Fill,
            img_denoise: 0.0,
            img_corners: 0.0,
            img_border: 0.0,
            img_border_color: [255; 3],
            aud_format: AudFormat::Mp3,
            aud_quality: AudQuality::Balanced,
            aud_speed: Speed::X1,
            aud_track: AudioTrack::Auto,
            aud_normalize: false,
            dl_resolution: DlResolution::Best,
            dl_cookies: DlCookies::Off,
            dl_audio: false,
            dl_playlist: false,
        }
    }
}

/// Everything in it by its name in the config file.
pub(crate) fn to_map(value: &impl Serialize) -> Map<String, Value> {
    match serde_json::to_value(value) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// `old` with the values in `values` in it, one by one: a key that is unknown
/// or holds something this version can't read is skipped, the rest still apply.
pub(crate) fn patched<T: Serialize + DeserializeOwned + Clone>(old: &T, values: &Map<String, Value>) -> T {
    let (mut new, mut map) = (old.clone(), to_map(old));
    for (key, value) in values {
        let Some(slot) = map.get_mut(key) else { continue };
        let previous = std::mem::replace(slot, value.clone());
        match serde_json::from_value(Value::Object(map.clone())) {
            Ok(patched) => new = patched,
            Err(_) => drop(map.insert(key.clone(), previous)),
        }
    }
    new
}

impl Settings {
    pub fn to_map(&self) -> Map<String, Value> {
        to_map(self)
    }

    /// Take over what is in `values`.
    pub fn patch(&mut self, values: &Map<String, Value>) {
        // Version 1 had names for how much a GIF may lose. They said nothing
        // about its other formats.
        let of_gif = |name: &&str| *name == GifFormat::Gif.label();
        let is_gif = values.get("gif_format").and_then(Value::as_str).as_ref().is_none_or(of_gif);
        match values.get("gif_lossy").and_then(Value::as_str).filter(|_| is_gif) {
            Some("Light") => self.gif_quality = 75,
            Some("Medium") => self.gif_quality = 60,
            Some("Strong") => self.gif_quality = 40,
            _ => {}
        }
        // The fields that are never stored keep their values.
        *self = Self {
            subtitles: std::mem::take(&mut self.subtitles),
            dl_playlist: self.dl_playlist,
            join: self.join,
            ..patched(self, values)
        };
    }

    pub fn size_mb(&self) -> Option<f64> {
        self.size.trim().parse().ok().filter(|mb: &f64| mb.is_finite() && *mb > 0.0)
    }

    /// How long a still picture shows, from the field for it.
    pub fn still_seconds(&self) -> Result<f64, &'static str> {
        let seconds = parse_time(self.gif_still.trim()).filter(|s| (0.02..=600.0).contains(s));
        seconds.ok_or("Enter how many seconds each picture shows.")
    }

    /// Exact GIF pixels, when the size menu asks for them. A side that is blank
    /// or out of range follows the aspect ratio.
    pub fn gif_custom(&self) -> (Option<u32>, Option<u32>) {
        match self.gif_size {
            GifSize::Custom => {}
            GifSize::Emote => return (Some(128), Some(128)),
            GifSize::Sticker => return (Some(320), Some(320)),
            _ => return (None, None),
        }
        (pixels(&self.gif_custom_w, 8192), pixels(&self.gif_custom_h, 8192))
    }

    /// The same for a picture. No format takes more than this.
    pub fn img_custom(&self) -> (Option<u32>, Option<u32>) {
        match self.img_resize {
            ImgResize::Custom => (pixels(&self.img_custom_w, 16383), pixels(&self.img_custom_h, 16383)),
            _ => (None, None),
        }
    }
}

fn pixels(text: &str, most: u32) -> Option<u32> {
    text.trim().parse().ok().filter(|v| (8..=most).contains(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_config_loads_and_bad_values_are_skipped() {
        let v1: Value = serde_json::from_str(
            r#"{"geometry": "869x1030+10+10", "tab": "GIF", "codec": "AV1 (smallest, modern devices)",
                "rotate": "Sideways", "size": "10", "crf": 18, "img_strip": true, "parts": "4", "trim_end": "9"}"#,
        )
        .unwrap();
        let mut s = Settings { dl_playlist: true, ..Default::default() };
        s.patch(v1.as_object().unwrap());
        assert_eq!((s.tool, s.codec, s.parts), (Tool::Gif, Codec::Av1, Parts::P4));
        assert_eq!((s.size.as_str(), s.crf, s.img_strip), ("10", 18, true));
        assert_eq!(s.cut.parts(), Ok(vec![(0.0, Some(9.0))]));
        assert_eq!(s.rotate, Rotate::Off, "an unknown label keeps the current value");
        assert!(s.dl_playlist, "fields that are never stored survive a patch");
        for (format, quality) in [("GIF (classic)", 40), ("WebP (much smaller)", 85)] {
            let mut s = Settings::default();
            s.patch(serde_json::json!({"gif_lossy": "Strong", "gif_format": format}).as_object().unwrap());
            assert_eq!(s.gif_quality, quality, "{format}");
        }
    }

    #[test]
    fn trim_fields() {
        let parts = |a: &str, b: &str| {
            Cut { trim_start: a.into(), trim_end: b.into(), ..Default::default() }.parts()
        };
        assert_eq!(parts("", ""), Ok(vec![]));
        assert_eq!(parts("1:30", ""), Ok(vec![(90.0, None)]));
        assert_eq!(parts("", "5"), Ok(vec![(0.0, Some(5.0))]));
        assert!(parts("5", "5").is_err());
        assert!(parts("abc", "").is_err());
    }

    #[test]
    fn parts_come_in_order_and_never_twice() {
        let part = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let mut cut = Cut { trim_start: "5".into(), trim_end: "8".into(), ..Default::default() };
        cut.keep = vec![part("20", "30"), part("7", "10"), part("25", "")];
        assert_eq!(cut.parts(), Ok(vec![(5.0, Some(10.0)), (20.0, None)]));
        // Emptied fields next to other parts are not "the whole file".
        (cut.trim_start, cut.trim_end) = part("", "");
        cut.keep = vec![part("1", "2")];
        assert_eq!(cut.parts(), Ok(vec![(1.0, Some(2.0))]));
        cut.gif_keep = vec![part("9", "1")];
        assert_eq!(cut.clips(), Ok(vec![(0.0, 5.0), (9.0, 1.0)]));
    }
}
