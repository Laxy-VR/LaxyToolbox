//! The line of advice under the settings: what this run will do to the
//! selected file, in plain words.

use crate::estimate::*;
use crate::media::{Info, Kind};
use crate::options::*;
use crate::plan::CropBox;
use crate::settings::{Cut, Settings};
use crate::text::{clock, human_size};

fn quality_word(bpp: f64) -> &'static str {
    match bpp {
        0.035.. => "good",
        0.018.. => "okay",
        _ => "low",
    }
}

pub fn note(name: &str, kind: Kind, info: &Info, crop: Option<CropBox>, s: &Settings, cut: &Cut) -> String {
    match s.tool {
        Tool::Download => String::new(),
        Tool::Gif => gif(info, crop, s, cut),
        Tool::Images if kind == Kind::Image => image(s),
        Tool::Images => "This tool converts images, so videos and audio are skipped.".into(),
        Tool::Audio => format!(
            "Takes the audio track out of videos, or converts audio files, to {}.",
            s.aud_format.label().split(" (").next().unwrap_or_default()
        ),
        Tool::Compress if s.cut_only => {
            let left = if cut.film.layers.is_empty() { "" } else { " What you put on the picture stays off." };
            "Cuts the trim range without re-encoding: instant and lossless, but cut points snap to \
             keyframes, so the clip may start up to a few seconds early."
                .to_owned() + left
        }
        Tool::Compress => {
            let parts = match cut.parts() {
                Ok(parts) => parts,
                Err(problem) => return problem.into(),
            };
            let seconds = kept_seconds(info.duration, &parts) / s.speed.factor();
            let text = match s.goal {
                Goal::Quality => quality(info, crop, s),
                Goal::Target => target(name, info, crop, s, seconds),
                Goal::Split => split(name, info, crop, s, seconds),
            };
            let colors = cut.film.layers.iter().any(|layer| !layer.blurs() && !layer.is_empty());
            if colors && info.is_hdr() { text + " With text or a picture on it, HDR becomes normal color." } else { text }
        }
    }
}

fn quality(info: &Info, crop: Option<CropBox>, s: &Settings) -> String {
    let mut text = String::new();
    let slows = s.fps.rate().is_some_and(|f| info.fps > 0.0 && f64::from(f) < info.fps - 0.5);
    if shrinks(info, crop, s, s.resolution) || slows {
        text += "Resolution or frame rate is set below the source, so this will downscale. ";
    }
    text + &savings(info, s)
}

/// How much there is to gain, comparing the source bitrate with what the chosen
/// codec needs at the same resolution.
fn savings(info: &Info, s: &Settings) -> String {
    match info.video_codec.as_deref() {
        Some("hevc" | "h265") => {
            return "The source is already H.265. Compressing it again saves little and may \
                    reduce quality, so keeping the original is usually better."
                .into();
        }
        Some(codec @ ("av1" | "vp9")) => {
            return format!(
                "The source already uses an efficient codec ({codec}), so re-encoding may not \
                 shrink it much."
            );
        }
        _ => {}
    }
    let needed = needed_kbps(info, s, (info.width, info.height, info.fps));
    let Some(source) = info.bit_rate.map(|b| b as f64 / 1000.0).filter(|_| needed > 0.0) else {
        return "Tuned to look the same as the source.".into();
    };
    let saved = 1.0 - needed / source;
    let word = match saved {
        0.4.. => "large",
        0.2.. => "moderate",
        0.05.. => "modest",
        _ => {
            return "The source is already compressed well, so this may not make it smaller. \
                    Pushing further would start to cost visible quality."
                .into();
        }
    };
    format!("Expect a {word} reduction (around {:.0}%) at effectively the same quality.", saved * 100.0)
}

fn target(name: &str, info: &Info, crop: Option<CropBox>, s: &Settings, seconds: f64) -> String {
    let Some(mb) = s.size_mb() else { return "Enter a target size in MB.".into() };
    if info.duration <= 0.0 {
        return "This file has no known duration, so a size cannot be targeted.".into();
    }
    if seconds <= 0.0 {
        return "The trim range is outside this file.".into();
    }
    let kbps = kbps_for_target(seconds, mb, 128.0, 0.95);
    if kbps < MIN_VIDEO_KBPS {
        return "The target is too small for this file. Raise the size or shorten the clip.".into();
    }
    let resolution = fitting_resolution(info, crop, s, kbps);
    let shrunk = resolution != s.resolution;
    let s = &Settings { resolution, ..s.clone() };
    let (w, h, fps) = output_shape(info, crop, s);
    let full = needed_kbps(info, s, (w, h, fps));
    if !shrunk && full > 0.0 && full * 1.2 <= kbps {
        return format!(
            "“{name}” fits well under {mb:.0} MB, so it is encoded at full quality (~{}) with the \
             limit as a safety cap. Small videos are never inflated to fill the target.",
            human_size((full * 1000.0 * seconds / 8.0) as u64)
        );
    }
    let pixels = f64::from(w) * f64::from(h) * fps;
    let bpp = if pixels > 0.0 { kbps * 1000.0 / pixels } else { 0.0 };
    let mut text = format!(
        "“{name}”: {mb:.0} MB gives about {kbps:.0} kbps. Predicted quality at {w}×{h}, \
         {fps:.0} fps: {}.",
        quality_word(bpp)
    );
    if shrunk {
        text += " It goes down to that size by itself, because the original needs more room.";
    }
    if bpp < 0.035 && (h > 1080 || fps > 30.0) {
        text += " Drop to 1080p or 30 fps for better results.";
    } else if bpp < 0.018 {
        text += " That is tight. Try Split to fit instead.";
    }
    text
}

fn split(name: &str, info: &Info, crop: Option<CropBox>, s: &Settings, seconds: f64) -> String {
    let Some(mb) = s.size_mb() else { return "Enter a max size per part in MB.".into() };
    if info.duration <= 0.0 {
        return "This file has no known duration, so it cannot be split by size.".into();
    }
    if seconds <= 0.0 {
        return "The trim range is outside this file.".into();
    }
    let shape @ (w, h, fps) = output_shape(info, crop, s);
    let parts = s.parts.count().unwrap_or_else(|| suggest_parts(seconds, mb, shape));
    let each = seconds / f64::from(parts);
    let kbps = kbps_for_target(each, mb, 128.0, 0.95);
    let pixels = f64::from(w) * f64::from(h) * fps;
    let bpp = if pixels > 0.0 { kbps * 1000.0 / pixels } else { 0.0 };
    let plural = if parts == 1 { "part" } else { "parts" };
    format!(
        "“{name}”: {parts} {plural} of about {}, each under {mb:.0} MB. Predicted quality: {}.",
        clock(each),
        quality_word(bpp)
    )
}

fn gif(info: &Info, crop: Option<CropBox>, s: &Settings, cut: &Cut) -> String {
    let length = match loop_length(info, s, cut) {
        Ok(length) => length,
        Err(problem) => return problem.into(),
    };
    let (w, h) = gif_output_dims(info.shape(crop), s);
    let mut text = format!(
        "{:.1} seconds at {w}×{h}, {} fps.",
        gif_output_duration(length, s),
        loop_fps(info, s)
    );
    if s.gif_format == GifFormat::Frames {
        text += " They go into a new folder.";
    } else if let Some(limit) = s.gif_max.kilobytes() {
        text += &format!(
            " Quality goes down first, then the {}, until it is under {}.",
            if s.gif_custom() == (None, None) { "size" } else { "frame rate" },
            human_size(limit * 1024)
        );
    } else if s.gif_format == GifFormat::Gif {
        text += " WebP or an MP4 loop makes a much smaller file.";
    }
    text
}

fn image(s: &Settings) -> String {
    match s.img_format {
        ImgFormat::Webp => "WebP: great quality, and it opens in everything modern.",
        ImgFormat::Avif => "AVIF: the smallest files, but it needs recent apps to open.",
        ImgFormat::Jpeg => "JPEG: bigger than the others, and it opens absolutely everywhere.",
        ImgFormat::Png => "PNG: lossless and keeps transparency, so photos come out large.",
    }
    .into()
}
