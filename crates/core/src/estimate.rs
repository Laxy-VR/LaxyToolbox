//! Size and quality arithmetic: what an encode will roughly weigh, and what
//! bitrate a size limit leaves.

use crate::gifenc;
use crate::media::Info;
use crate::options::*;
use crate::plan::CropBox;
use crate::settings::{Cut, Settings, Trim};

const MB: f64 = 1024.0 * 1024.0;
/// The part of the transparent bitrate below which fewer pixels look better.
/// Measured with VMAF on two films: 1080p loses to 720p under about 1700 kbps,
/// and 720p to 480p under about 500.
const ENOUGH: f64 = 0.5;
/// Below this many kbps a video is not worth making.
pub const MIN_VIDEO_KBPS: f64 = 50.0;

/// Seconds left after an optional trim.
pub fn trimmed_duration(duration: f64, trim: Option<Trim>) -> f64 {
    let Some((mut start, mut end)) = trim else { return duration };
    if duration > 0.0 {
        start = start.min((duration - 0.1).max(0.0));
        end = Some(end.map_or(duration, |end| end.min(duration)));
    }
    (end.unwrap_or(duration) - start).max(0.0)
}

/// Seconds that stay when only these parts are kept. No parts means all of it.
pub fn kept_seconds(duration: f64, parts: &[Trim]) -> f64 {
    match parts {
        [] => duration,
        parts => parts.iter().map(|part| trimmed_duration(duration, Some(*part))).sum(),
    }
}

/// The same for the clips of a GIF, which are (start, length).
fn clip_seconds(duration: f64, clips: &[(f64, f64)]) -> f64 {
    let inside = |(start, length): &(f64, f64)| {
        if duration <= 0.0 {
            return *length;
        }
        length.min(duration - start.min((duration - 0.1).max(0.0)))
    };
    clips.iter().map(inside).sum()
}

/// How long the end of a seamless loop of this length fades into its start.
pub fn seam(seconds: f64) -> f64 {
    (seconds / 4.0).min(0.5)
}

/// Frames per second of a loop. Something that already is one keeps its own.
pub fn loop_fps(info: &Info, s: &Settings) -> u32 {
    if s.tool == Tool::Images {
        return 1;
    }
    // A GIF can't go faster than 50.
    let own = info.is_loop().then(|| info.fps.round().clamp(1.0, 50.0) as u32);
    s.fps.rate().or(own).unwrap_or(15)
}

/// Seconds of loop a clip makes: boomerang plays it forward, then backward.
pub fn gif_output_duration(length: f64, s: &Settings) -> f64 {
    let once = length / s.gif_speed.factor();
    match s.gif_direction {
        GifDirection::Boomerang => once * 2.0,
        GifDirection::Seamless => (once - seam(once) - 0.1).max(0.0),
        GifDirection::Forward | GifDirection::Reverse => once,
    }
}

/// Seconds of source in the loop that `cut` makes of one file.
pub fn loop_length(info: &Info, s: &Settings, cut: &Cut) -> Result<f64, &'static str> {
    if info.still {
        return s.still_seconds();
    }
    let clips = cut.clips()?;
    let each: Vec<f64> = clips.iter().map(|clip| clip_seconds(info.duration, &[*clip])).collect();
    Ok(each.iter().sum::<f64>() - blend(&each, s) * (each.len() - 1) as f64 * s.gif_speed.factor())
}

/// How long pieces of these lengths really fade into each other, in seconds of
/// loop. A short piece can't be all fade.
pub fn blend(lengths: &[f64], s: &Settings) -> f64 {
    if lengths.len() < 2 {
        return 0.0;
    }
    let shortest = lengths.iter().copied().fold(f64::INFINITY, f64::min) / s.gif_speed.factor();
    s.gif_blend.clamp(0.0, shortest * 0.45)
}

/// The size of a loop, from a picture of this size.
pub fn gif_output_dims(shape: (u32, u32), s: &Settings) -> (u32, u32) {
    resized(turned(shape, s.gif_style.rotate), s.gif_custom(), s.gif_size.max_height())
}

/// The same for a picture.
pub fn image_output_dims(shape: (u32, u32), s: &Settings) -> (u32, u32) {
    let (width, height) = turned(shape, s.img_rotate);
    let custom = s.img_resize.factor().map_or(s.img_custom(), |factor| {
        let side = |side: u32| Some((f64::from(side) * factor).round() as u32);
        (side(width), side(height))
    });
    resized((width, height), custom, s.img_resize.max_height())
}

pub(crate) fn turned((width, height): (u32, u32), rotate: Rotate) -> (u32, u32) {
    if matches!(rotate, Rotate::Left | Rotate::Right) { (height, width) } else { (width, height) }
}

fn resized((width, height): (u32, u32), custom: (Option<u32>, Option<u32>), most: Option<u32>) -> (u32, u32) {
    let scale = |side: u32, to: u32, from: u32| {
        (f64::from(side) * f64::from(to) / f64::from(from)).round_ties_even() as u32
    };
    match (custom, most) {
        ((Some(w), Some(h)), _) => (w, h),
        ((Some(w), None), _) => (w, if width > 0 { scale(height, w, width) } else { height }),
        ((None, Some(h)), _) => (if height > 0 { scale(width, h, height) } else { width }, h),
        (_, Some(max)) if height > max => (scale(width, max, height), max),
        _ => (width, height),
    }
}

/// Size and frame rate of a video after everything that changes them. `crop` is
/// the box that was drawn on it, which wins over the one in the menu.
pub fn output_shape(info: &Info, crop: Option<CropBox>, s: &Settings) -> (u32, u32, f64) {
    let (mut w, mut h) = info.shape(crop);
    match s.crop {
        _ if crop.is_some() => {}
        Crop::Vertical => w = w.min(h * 9 / 16 / 2 * 2),
        Crop::Square => (w, h) = (w.min(h), w.min(h)),
        // Bars are nearly free to encode, so removing them changes little.
        Crop::Off | Crop::BlackBars => {}
    }
    (w, h) = turned((w, h), s.rotate);
    let even = |side: f64| (side / 2.0).round() as u32 * 2;
    let (mut wide, mut high) = (f64::from(w), f64::from(h));
    if let Some(to) = s.resolution.height().map(f64::from).filter(|to| *to < high) {
        (wide, high) = (wide * to / high, to);
    }
    let source = if info.fps > 0.0 { info.fps } else { 30.0 };
    (even(wide), even(high), s.fps.rate().map_or(source, f64::from))
}

/// Whether this resolution makes the picture smaller. None makes it larger.
pub fn shrinks(info: &Info, crop: Option<CropBox>, s: &Settings, to: Resolution) -> bool {
    let (_, full, _) = output_shape(info, crop, &Settings { resolution: Resolution::Keep, ..s.clone() });
    to.height().is_some_and(|h| h < full)
}

/// Bitrate that still looks transparent. x265 needs about 0.045 bits per pixel
/// at CRF 23, halving every 6 steps; the other codecs scale from there. Very
/// content dependent, so everything built on it is shown with a "~".
pub fn transparent_kbps(width: u32, height: u32, fps: f64, crf: u32, codec: Codec) -> f64 {
    let bpp = 0.045 * ((23.0 - f64::from(crf)) / 6.0).exp2();
    let efficiency = match codec {
        Codec::H265 => 1.0,
        Codec::Av1 => 0.75,
        Codec::H264 => 1.5,
    };
    bpp * f64::from(width) * f64::from(height) * fps / 1000.0 * efficiency
}

/// The same for this file, made in this shape. What it gets by on now says how
/// much there is to see in it: measured on two films at four bitrates each.
pub fn needed_kbps(info: &Info, s: &Settings, (w, h, fps): (u32, u32, f64)) -> f64 {
    let usual = transparent_kbps(info.width, info.height, info.fps, 22, Codec::H265);
    let source = info.bit_rate.filter(|_| usual > 0.0).map(|bits| bits as f64 / 1000.0);
    let busy = source.map_or(1.0, |source| (0.7 * (source / usual).powf(0.4)).min(1.0));
    transparent_kbps(w, h, fps, s.crf, s.codec) * busy
}

/// Video bitrate that lands `duration` seconds near `target_mb`. `safety`
/// leaves room for the container and for the encoder missing its target.
pub fn kbps_for_target(duration: f64, target_mb: f64, audio_kbps: f64, safety: f64) -> f64 {
    if duration <= 0.0 {
        return 0.0;
    }
    target_mb * MB * 8.0 * safety / duration / 1000.0 - audio_kbps
}

/// The resolution for a size limit that leaves `kbps`: the largest that still
/// gets enough of it. A sharp 720p looks better than a 1080p full of blocks.
/// Only when none was picked by hand.
pub fn fitting_resolution(info: &Info, crop: Option<CropBox>, s: &Settings, kbps: f64) -> Resolution {
    if !s.shrink_to_fit || s.resolution != Resolution::Keep {
        return s.resolution;
    }
    let enough = |resolution: Resolution| {
        let (w, h, fps) = output_shape(info, crop, &Settings { resolution, ..s.clone() });
        kbps >= ENOUGH * transparent_kbps(w, h, fps, 23, s.codec)
    };
    let lower = Resolution::ALL.iter().copied();
    let mut lower = lower.filter(|r| *r == Resolution::Keep || shrinks(info, crop, s, *r)).peekable();
    let mut best = Resolution::Keep;
    while let Some(next) = lower.next() {
        best = next;
        if enough(next) || lower.peek().is_none() {
            break;
        }
    }
    best
}

/// Fewest equal parts that each still look okay inside `max_mb`.
pub fn suggest_parts(duration: f64, max_mb: f64, (w, h, fps): (u32, u32, f64)) -> u32 {
    const MAX_PARTS: u32 = 20;
    const OKAY_BPP: f64 = 0.025;
    let pixels = f64::from(w) * f64::from(h) * fps;
    if duration <= 0.0 || pixels <= 0.0 {
        return 1;
    }
    (1..MAX_PARTS)
        .find(|n| {
            let kbps = kbps_for_target(duration / f64::from(*n), max_mb, 128.0, 0.95);
            kbps > 0.0 && kbps * 1000.0 / pixels >= OKAY_BPP
        })
        .unwrap_or(MAX_PARTS)
}

/// (codec, kbps) the audio setting stands for; None is "copy" or "no audio".
pub fn audio_kbps(mode: AudioMode) -> Option<u32> {
    match mode {
        AudioMode::Copy | AudioMode::Remove => None,
        AudioMode::Aac192 | AudioMode::Boost => Some(192),
        AudioMode::Aac128 => Some(128),
        AudioMode::Aac96 => Some(96),
    }
}

/// Rough output size in bytes, or None when there is no honest prediction.
pub fn output_bytes(info: &Info, crop: Option<CropBox>, s: &Settings, cut: &Cut) -> Option<f64> {
    let duration = kept_seconds(info.duration, &cut.parts().ok()?);
    match s.tool {
        Tool::Images | Tool::Download => None,
        Tool::Audio => {
            let seconds = duration / s.aud_speed.factor();
            (s.aud_format.is_lossy() && seconds > 0.0)
                .then(|| f64::from(s.aud_quality.kbps()) * 1000.0 * seconds / 8.0)
        }
        Tool::Gif => gif_bytes(info, crop, s, cut),
        Tool::Compress => video_bytes(info, crop, s, duration),
    }
}

fn gif_bytes(info: &Info, crop: Option<CropBox>, s: &Settings, cut: &Cut) -> Option<f64> {
    /// Rough bytes per pixel per frame of the best GIF.
    const GIF_BPP: f64 = 0.25;
    let (w, h) = gif_output_dims(info.shape(crop), s);
    let length = loop_length(info, s, cut).ok()?;
    if w == 0 || h == 0 || length <= 0.0 {
        return None;
    }
    let fps = f64::from(loop_fps(info, s));
    let seconds = gif_output_duration(length, s);
    let raw = f64::from(w) * f64::from(h) * fps * seconds * GIF_BPP;
    let bytes = match s.gif_format {
        GifFormat::Mp4 => transparent_kbps(w, h, fps, 23, Codec::H264) * 1000.0 * seconds / 8.0,
        GifFormat::Webp => raw * 0.35,
        // Loose pictures don't share anything, and these keep every color.
        GifFormat::Apng => raw * 3.0,
        GifFormat::Frames => return None,
        GifFormat::Gif => raw * gifenc::share(crate::gif::loss(s, 0)),
    };
    Some(s.gif_max.kilobytes().map_or(bytes, |limit| bytes.min(limit as f64 * 1024.0)))
}

fn video_bytes(info: &Info, crop: Option<CropBox>, s: &Settings, duration: f64) -> Option<f64> {
    if duration <= 0.0 {
        return None;
    }
    if s.cut_only {
        // A stream copy keeps the source bitrate.
        return Some(info.size? as f64 * duration / info.duration);
    }
    let seconds = duration / s.speed.factor();
    let (w, h, fps) = output_shape(info, crop, s);
    let limit = s.size_mb().map(|mb| mb * MB * 0.95);
    if s.goal == Goal::Split
        && let Some((limit, mb)) = limit.zip(s.size_mb())
    {
        let parts = s.parts.count().unwrap_or_else(|| suggest_parts(seconds, mb, (w, h, fps)));
        return Some(f64::from(parts) * limit);
    }
    let limit = limit.filter(|_| s.goal == Goal::Target);
    if w == 0 || h == 0 {
        return limit;
    }
    let kbps = needed_kbps(info, s, (w, h, fps))
        + f64::from(audio_kbps(s.audio).unwrap_or(0));
    let quality = kbps * 1000.0 * seconds / 8.0;
    Some(limit.map_or(quality, |limit| quality.min(limit)))
}

/// Settings that give the smallest file with no visible loss for this source.
pub struct Recommended {
    pub crf: u32,
    pub audio: AudioMode,
}

pub fn recommend(info: &Info) -> Recommended {
    // Artifacts are harder to see at high resolutions, so CRF can go up there.
    let crf = match info.height {
        2160.. => 24,
        1440.. => 23,
        1080.. | 0 => 22,
        720.. => 21,
        _ => 20,
    };
    // An MP4 holds these as they are, which costs no quality at all.
    let copies = matches!(
        info.audio_codec.as_deref(),
        None | Some("aac" | "ac3" | "eac3" | "mp3" | "alac")
    );
    Recommended { crf, audio: if copies { AudioMode::Copy } else { AudioMode::Aac192 } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Info {
        Info {
            width: 1920,
            height: 1080,
            duration: 10.0,
            fps: 30.0,
            size: Some(35_860_000),
            ..Default::default()
        }
    }

    #[test]
    fn a_roomy_target_never_inflates_and_a_tight_one_caps() {
        let quality = Settings::default();
        let roomy = Settings { goal: Goal::Target, ..Default::default() };
        let tight = Settings { goal: Goal::Target, size: "1".into(), ..Default::default() };
        let bytes = |s: &Settings| output_bytes(&clip(), None, s, &Cut::default()).unwrap();
        assert_eq!(bytes(&quality), bytes(&roomy));
        assert!((bytes(&tight) - 0.95 * MB).abs() < 1.0);
    }

    /// Film clips of 8 seconds that were really encoded, with their sizes in KB.
    #[test]
    fn the_prediction_is_near_real_results() {
        for (height, fps, source, crf, real) in [
            (1080, 60.0, 2604, 22, 1980.0), (1080, 60.0, 2604, 28, 972.0), (1080, 30.0, 361, 22, 1005.0),
            (1080, 30.0, 1538, 22, 1361.0), (800, 24.0, 1628, 22, 1280.0), (800, 24.0, 1628, 18, 2196.0),
            (800, 30.0, 402, 22, 1064.0), (800, 30.0, 1853, 22, 1587.0),
        ] {
            let info = Info { width: 1920, height, fps, duration: 8.0, bit_rate: Some(source * 1000), ..Default::default() };
            let s = Settings { crf, audio: AudioMode::Remove, ..Default::default() };
            let off = output_bytes(&info, None, &s, &Cut::default()).unwrap() / 1000.0 / real;
            assert!((0.6..1.65).contains(&off), "{height}p {source} kbps, CRF {crf}: {off:.2} times the real size");
        }
    }

    #[test]
    fn trims_clamp_to_the_file() {
        assert_eq!(trimmed_duration(10.0, Some((2.0, Some(50.0)))), 8.0);
        assert_eq!(trimmed_duration(10.0, Some((3.0, None))), 7.0);
        assert!((trimmed_duration(10.0, Some((99.0, None))) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_crop_counts_and_nothing_is_blown_up() {
        let crop = Some(CropBox { w: 600, h: 500, x: 0, y: 0, turn: 0.0 });
        let at = |resolution| Settings { resolution, ..Default::default() };
        assert_eq!(output_shape(&clip(), None, &at(Resolution::P720)), (1280, 720, 30.0));
        assert_eq!(output_shape(&clip(), crop, &at(Resolution::P720)), (600, 500, 30.0));
        assert_eq!(output_shape(&clip(), crop, &at(Resolution::P480)), (576, 480, 30.0));
        let turned = Settings { rotate: Rotate::Left, crop: Crop::Square, ..at(Resolution::P720) };
        assert_eq!(output_shape(&clip(), None, &turned), (720, 720, 30.0));
        assert_eq!(fitting_resolution(&clip(), crop, &at(Resolution::Keep), 60.0), Resolution::P480);
        assert_eq!(fitting_resolution(&clip(), crop, &at(Resolution::Keep), 5000.0), Resolution::Keep);
        for tool in [Tool::Compress, Tool::Gif] {
            let s = Settings { tool, ..Default::default() };
            let bytes = |crop| output_bytes(&clip(), crop, &s, &Cut::default()).unwrap();
            assert!(bytes(crop) < bytes(None) * 0.7, "{tool:?}");
        }
    }

    #[test]
    fn long_video_splits_into_enough_parts() {
        let shape = (1920, 1080, 60.0);
        assert_eq!(suggest_parts(60.0, 500.0, shape), 1);
        assert!(suggest_parts(3600.0, 500.0, shape) > 1);
        assert_eq!(suggest_parts(1e6, 1.0, shape), 20);
    }
}
