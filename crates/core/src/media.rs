//! What kind of file this is, and what ffprobe says is in it.

use crate::plan::CropBox;
use crate::tools;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Gif,
    Image,
    Audio,
}

impl Kind {
    /// By extension, or None for a file the app has no use for.
    pub fn of(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        EXTENSIONS.iter().find(|(_, known)| known.contains(&ext.as_str())).map(|(kind, _)| *kind)
    }
}

/// Every file the app opens.
pub const EXTENSIONS: [(Kind, &[&str]); 4] = [
    (Kind::Gif, &["gif"]),
    (Kind::Video, &["mp4", "mkv", "mov", "avi", "webm", "m4v", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts"]),
    // HEIC is what iPhones save; ffmpeg reads it.
    (Kind::Image, &["png", "jpg", "jpeg", "webp", "bmp", "tiff", "avif", "heic", "heif"]),
    (Kind::Audio, &["mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma"]),
];

/// The media files in a mix of files and folders. Folders are read one level
/// deep, in name order; anything the app has no use for is dropped.
pub fn expand(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).into_iter().flatten().flatten();
            let mut inside: Vec<_> = entries.map(|e| e.path()).filter(|p| p.is_file()).collect();
            inside.sort();
            found.append(&mut inside);
        } else {
            found.push(path);
        }
    }
    found.retain(|path| Kind::of(path).is_some());
    found
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    /// Bits per second.
    pub bit_rate: Option<u64>,
    pub size: Option<u64>,
    pub pix_fmt: Option<String>,
    pub color_transfer: Option<String>,
    pub field_order: Option<String>,
    pub audio_tracks: u32,
    /// What the recorder called each of them; empty when it said nothing.
    pub audio_names: Vec<String>,
    /// How many channels each of them has.
    pub audio_channels: Vec<u32>,
    /// iPhone photos are a grid of small pictures. This is the stream group
    /// that puts them together; read as a plain stream you get one tile.
    pub tile_group: Option<u32>,
    /// One picture, without any time in it.
    pub still: bool,
}

impl Info {
    /// An animation that was made to loop, like a GIF.
    pub fn is_loop(&self) -> bool {
        matches!(self.video_codec.as_deref(), Some("gif" | "apng" | "webp_anim"))
    }

    /// The size of its picture, or of the box that is cut out of it.
    pub fn shape(&self, crop: Option<CropBox>) -> (u32, u32) {
        crop.map_or((self.width, self.height), |c| (c.w, c.h))
    }

    /// Old TV captures and some camcorders; needs deinterlacing before encoding.
    pub fn is_interlaced(&self) -> bool {
        matches!(self.field_order.as_deref(), Some("tt" | "bb" | "tb" | "bt"))
    }

    pub fn is_10bit(&self) -> bool {
        self.pix_fmt.as_deref().is_some_and(|f| f.contains("10") || f.contains("12"))
    }

    /// Formats with an alpha channel or a palette that may hold a clear color.
    pub fn may_be_transparent(&self) -> bool {
        self.pix_fmt.as_deref().is_some_and(|f| {
            ["rgba", "bgra", "argb", "abgr", "yuva", "gbrap", "ya8", "ya16", "pal8"]
                .iter()
                .any(|alpha| f.contains(alpha))
        })
    }

    /// PQ or HLG: needs tone mapping before it fits an SDR output.
    pub fn is_hdr(&self) -> bool {
        matches!(self.color_transfer.as_deref(), Some("smpte2084" | "arib-std-b67"))
    }
}

/// Where the picture is between black bars. Looks at two places and keeps the
/// larger area, so one dark scene can't fake bars that aren't there.
pub fn detect_crop(path: &Path, duration: f64) -> Option<CropBox> {
    let spots = if duration > 4.0 { vec![duration * 0.25, duration * 0.65] } else { vec![0.0] };
    let look = |at: f64| {
        let mut cmd = tools::command(tools::path("ffmpeg"));
        cmd.args(["-ss", &format!("{at:.1}"), "-t", "3", "-i"]).arg(path);
        cmd.args(["-vf", "cropdetect=limit=24:round=2", "-f", "null", "-"]);
        let log = tools::output(&mut cmd, Duration::from_secs(30)).ok()?.stderr;
        let log = String::from_utf8_lossy(&log);
        // The last line is the one that has settled.
        let found = log.rsplit("crop=").find_map(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != ':').unwrap_or(rest.len());
            let sides: Vec<u32> = rest[..end].split(':').filter_map(|n| n.parse().ok()).collect();
            let &[w, h, x, y] = sides.as_slice() else { return None };
            Some(CropBox { w, h, x, y, turn: 0.0 })
        })?;
        Some(found).filter(|c| c.w > 0 && c.h > 0)
    };
    spots.into_iter().filter_map(look).max_by_key(|c| u64::from(c.w) * u64::from(c.h))
}

/// ffprobe gives most numbers as strings, some as numbers.
fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// "30000/1001" style frame rates.
fn fraction(text: &str) -> f64 {
    let (num, den) = text.split_once('/').unwrap_or((text, "1"));
    match (num.parse::<f64>(), den.parse::<f64>()) {
        (Ok(num), Ok(den)) if den != 0.0 => num / den,
        _ => 0.0,
    }
}

/// OBS writes the names of its tracks as a title in an MKV and as the handler in
/// an MP4, where other programs put their own name or a fixed text.
fn track_name(stream: &Value) -> String {
    let tag = |key: &str| stream["tags"][key].as_str().map(str::trim).unwrap_or_default();
    let handler = tag("handler_name");
    let generic = ["handler", "media", "stereo", "gpac", "isom", "bento4", "mainconcept"];
    let lower = handler.to_ascii_lowercase();
    match tag("title") {
        "" if generic.iter().any(|word| lower.contains(word)) => String::new(),
        "" => handler.into(),
        title => title.into(),
    }
}

/// Whether the picture is stored on its side. Phones save portrait video as
/// landscape plus a rotation flag, and ffmpeg applies the flag when decoding.
fn is_sideways(stream: &Value) -> bool {
    let side_data = stream["side_data_list"].as_array().into_iter().flatten();
    side_data
        .map(|entry| &entry["rotation"])
        .chain([&stream["tags"]["rotate"]])
        .find_map(number)
        .is_some_and(|degrees| (degrees.round() as i64).rem_euclid(180) == 90)
}

pub fn probe(path: &Path) -> Result<Info, String> {
    let mut cmd = tools::command(tools::path("ffprobe"));
    cmd.args(["-v", "quiet", "-print_format", "json", "-show_format", "-show_streams"])
        .args(["-show_stream_groups"]).arg(path);
    let out = tools::output(&mut cmd, Duration::from_secs(60)).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => "Reading this file took too long. Is it on a drive that \
             is asleep or disconnected?"
            .to_owned(),
        _ => format!("Could not start ffprobe: {e}"),
    })?;
    if !out.status.success() {
        return Err("This file could not be read. It may be incomplete or damaged.".into());
    }
    let mut info = parse(&out.stdout)?;
    info.still = Kind::of(path) == Some(Kind::Image) && !info.is_loop();
    if info.is_loop() && info.duration <= 0.0 && info.fps > 0.0 {
        // Only a GIF says how long it is. The others have to be counted.
        let mut cmd = tools::command(tools::path("ffprobe"));
        cmd.args(["-v", "quiet", "-select_streams", "v:0", "-count_packets"]);
        cmd.args(["-show_entries", "stream=nb_read_packets", "-of", "csv=p=0"]).arg(path);
        let count = tools::output(&mut cmd, Duration::from_secs(60)).ok();
        let count = count.and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().ok());
        info.duration = count.unwrap_or(0.0) / info.fps;
    }
    Ok(info)
}

fn parse(json: &[u8]) -> Result<Info, String> {
    let data: Value = serde_json::from_str(&String::from_utf8_lossy(json))
        .map_err(|e| format!("ffprobe gave an unreadable answer: {e}"))?;
    let streams = data["streams"].as_array().map(Vec::as_slice).unwrap_or_default();
    let of_type = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);
    let (video, audio) = (of_type("video").next(), of_type("audio").next());
    let Some(source) = video.or(audio) else {
        return Err("No video or audio stream found in this file.".into());
    };
    let format = &data["format"];
    let text = |stream: Option<&Value>, key: &str| Some(stream?[key].as_str()?.to_owned());
    let either = |key: &str| {
        number(&format[key]).filter(|v| *v != 0.0).or_else(|| number(&source[key]))
    };
    let side = |key: &str| video.and_then(|v| number(&v[key])).unwrap_or(0.0) as u32;
    let (mut width, mut height) = (side("width"), side("height"));
    if video.is_some_and(is_sideways) {
        (width, height) = (height, width);
    }
    let groups = data["stream_groups"].as_array().into_iter().flatten();
    let grid = groups.into_iter().find(|g| g["type"] == "Tile Grid");
    if let Some(whole) = grid.map(|g| &g["components"][0]) {
        let side = |key: &str| number(&whole[key]).map(|v| v as u32);
        (width, height) = (side("width").unwrap_or(width), side("height").unwrap_or(height));
    }
    Ok(Info {
        tile_group: grid.and_then(|g| number(&g["index"])).map(|i| i as u32),
        width,
        height,
        duration: either("duration").unwrap_or(0.0),
        fps: text(video, "r_frame_rate").map_or(0.0, |rate| fraction(&rate)),
        video_codec: text(video, "codec_name"),
        audio_codec: text(audio, "codec_name"),
        bit_rate: either("bit_rate").map(|v| v as u64).filter(|v| *v > 0),
        size: number(&format["size"]).map(|v| v as u64).filter(|v| *v > 0),
        pix_fmt: text(video, "pix_fmt"),
        color_transfer: text(video, "color_transfer"),
        field_order: text(video, "field_order"),
        audio_tracks: of_type("audio").count() as u32,
        audio_names: of_type("audio").map(track_name).collect(),
        audio_channels: of_type("audio").map(|a| number(&a["channels"]).unwrap_or(2.0) as u32).collect(),
        still: false,
    })
}

/// The arguments that run a picture through `chain`, putting tiles together.
fn picture_filter(tiles: Option<u32>, chain: &str) -> Vec<String> {
    match tiles {
        Some(group) => {
            let chain = if chain.is_empty() { "null" } else { chain };
            vec!["-filter_complex".into(), format!("[0:g:{group}]{chain}[v]"), "-map".into(), "[v]".into()]
        }
        None if chain.is_empty() => vec![],
        None => vec!["-vf".into(), chain.into()],
    }
}

/// One frame as PNG bytes, no side longer than `max_side`.
pub fn frame_png(path: &Path, tiles: Option<u32>, seconds: f64, max_side: Option<u32>) -> Option<Vec<u8>> {
    let mut cmd = tools::command(tools::path("ffmpeg"));
    // Seeking in a still image makes ffmpeg write nothing and report success, and
    // ffprobe gives a JPEG a duration of one frame, so callers can't tell.
    if seconds > 0.0 && Kind::of(path) != Some(Kind::Image) {
        cmd.args(["-ss", &format!("{seconds:.3}")]);
    }
    let scale = max_side.map_or("null".into(), |side| {
        format!(r"scale=min({side}\,iw):min({side}\,ih):force_original_aspect_ratio=decrease")
    });
    cmd.arg("-i").arg(path).args(picture_filter(tiles, &scale)).args(["-frames:v", "1"]);
    cmd.args(["-f", "image2pipe", "-vcodec", "png"]);
    if max_side.is_some() {
        // Only to look at, so packing it well is a waste of time.
        cmd.args(["-compression_level", "1"]);
    }
    let png = tools::output(cmd.arg("-"), Duration::from_secs(10)).ok()?.stdout;
    (!png.is_empty()).then_some(png)
}

/// A loop as pictures, to play it in the window.
pub struct Movie {
    pub width: usize,
    pub height: usize,
    pub fps: f64,
    /// What it is in the file, when it was read smaller.
    pub size: (u32, u32),
    /// RGBA, one frame after another.
    pixels: Vec<u8>,
    /// Whether anything in the first one is see-through.
    pub clear: bool,
}

impl Movie {
    pub fn frames(&self) -> usize {
        self.pixels.len() / (self.width * self.height * 4)
    }

    pub fn frame(&self, n: usize) -> &[u8] {
        let bytes = self.width * self.height * 4;
        &self.pixels[n * bytes..][..bytes]
    }
}

/// Every frame of a loop of about `seconds`. A big one is read smaller, so it
/// never takes more than about 200 MB, and fits on every graphics card.
pub fn movie(path: &Path, fps: f64, seconds: f64) -> Option<Movie> {
    let info = probe(path).ok()?;
    let (w, h) = (f64::from(info.width), f64::from(info.height));
    let fit = (50e6 / (w * h * (fps * seconds).max(1.0))).sqrt().min(4096.0 / w.max(h)).min(1.0);
    let side = |px: f64| ((px * fit) as usize).max(1);
    let (width, height) = (side(w), side(h));
    let mut cmd = tools::command(tools::path("ffmpeg"));
    cmd.args(["-v", "error", "-i"]).arg(path);
    cmd.args(["-vf", &format!("fps={fps},scale={width}:{height},format=rgba")]);
    cmd.args(["-frames:v", "2000", "-f", "rawvideo", "-"]);
    let mut pixels = tools::output(&mut cmd, Duration::from_secs(60)).ok()?.stdout;
    let bytes = width * height * 4;
    pixels.truncate(pixels.len() / bytes * bytes);
    pixels.shrink_to_fit();
    let clear = pixels.get(..bytes)?.as_chunks::<4>().0.iter().any(|pixel| pixel[3] < 255);
    Some(Movie { width, height, fps, size: (info.width, info.height), pixels, clear })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_video_reports_the_picture_as_it_plays() {
        let json = br#"{"streams": [
            {"codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080,
             "r_frame_rate": "30000/1001", "pix_fmt": "yuv420p10le", "color_transfer": "arib-std-b67",
             "side_data_list": [{"side_data_type": "Display Matrix", "rotation": -90}]},
            {"codec_type": "audio", "codec_name": "aac", "tags": {"handler_name": "SoundHandler"}},
            {"codec_type": "audio", "codec_name": "aac", "tags": {"handler_name": "Mic"}}],
            "format": {"duration": "12.5", "size": "1000000", "bit_rate": "640000"}}"#;
        let info = parse(json).unwrap();
        assert_eq!((info.width, info.height, info.audio_tracks), (1080, 1920, 2));
        assert_eq!(info.audio_names, ["", "Mic"]);
        assert_eq!((info.duration, info.size, info.bit_rate), (12.5, Some(1_000_000), Some(640_000)));
        assert!((info.fps - 29.97).abs() < 0.01);
        assert!(info.is_10bit() && info.is_hdr() && !info.is_interlaced());
    }

    #[test]
    fn no_streams_is_an_error() {
        assert!(parse(br#"{"streams": [], "format": {}}"#).is_err());
        assert!(parse(b"not json").is_err());
    }
}
