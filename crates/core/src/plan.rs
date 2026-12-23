//! Turns one file plus the settings into the commands that make its outputs.
//! Nothing runs here, except that "Remove black bars" has to look at the file.

use crate::estimate::{
    MIN_VIDEO_KBPS, audio_kbps, fitting_resolution, kbps_for_target, needed_kbps, output_shape,
    suggest_parts, trimmed_duration,
};
use crate::gif::gif;
use crate::gifenc;
use crate::grade::keep_clear;
use crate::layers::Canvas;
use crate::media::{Info, detect_crop, picture_filter};
use crate::options::*;
use crate::settings::{Settings, Subtitles, Trim};
use crate::tools;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The part of the picture to keep, in source pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropBox {
    pub w: u32,
    pub h: u32,
    pub x: u32,
    pub y: u32,
}

impl CropBox {
    pub(crate) fn filter(self) -> String {
        format!("crop={}:{}:{}:{}", self.w, self.h, self.x, self.y)
    }
}

/// One file with everything that was set for it alone.
pub struct Source<'a> {
    pub path: &'a Path,
    pub info: &'a Info,
    pub trim: Option<Trim>,
    /// Start and length of the loop, for the GIF tool.
    pub clip: (f64, f64),
    pub crop: Option<CropBox>,
    /// What is on a GIF.
    pub canvas: &'a Canvas,
    /// What comes after it, when several pieces become one file: more parts of
    /// this file, or other files.
    pub joined: Vec<Source<'a>>,
}

/// One command, and how many seconds of output it works through.
#[derive(Debug)]
pub struct Stage {
    pub cmd: Vec<OsString>,
    pub seconds: f64,
    /// The pictures that it prints go into this file.
    pub gif: Option<gifenc::Target>,
}

/// One way to make the output.
#[derive(Debug)]
pub struct Attempt {
    pub stages: Vec<Stage>,
    /// How big this turns out next to the other attempts, where that is known.
    /// 0 is unknown. Attempts that can't fit either are skipped by it.
    pub weight: f64,
}

impl From<Vec<Stage>> for Attempt {
    fn from(stages: Vec<Stage>) -> Self {
        Self { stages, weight: 0.0 }
    }
}

/// Run every stage of the first attempt. With `max_bytes`, go on to the next
/// attempt until the output fits.
#[derive(Debug)]
pub struct Plan {
    pub attempts: Vec<Attempt>,
    pub max_bytes: Option<u64>,
}

impl Plan {
    pub(crate) fn once(stages: Vec<Stage>) -> Self {
        Self { attempts: vec![stages.into()], max_bytes: None }
    }
}

type Segment = Option<(f64, f64)>;

pub(crate) struct Args(pub Vec<OsString>);

impl Args {
    pub fn add<T: Into<OsString>>(mut self, args: impl IntoIterator<Item = T>) -> Self {
        self.0.extend(args.into_iter().map(Into::into));
        self
    }

    /// ffmpeg reading `path`. -ss and -t go before -i, so they trim the input
    /// and the filters only ever see the clip. After -i, -t caps the output
    /// instead, which breaks everything that stretches time (speed, reverse).
    fn input(path: &Path, segment: Segment) -> Self {
        Self(vec![tools::path("ffmpeg").into(), "-y".into()]).and_input(path, segment)
    }

    pub fn and_input(mut self, path: &Path, segment: Segment) -> Self {
        if let Some((start, length)) = segment {
            self = self.add(["-ss", &format!("{start:.3}"), "-t", &format!("{length:.3}")]);
        }
        self.add(["-i"]).add([path])
    }

    pub fn inputs(takes: &[Take]) -> Self {
        let first = Self::input(takes[0].src.path, takes[0].range);
        takes[1..].iter().fold(first, |args, take| args.and_input(take.src.path, take.range))
    }

    fn filter(self, flag: &str, chain: &str) -> Self {
        if chain.is_empty() { self } else { self.add([flag, chain]) }
    }

    pub fn write(self, output: &Path, seconds: f64) -> Stage {
        // Puts the index in front, so a player or Discord can start at once.
        let mp4 = output.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
        let args = if mp4 { self.add(["-movflags", "+faststart"]) } else { self };
        let args = args.add(["-progress", "pipe:1", "-nostats"]).add([output]);
        Stage { cmd: args.0, seconds, gif: None }
    }

    pub fn write_gif(self, gif: gifenc::Target, seconds: f64) -> Stage {
        let args = self.add(["-an", "-f", "rawvideo", "-pix_fmt", "rgba", "-progress", "pipe:2", "-nostats", "-"]);
        Stage { cmd: args.0, seconds, gif: Some(gif) }
    }
}

/// `scratch` is an empty folder for the files a two pass encode leaves behind.
pub fn plan(src: &Source, s: &Settings, outputs: &[PathBuf], scratch: &Path) -> Result<Plan, String> {
    let first = outputs.first().ok_or("cannot split this file")?;
    match s.tool {
        Tool::Compress => video(src, s, outputs, scratch),
        Tool::Gif => gif(src, s, first, scratch),
        Tool::Images => images(src, s, first),
        Tool::Audio => audio(src, s, first),
        Tool::Download => Err("nothing to encode".into()),
    }
}

/// A stretch of one file. A job is made of one, or of several in a row.
#[derive(Clone)]
pub(crate) struct Take<'a> {
    pub src: &'a Source<'a>,
    /// None is the whole file.
    pub range: Segment,
    pub seconds: f64,
    /// What to cut away: the box drawn on this file, or the black bars it has.
    pub crop: Option<CropBox>,
}

pub(crate) fn pieces<'a>(src: &'a Source<'a>) -> impl Iterator<Item = &'a Source<'a>> {
    std::iter::once(src).chain(&src.joined)
}

fn takes<'a>(src: &'a Source<'a>, outside: &str) -> Result<Vec<Take<'a>>, String> {
    let take = |src: &'a Source<'a>| {
        let (range, seconds) = segment(src, outside)?;
        Ok(Take { src, range, seconds, crop: src.crop })
    };
    let takes = pieces(src).map(take).collect::<Result<Vec<_>, String>>()?;
    if takes.len() > 1 && let Some(take) = takes.iter().find(|t| t.seconds <= 0.0) {
        let name = take.src.path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} has no known duration, so it can't be joined"));
    }
    Ok(takes)
}

/// `length` seconds of `takes`, counted from `from` as if they were one file.
fn slice<'a>(takes: &[Take<'a>], from: f64, length: f64) -> Vec<Take<'a>> {
    let mut before = 0.0;
    let mut found = Vec::new();
    for take in takes {
        let (a, b) = ((from - before).max(0.0), (from + length - before).min(take.seconds));
        before += take.seconds;
        if b - a > 0.001 {
            let start = take.range.map_or(0.0, |(start, _)| start);
            found.push(Take { range: Some((start + a, b - a)), seconds: b - a, ..take.clone() });
        }
    }
    found
}

/// Whether these come from different files, which can differ in every way.
pub(crate) fn is_mixed(takes: &[Take]) -> bool {
    takes.iter().any(|t| t.src.path != takes[0].src.path)
}

/// Makes a picture of any shape fit the first one, so they can follow each other.
fn same_shape(w: u32, h: u32, fps: f64, pixels: &str) -> String {
    format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:-1:-1,setsar=1,fps={fps},\
         format={pixels}"
    )
}

/// The trim as (start, seconds), kept inside the file.
fn segment(src: &Source, outside: &str) -> Result<(Segment, f64), String> {
    let duration = src.info.duration;
    let seconds = trimmed_duration(duration, src.trim);
    let Some((start, _)) = src.trim else { return Ok((None, seconds)) };
    if seconds <= 0.0 {
        return Err(outside.into());
    }
    let start = if duration > 0.0 { start.min((duration - 0.1).max(0.0)) } else { start };
    Ok((Some((start, seconds)), seconds))
}

// ---- Video ----

/// HDR squeezed into SDR without this looks washed out and grey.
pub(crate) const TONEMAP: &str = "zscale=t=linear:npl=100,format=gbrpf32le,tonemap=tonemap=hable:desat=0,\
                       zscale=p=bt709:t=bt709:m=bt709:r=tv,format=yuv420p";
const LOUDNORM: &str = "loudnorm=I=-16:TP=-1.5:LRA=11";

/// H.265 and AV1 carry 10 bit (and with it HDR) as it is.
fn keeps_10bit(info: &Info, s: &Settings) -> bool {
    info.is_10bit() && s.codec != Codec::H264
}

fn video(src: &Source, s: &Settings, outputs: &[PathBuf], scratch: &Path) -> Result<Plan, String> {
    let mut takes = takes(src, "the trim range is outside this video")?;
    let seconds: f64 = takes.iter().map(|t| t.seconds).sum();
    if s.cut_only {
        return cut(&takes, &outputs[0], seconds, scratch);
    }
    if s.crop == Crop::BlackBars {
        let mut last: Option<(&Path, Option<CropBox>)> = None;
        for take in takes.iter_mut().filter(|t| t.crop.is_none()) {
            let Source { path, info, .. } = *take.src;
            let bars = last.filter(|(measured, _)| *measured == path).map(|(_, bars)| bars);
            take.crop = bars.unwrap_or_else(|| {
                detect_crop(path, info.duration).filter(|c| is_believable(*c, info))
            });
            last = Some((path, take.crop));
        }
    }
    let speed = s.speed.factor();
    let all = Encode::new(s, &takes, scratch);
    if s.goal == Goal::Quality {
        return Ok(Plan::once(vec![all.quality(&outputs[0], &takes, seconds / speed, None)]));
    }

    let mb = s.size_mb().ok_or("Enter a valid size in MB.")?;
    let max_bytes = Some((mb * 1024.0 * 1024.0) as u64);
    // Graphics cards miss their target by more than the two pass encoders do.
    let safety = if s.hardware == Hardware::Cpu { 0.95 } else { 0.90 };
    let sound_kbps = f64::from(audio_kbps(sized_audio(s.audio)).unwrap_or(0));
    let budget = |seconds: f64| kbps_for_target(seconds, mb, sound_kbps, safety);
    let fitting = |kbps| Settings { resolution: fitting_resolution(src.info, s, kbps), ..s.clone() };

    if s.goal == Goal::Target {
        let kbps = budget(seconds / speed);
        if seconds <= 0.0 || kbps < MIN_VIDEO_KBPS {
            return Err("target too small for this file".into());
        }
        let fitted = fitting(kbps);
        let encode = Encode { s: &fitted, ..all };
        let shrunk = fitted.resolution != s.resolution;
        let attempts = encode.fit(&[(&outputs[0], takes.clone())], seconds / speed, kbps, shrunk);
        return Ok(Plan { attempts, max_bytes });
    }

    // Split: equal parts, each with a size limit of its own.
    if seconds <= 0.0 {
        return Err("cannot split this file".into());
    }
    let each = seconds / outputs.len() as f64;
    let kbps = budget(each / speed);
    if kbps < MIN_VIDEO_KBPS {
        return Err("parts still too big; raise the size or the part count".into());
    }
    let fitted = fitting(kbps);
    let encode = Encode { s: &fitted, ..all };
    let shrunk = fitted.resolution != s.resolution;
    let part = |(i, output)| (output, slice(&takes, i as f64 * each, each));
    let parts: Vec<_> = outputs.iter().enumerate().map(part).collect();
    Ok(Plan { attempts: encode.fit(&parts, each / speed, kbps, shrunk), max_bytes })
}

/// Copied packets can't be cut between keyframes, so every start snaps back.
fn cut(takes: &[Take], output: &Path, seconds: f64, scratch: &Path) -> Result<Plan, String> {
    const TRACKS: [&str; 6] = ["-map", "0:v?", "-map", "0:a?", "-map", "0:s?"];
    let copy = |take: &Take, output: &Path| {
        let (start, length) = take.range?;
        let args = Args(vec![tools::path("ffmpeg").into(), "-y".into()])
            .add(["-ss", &format!("{start:.3}"), "-i"])
            .add([take.src.path])
            .add(["-t", &format!("{length:.3}")])
            .add(TRACKS)
            .add(["-c", "copy", "-avoid_negative_ts", "make_zero"]);
        Some(args.write(output, take.seconds))
    };
    if let [take] = takes {
        let stage = copy(take, output).ok_or("no trim range set for this file")?;
        return Ok(Plan::once(vec![stage]));
    }
    // Packets of different files only follow each other when they are alike.
    let kind = |t: &Take| {
        let i = t.src.info;
        (i.video_codec.clone(), i.audio_codec.clone(), i.pix_fmt.clone(), i.width, i.height, i.audio_tracks)
    };
    if let Some(other) = takes.iter().find(|t| kind(t) != kind(&takes[0])) {
        let name = other.src.path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} is a different kind of video. Turn off Cut only to join it"));
    }
    let ext = output.extension().unwrap_or_default();
    let mut stages = Vec::new();
    let mut list = String::new();
    for (i, take) in takes.iter().enumerate() {
        let part = scratch.join(format!("part{i}")).with_extension(ext);
        let file = match copy(take, &part) {
            Some(stage) => {
                stages.push(stage);
                part
            }
            None => std::path::absolute(take.src.path).unwrap_or_else(|_| take.src.path.into()),
        };
        list += &format!("file '{}'\n", file.to_string_lossy().replace('\'', r"'\''"));
    }
    let list_file = scratch.join("parts.txt");
    std::fs::write(&list_file, list).map_err(|e| e.to_string())?;
    let join = Args(vec![tools::path("ffmpeg").into(), "-y".into()])
        .add(["-f", "concat", "-safe", "0", "-i"])
        .add([list_file])
        .add(TRACKS)
        .add(["-c", "copy"]);
    stages.push(join.write(output, seconds));
    Ok(Plan::once(stages))
}

/// A size needs to know what the audio takes, so it can't be copied.
fn sized_audio(audio: AudioMode) -> AudioMode {
    if audio == AudioMode::Copy { AudioMode::Aac128 } else { audio }
}

fn escape(text: &str, special: &str) -> String {
    text.chars().flat_map(|c| special.contains(c).then_some('\\').into_iter().chain([c])).collect()
}

/// ffmpeg parses this twice, the graph and then the filter's own options, so
/// special characters need two levels of escaping. Quotes break on the second.
pub(crate) fn filter_path(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let path = path.to_string_lossy();
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.into_owned() };
    escape(&escape(&path, r"\':"), r"\',;[]")
}

/// The subtitles to burn into this video, if there are any.
fn find_subtitles(s: &Settings, video: &Path) -> Option<PathBuf> {
    match &s.subtitles {
        Subtitles::Off => None,
        Subtitles::File(path) => Some(path.clone()).filter(|p| p.exists()),
        Subtitles::Auto => {
            ["srt", "ass", "vtt"].iter().map(|ext| video.with_extension(ext)).find(|p| p.exists())
        }
    }
}

fn video_filters(take: &Take, s: &Settings, ten_bit: bool) -> String {
    let info = take.src.info;
    let mut chain: Vec<String> = Vec::new();
    // First, because combing survives scaling and looks terrible encoded.
    if info.is_interlaced() {
        chain.push("bwdif".into());
    }
    // Then the crop: it is measured in source pixels, and every filter after it
    // has less to do. The box drawn on this file wins over the menu.
    match (take.crop, s.crop) {
        (Some(crop), _) => chain.push(crop.filter()),
        (None, Crop::Off | Crop::BlackBars) => {}
        (None, Crop::Vertical) => chain.push(r"crop=min(iw\,trunc(ih*9/16/2)*2):ih".into()),
        (None, Crop::Square) => {
            chain.push(r"crop=trunc(min(iw\,ih)/2)*2:trunc(min(iw\,ih)/2)*2".into());
        }
    }
    if info.is_hdr() && !ten_bit {
        chain.push(TONEMAP.into());
    }
    chain.extend(s.rotate.filter().map(Into::into));
    // Before any downscale: it works best on the original pixels.
    chain.extend(s.denoise.filter().map(Into::into));
    chain.extend(s.resolution.height().map(|h| format!("scale=-2:{h}")));
    let fps = s.fps.rate().map(|fps| format!("fps={fps}"));
    let subtitles = find_subtitles(s, take.src.path).map(|path| {
        let burn = format!("subtitles=filename={}", filter_path(&path));
        // A trimmed input starts counting at 0, but the subtitles don't.
        match take.range {
            Some((start, _)) if start > 0.0 => {
                format!("setpts=PTS+{start:.3}/TB,{burn},setpts=PTS-{start:.3}/TB")
            }
            _ => burn,
        }
    });
    if s.speed == Speed::X1 {
        chain.extend(fps.into_iter().chain(subtitles));
    } else {
        // Subtitles follow the original clock, so they go in before it changes.
        chain.extend(subtitles);
        chain.push(format!("setpts=PTS/{}", s.speed.factor()));
        chain.extend(fps);
    }
    chain.join(",")
}

/// One dark scene must not crop a video down to nothing: only accept real bars
/// that leave most of the picture.
fn is_believable(c: CropBox, info: &Info) -> bool {
    let bars = c.w + 8 <= info.width || c.h + 8 <= info.height;
    let kept = f64::from(c.w) * f64::from(c.h);
    bars && kept >= 0.25 * f64::from(info.width) * f64::from(info.height)
}

/// atempo filters for a speed. One covers 0.5x and up, slower ones chain.
fn atempo(mut speed: f64) -> Vec<String> {
    let mut chain = Vec::new();
    if speed == 1.0 {
        return chain;
    }
    while speed < 0.5 {
        chain.push("atempo=0.5".into());
        speed *= 2.0;
    }
    chain.push(format!("atempo={speed}"));
    chain
}

/// Every track summed at its recorded level. Without normalize=0 each one is
/// divided by the number of tracks, and game plus mic comes out at half volume.
fn mix(input: usize, tracks: u32) -> String {
    let inputs: String = (0..tracks).map(|i| format!("[{input}:a:{i}]")).collect();
    format!("{inputs}amix=inputs={tracks}:duration=longest:normalize=0")
}

/// The size of the picture after every filter that changes it.
fn picture_size(take: &Take, s: &Settings) -> (u32, u32) {
    let info = take.src.info;
    let even = |side: f64| ((side / 2.0).round() as u32 * 2).max(2);
    let (mut w, mut h) = take.crop.map_or((info.width, info.height), |c| (c.w, c.h));
    match s.crop {
        _ if take.crop.is_some() => {}
        Crop::Vertical => w = w.min(h * 9 / 16 / 2 * 2),
        Crop::Square => (w, h) = (w.min(h), w.min(h)),
        Crop::Off | Crop::BlackBars => {}
    }
    if matches!(s.rotate, Rotate::Left | Rotate::Right) {
        (w, h) = (h, w);
    }
    if let Some(to) = s.resolution.height().filter(|_| h > 0) {
        (w, h) = (even(f64::from(w) * f64::from(to) / f64::from(h)), to);
    }
    (even(f64::from(w)), even(f64::from(h)))
}

#[derive(Clone, Copy)]
struct Encode<'a> {
    src: &'a Source<'a>,
    s: &'a Settings,
    scratch: &'a Path,
    audio: AudioMode,
    /// Keep 10 bit (and with it HDR). Joined files must agree on it.
    ten_bit: bool,
}

impl<'a> Encode<'a> {
    fn new(s: &'a Settings, takes: &[Take<'a>], scratch: &'a Path) -> Self {
        let first = takes[0].src;
        let alike = |t: &Take| {
            keeps_10bit(t.src.info, s) && t.src.info.color_transfer == first.info.color_transfer
        };
        Self { src: first, s, scratch, audio: s.audio, ten_bit: takes.iter().all(alike) }
    }

    fn encoder(&self) -> &'static str {
        encoder_name(self.s.hardware, self.s.codec)
    }

    fn pixel_format(&self) -> &'static str {
        match (self.ten_bit, self.s.hardware) {
            (true, Hardware::Cpu) => "yuv420p10le",
            (true, _) => "p010le",
            // Plays everywhere, and the graphics cards need it.
            (false, _) => "yuv420p",
        }
    }

    fn pixels(&self, args: Args) -> Args {
        args.add(["-pix_fmt", self.pixel_format()])
    }

    /// Everything that happens to the picture. Several takes also bring their
    /// sound along: joining the two apart would let them drift.
    fn picture(&self, args: Args, takes: &[Take], sound: bool) -> Args {
        if let [take] = takes {
            return args.filter("-vf", &video_filters(take, self.s, self.ten_bit));
        }
        let sound = sound && self.has_sound(takes);
        let args = args.add(["-filter_complex", &self.join(takes, sound), "-map", "[v]"]);
        if sound { args.add(["-map", "[a]"]) } else { args }
    }

    fn has_sound(&self, takes: &[Take]) -> bool {
        self.audio != AudioMode::Remove && takes.iter().any(|t| t.src.info.audio_tracks > 0)
    }

    fn join(&self, takes: &[Take], sound: bool) -> String {
        let s = self.s;
        let shape = is_mixed(takes).then(|| {
            let (w, h) = picture_size(&takes[0], s);
            let fps = s.fps.rate().map_or(self.src.info.fps, f64::from);
            same_shape(w, h, if fps > 0.0 { fps } else { 30.0 }, self.pixel_format())
        });
        let (mut graph, mut order) = (String::new(), String::new());
        for (i, take) in takes.iter().enumerate() {
            let filters = video_filters(take, s, self.ten_bit);
            let chain = [Some(filters).filter(|f| !f.is_empty()), shape.clone()];
            let chain = chain.into_iter().flatten().collect::<Vec<_>>().join(",");
            graph += &format!("[{i}:v:0]{}[v{i}];", if chain.is_empty() { "null" } else { &chain });
            order += &format!("[v{i}]");
            if sound {
                let sound = joined_sound(i, take, s.audio_track, s.speed.factor());
                graph += &format!("{sound}[a{i}];");
                order += &format!("[a{i}]");
            }
        }
        graph += &format!("{order}concat=n={}:v=1:a={}[v]", takes.len(), u8::from(sound));
        match (sound, self.audio) {
            (false, _) => {}
            (true, AudioMode::Boost) => graph += &format!("[mixed];[mixed]{LOUDNORM}[a]"),
            (true, _) => graph += "[a]",
        }
        graph
    }

    fn tag(&self, args: Args) -> Args {
        // Without this tag Apple devices refuse H.265 in an MP4.
        if self.s.codec == Codec::H265 { args.add(["-tag:v", "hvc1"]) } else { args }
    }

    /// The app has one quality scale, x265's. This maps it to each encoder's.
    fn quality_value(&self) -> u32 {
        let offset = match self.s.codec {
            Codec::H265 => 0,
            Codec::Av1 => 7,
            Codec::H264 => -4,
        };
        self.s.crf.saturating_add_signed(offset).min(51)
    }

    fn preset(&self) -> String {
        match self.s.codec {
            Codec::Av1 => self.s.preset.svt().to_string(),
            _ => self.s.preset.label().into(),
        }
    }

    /// One pass at constant quality. `ceiling` caps the bitrate where the
    /// encoder can combine the two.
    fn quality(&self, output: &Path, takes: &[Take], seconds: f64, ceiling: Option<u32>) -> Stage {
        let q = self.quality_value().to_string();
        let mut args = Args::inputs(takes).add(["-c:v", self.encoder()]);
        args = match self.s.hardware {
            Hardware::Cpu => args.add(["-preset", &self.preset(), "-crf", &q]),
            Hardware::Nvenc => {
                args.add(["-preset", "p5", "-rc", "vbr", "-cq", &q, "-b:v", "0"])
            }
            Hardware::Amf => {
                // AV1 counts to 255 here instead of 51.
                let q = match self.s.codec {
                    Codec::Av1 => (self.quality_value() * 5).min(255).to_string(),
                    _ => q,
                };
                let args =
                    args.add(["-quality", "quality", "-rc", "cqp", "-qp_i", &q, "-qp_p", &q]);
                if self.s.codec == Codec::H264 { args.add(["-qp_b", &q]) } else { args }
            }
            Hardware::Qsv => args.add(["-preset", "slower", "-global_quality", &q]),
        };
        let caps = match self.s.hardware {
            Hardware::Cpu => self.s.codec != Codec::Av1,
            Hardware::Nvenc => true,
            Hardware::Amf | Hardware::Qsv => false,
        };
        if let Some(cap) = ceiling.filter(|_| caps) {
            args = args.add(["-maxrate", &format!("{cap}k"), "-bufsize", &format!("{}k", 2 * cap)]);
        }
        let args = self.picture(self.tag(self.pixels(args)), takes, true);
        self.sound(args, takes).write(output, seconds)
    }

    /// Stay under `kbps` in every part. When that is far more than this video
    /// needs, encoding at the limit would inflate it (a 12 MB clip with a
    /// 500 MB target), so first try constant quality with the limit as a
    /// ceiling. A short, busy clip can still end up over it that way. When it was
    /// `shrunk` to fit there is no room by definition, and all of it is used.
    fn fit(self, parts: &[(&PathBuf, Vec<Take>)], seconds: f64, kbps: f64, shrunk: bool) -> Vec<Attempt> {
        let needed = needed_kbps(self.src.info, self.s, output_shape(self.src.info, self.s));
        let mut attempts = Vec::new();
        if !shrunk && needed > 0.0 && needed * 1.2 <= kbps {
            // 500 MB for 3 seconds would overflow ffmpeg's 32 bit buffer size.
            let ceiling = Some(kbps.min(needed * 4.0) as u32);
            let stages = parts.iter().map(|(to, takes)| self.quality(to, takes, seconds, ceiling));
            attempts.push(stages.collect::<Vec<_>>().into());
        }
        let exact = Self { audio: sized_audio(self.audio), ..self };
        let stages = parts.iter().enumerate();
        let stages = stages.flat_map(|(i, (to, takes))| exact.sized(to, takes, seconds, kbps as u32, i));
        attempts.push(stages.collect::<Vec<_>>().into());
        attempts
    }

    /// Aim for a bitrate. x264 and x265 look at the whole video first.
    fn sized(&self, output: &Path, takes: &[Take], seconds: f64, kbps: u32, part: usize) -> Vec<Stage> {
        let rate = format!("{kbps}k");
        let args = || Args::inputs(takes).add(["-c:v", self.encoder()]);
        if self.s.hardware == Hardware::Cpu {
            let args = || self.pixels(args().add(["-preset", &self.preset(), "-b:v", &rate]));
            if self.s.codec == Codec::Av1 {
                let args = self.picture(args(), takes, true);
                return vec![self.sound(args, takes).write(output, seconds)];
            }
            let stats = self.scratch.join(format!("pass{part}"));
            let pass = |n: u8| {
                let args = self.picture(args(), takes, n == 2);
                if self.s.codec == Codec::H265 {
                    // x265 ignores -passlogfile and would litter the working folder.
                    let stats = stats.to_string_lossy();
                    let stats = if cfg!(windows) { stats.replace('\\', "/") } else { stats.into() };
                    let stats = escape(&format!("{stats}.log"), r"\':");
                    args.add(["-x265-params", &format!("pass={n}:stats={stats}")])
                } else {
                    args.add(["-pass", &n.to_string(), "-passlogfile"]).add([&stats])
                }
            };
            let null = Path::new(if cfg!(windows) { "nul" } else { "/dev/null" });
            let first = pass(1)
                .add(["-an", "-progress", "pipe:1", "-nostats", "-f", "null"])
                .add([null]);
            return vec![
                Stage { cmd: first.0, seconds, gif: None },
                self.sound(self.tag(pass(2)), takes).write(output, seconds),
            ];
        }
        let args = match self.s.hardware {
            Hardware::Amf => args().add(["-quality", "quality", "-rc", "vbr_peak"]),
            Hardware::Qsv => args().add(["-preset", "slower"]),
            _ => args().add(["-preset", "p5", "-rc", "vbr"]),
        };
        let buffer = format!("{}k", 2 * kbps);
        let mut args = args.add(["-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer]);
        if self.s.hardware == Hardware::Nvenc {
            args = args.add(["-multipass", "fullres"]);
        }
        let args = self.picture(self.tag(self.pixels(args)), takes, true);
        vec![self.sound(args, takes).write(output, seconds)]
    }

    /// Which audio goes in, and how.
    fn sound(&self, args: Args, takes: &[Take]) -> Args {
        let tempo = atempo(self.s.speed.factor());
        let boost = self.audio == AudioMode::Boost;
        let aac = |args: Args| {
            let args = if boost { args.add(["-ar", "48000"]) } else { args };
            args.add(["-c:a", "aac", "-b:a", &format!("{}k", audio_kbps(self.audio).unwrap_or(192))])
        };
        if self.audio == AudioMode::Remove || takes.len() > 1 && !self.has_sound(takes) {
            return args.add(["-an"]);
        }
        if takes.len() > 1 {
            // The picture brought it along.
            return aac(args);
        }
        let mut chain = tempo;
        if boost {
            // After any speed change, so it measures what will be heard. It
            // resamples to 192 kHz inside, hence the -ar above.
            chain.push(LOUDNORM.into());
        }
        let tracks = self.src.info.audio_tracks;
        if self.s.audio_track == AudioTrack::Mix && tracks > 1 {
            chain.insert(0, mix(0, tracks));
            let graph = format!("{}[aout]", chain.join(","));
            return aac(args.add(["-filter_complex", &graph, "-map", "0:v:0", "-map", "[aout]"]));
        }
        let args = match self.s.audio_track.index() {
            // The ? keeps files with fewer tracks working in a batch.
            Some(track) => args.add(["-map", "0:v:0", "-map", &format!("0:a:{track}?")]),
            None => args,
        };
        if chain.is_empty() && self.audio == AudioMode::Copy {
            return args.add(["-c:a", "copy"]);
        }
        aac(args.filter("-af", &chain.join(",")))
    }
}

/// The sound of one take, ready to follow another. Silence where there is none.
fn joined_sound(input: usize, take: &Take, track: AudioTrack, speed: f64) -> String {
    let tracks = take.src.info.audio_tracks;
    let index = track.index().unwrap_or(0);
    if index >= tracks {
        return format!("anullsrc=r=48000:cl=stereo,atrim=duration={:.3}", take.seconds / speed);
    }
    let mut chain = match track {
        AudioTrack::Mix if tracks > 1 => vec![mix(input, tracks)],
        _ => vec![format!("[{input}:a:{index}]anull")],
    };
    chain.extend(atempo(speed));
    chain.push("aresample=48000,aformat=channel_layouts=stereo".into());
    chain.join(",")
}

pub fn encoder_name(hardware: Hardware, codec: Codec) -> &'static str {
    match (hardware, codec) {
        (Hardware::Cpu, Codec::H265) => "libx265",
        (Hardware::Cpu, Codec::Av1) => "libsvtav1",
        (Hardware::Cpu, Codec::H264) => "libx264",
        (Hardware::Nvenc, Codec::H265) => "hevc_nvenc",
        (Hardware::Nvenc, Codec::Av1) => "av1_nvenc",
        (Hardware::Nvenc, Codec::H264) => "h264_nvenc",
        (Hardware::Amf, Codec::H265) => "hevc_amf",
        (Hardware::Amf, Codec::Av1) => "av1_amf",
        (Hardware::Amf, Codec::H264) => "h264_amf",
        (Hardware::Qsv, Codec::H265) => "hevc_qsv",
        (Hardware::Qsv, Codec::Av1) => "av1_qsv",
        (Hardware::Qsv, Codec::H264) => "h264_qsv",
    }
}

// ---- Images ----

/// Qualities to try for a size limit, best first. WebP counts up to 100, the
/// others count down to better.
fn quality_ladder(format: ImgFormat) -> &'static [u32] {
    match format {
        ImgFormat::Webp => &[92, 80, 62, 45, 30, 20],
        ImgFormat::Avif => &[22, 30, 38, 46, 54, 62],
        ImgFormat::Jpeg => &[3, 6, 10, 15, 22, 31],
        ImgFormat::Png => &[0],
    }
}

fn images(src: &Source, s: &Settings, output: &Path) -> Result<Plan, String> {
    let ladder = quality_ladder(s.img_format);
    let chosen = match s.img_quality {
        ImgQuality::High => 0,
        ImgQuality::Balanced => 1,
        ImgQuality::Small => 2,
    };
    let from_chosen = &ladder[chosen.min(ladder.len() - 1)..];
    let Some(kilobytes) = s.img_max.kilobytes() else {
        return Ok(Plan::once(vec![image(src, s, output, from_chosen[0], None)?]));
    };
    // First lower the quality, then make the picture smaller.
    let worst = ladder[ladder.len() - 1];
    let lower = from_chosen.iter().map(|q| (*q, None));
    let smaller = [0.85, 0.7, 0.55, 0.4, 0.3].map(|scale| (worst, Some(scale)));
    let attempts = lower.chain(smaller).map(|(q, scale)| Ok(vec![image(src, s, output, q, scale)?].into()));
    Ok(Plan { attempts: attempts.collect::<Result<_, String>>()?, max_bytes: Some(kilobytes * 1024) })
}

fn image(src: &Source, s: &Settings, output: &Path, q: u32, shrink: Option<f64>) -> Result<Stage, String> {
    let avif = s.img_format == ImgFormat::Avif;
    let scale = |f: f64| format!("scale=trunc(iw*{f}/2)*2:trunc(ih*{f}/2)*2:flags=lanczos");
    let mut chain: Vec<String> = Vec::new();
    if matches!(s.img_format, ImgFormat::Jpeg | ImgFormat::Avif) && src.info.may_be_transparent() {
        // ffmpeg would put the picture on black.
        chain.push(
            "format=rgba,split[pic][bg];[bg]lutrgb=r=255:g=255:b=255:a=255[white];\
             [white][pic]overlay=format=auto"
                .into(),
        );
    }
    chain.extend(src.crop.map(CropBox::filter));
    chain.extend(s.img_rotate.filter().map(Into::into));
    chain.extend(match s.img_resize {
        ImgResize::Keep => None,
        ImgResize::X2 => Some(scale(2.0)),
        ImgResize::X15 => Some(scale(1.5)),
        ImgResize::X05 => Some(scale(0.5)),
        ImgResize::Max2160 | ImgResize::Max1080 | ImgResize::Max720 => {
            let h = match s.img_resize {
                ImgResize::Max2160 => 2160,
                ImgResize::Max1080 => 1080,
                _ => 720,
            };
            Some(if avif {
                format!(r"scale=-2:trunc(min({h}\,ih)/2)*2:flags=lanczos")
            } else {
                format!(r"scale=-2:min({h}\,ih):flags=lanczos")
            })
        }
    });
    // shortcut: the looks that go by width (blur, blocks) take that of the source.
    let grade = s.img_grade.filters(f64::from(src.crop.map_or(src.info.width, |c| c.w)))?.join(",");
    if !grade.is_empty() {
        let clear = src.info.may_be_transparent() && matches!(s.img_format, ImgFormat::Webp | ImgFormat::Png);
        chain.push(if clear { keep_clear(&grade, false) } else { grade });
    }
    chain.extend(shrink.map(scale));
    // AVIF is written as 4:2:0, which needs even sides.
    if avif && !chain.iter().any(|f| f.starts_with("scale")) {
        chain.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
    }
    let q = q.to_string();
    let args = Args::input(src.path, None).add(picture_filter(src.info.tile_group, &chain.join(",")));
    let args = match s.img_format {
        ImgFormat::Webp => args.add(["-c:v", "libwebp", "-quality", &q]),
        ImgFormat::Avif => args.add([
            "-c:v", "libaom-av1", "-crf", &q, "-b:v", "0", "-still-picture", "1", "-pix_fmt",
            "yuv420p",
        ]),
        ImgFormat::Jpeg => args.add(["-c:v", "mjpeg", "-q:v", &q, "-pix_fmt", "yuvj420p"]),
        ImgFormat::Png => args.add(["-c:v", "png"]),
    };
    let args = if s.img_strip { args.add(["-map_metadata", "-1"]) } else { args };
    Ok(args.add(["-frames:v", "1"]).write(output, 0.0))
}

// ---- Audio ----

fn audio(src: &Source, s: &Settings, output: &Path) -> Result<Plan, String> {
    let takes = takes(src, "the trim range is outside this file")?;
    let seconds: f64 = takes.iter().map(|t| t.seconds).sum();
    let speed = s.aud_speed.factor();
    if takes.len() > 1 {
        if s.aud_format == AudFormat::Copy {
            return Err("joining needs a format to convert to, a copy can't do it".into());
        }
        let (mut graph, mut order) = (String::new(), String::new());
        for (i, take) in takes.iter().enumerate() {
            graph += &format!("{}[a{i}];", joined_sound(i, take, s.aud_track, speed));
            order += &format!("[a{i}]");
        }
        let normalize = if s.aud_normalize { format!(",{LOUDNORM}") } else { String::new() };
        graph += &format!("{order}concat=n={}:v=0:a=1{normalize}[aout]", takes.len());
        let args = Args::inputs(&takes).add(["-vn", "-filter_complex", &graph, "-map", "[aout]"]);
        return Ok(Plan::once(vec![encoded(args, s).write(output, seconds / speed)]));
    }
    let range = takes[0].range;
    let args = Args::input(src.path, range).add(["-vn"]);
    let pick = |args: Args| match s.aud_track.index() {
        Some(track) => args.add(["-map", &format!("0:a:{track}?")]),
        None => args,
    };
    if s.aud_format == AudFormat::Copy {
        let args = pick(args).add(["-c:a", "copy"]);
        return Ok(Plan::once(vec![args.write(output, seconds)]));
    }
    let mut chain = atempo(speed);
    if s.aud_normalize {
        chain.push(LOUDNORM.into());
    }
    let tracks = src.info.audio_tracks;
    let args = if s.aud_track == AudioTrack::Mix && tracks > 1 {
        chain.insert(0, mix(0, tracks));
        args.add(["-filter_complex", &format!("{}[aout]", chain.join(",")), "-map", "[aout]"])
    } else {
        pick(args).filter("-af", &chain.join(","))
    };
    Ok(Plan::once(vec![encoded(args, s).write(output, seconds / speed)]))
}

fn encoded(args: Args, s: &Settings) -> Args {
    let args = if s.aud_normalize { args.add(["-ar", "48000"]) } else { args };
    let args = args.add(["-c:a", audio_encoder(s.aud_format)]);
    if s.aud_format.is_lossy() {
        args.add(["-b:a", &format!("{}k", s.aud_quality.kbps())])
    } else {
        args
    }
}

fn audio_encoder(format: AudFormat) -> &'static str {
    match format {
        AudFormat::Mp3 => "libmp3lame",
        AudFormat::M4a => "aac",
        AudFormat::Opus => "libopus",
        AudFormat::Flac => "flac",
        AudFormat::Wav => "pcm_s16le",
        AudFormat::Copy => "copy",
    }
}

// ---- Where it goes ----

/// The files a job will write, before making sure those names are free.
pub fn outputs(src: &Source, s: &Settings, folder: Option<&Path>) -> Vec<PathBuf> {
    let folder = folder.or(src.path.parent()).unwrap_or(Path::new(""));
    let mut stem = src.path.file_stem().unwrap_or_default().to_string_lossy();
    if src.joined.iter().any(|piece| piece.path != src.path) {
        stem += "_joined";
    }
    let named = |ending: String| folder.join(format!("{stem}{ending}"));
    // Converting to the same format would land on the source itself.
    let converted = |ending: &str| {
        let output = named(ending.into());
        let taken = same_file(&output, src.path);
        vec![if taken { named(format!("_laxy{ending}")) } else { output }]
    };
    match s.tool {
        Tool::Download => Vec::new(),
        Tool::Images => converted(match s.img_format {
            ImgFormat::Webp => ".webp",
            ImgFormat::Avif => ".avif",
            ImgFormat::Jpeg => ".jpg",
            ImgFormat::Png => ".png",
        }),
        Tool::Gif => converted(match s.gif_format {
            GifFormat::Gif => ".gif",
            GifFormat::Webp => ".webp",
            GifFormat::Mp4 => "_loop.mp4",
            GifFormat::Apng => ".png",
            GifFormat::Frames => "_frames",
        }),
        Tool::Audio => converted(match s.aud_format {
            AudFormat::Mp3 => ".mp3",
            AudFormat::M4a => ".m4a",
            // Opus, in the container that players and Discord recognise.
            AudFormat::Opus => ".ogg",
            AudFormat::Flac => ".flac",
            AudFormat::Wav => ".wav",
            // A container that holds the source's own codec.
            AudFormat::Copy => match src.info.audio_codec.as_deref() {
                Some("aac" | "alac") => ".m4a",
                Some("mp3") => ".mp3",
                Some("opus" | "vorbis") => ".ogg",
                Some("flac") => ".flac",
                Some(pcm) if pcm.starts_with("pcm_") => ".wav",
                _ => ".mka",
            },
        }),
        Tool::Compress if s.cut_only => {
            let ext = src.path.extension().map_or("mp4".into(), |e| e.to_string_lossy());
            vec![named(format!("_cut.{ext}"))]
        }
        Tool::Compress => {
            let codec = match s.codec {
                Codec::H265 => "h265",
                Codec::Av1 => "av1",
                Codec::H264 => "h264",
            };
            if s.goal != Goal::Split {
                return vec![named(format!("_{codec}.mp4"))];
            }
            let seconds = pieces(src).map(|p| trimmed_duration(p.info.duration, p.trim));
            let seconds = seconds.sum::<f64>() / s.speed.factor();
            let parts = s.parts.count().unwrap_or_else(|| {
                suggest_parts(seconds, s.size_mb().unwrap_or(0.0), output_shape(src.info, s))
            });
            (1..=parts).map(|i| named(format!("_part{i}_{codec}.mp4"))).collect()
        }
    }
}

/// What makes two paths the same file. Windows ignores upper and lower case.
pub fn path_key(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    if cfg!(windows) { path.to_string_lossy().to_lowercase().into() } else { path }
}

fn same_file(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// `path`, or "name_2.ext", "name_3.ext" and so on while `taken` says no.
pub fn free_path(path: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    std::iter::once(path.to_owned())
        .chain((2..).map(|n| path.with_file_name(format!("{stem}_{n}{ext}"))))
        .find(|p| !taken(p))
        .expect("the numbers never run out")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(stage: &Stage) -> String {
        stage.cmd.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ")
    }

    fn clip() -> Info {
        Info { width: 1920, height: 1080, duration: 20.0, fps: 60.0, audio_tracks: 2, ..Default::default() }
    }

    static EMPTY: Canvas = Canvas { layers: Vec::new(), caption: String::new(), below: String::new() };

    fn source<'a>(path: &'a Path, info: &'a Info) -> Source<'a> {
        Source { path, info, trim: None, clip: (0.0, 5.0), crop: None, canvas: &EMPTY, joined: vec![] }
    }

    fn commands(info: &Info, s: &Settings) -> Vec<String> {
        let path = Path::new("/v/clip.mp4");
        let trim = s.cut.parts().unwrap().first().copied();
        let src = Source { trim, ..source(path, info) };
        let plan = plan(&src, s, &outputs(&src, s, None), Path::new("/tmp/x")).unwrap();
        plan.attempts.iter().flat_map(|a| &a.stages).map(text).collect()
    }

    #[test]
    fn a_tight_target_takes_two_passes_and_a_roomy_one_does_not_inflate() {
        let s = Settings { goal: Goal::Target, size: "10".into(), shrink_to_fit: false, ..Default::default() };
        let tight = commands(&clip(), &s);
        assert_eq!(tight.len(), 2);
        assert!(tight[0].contains("pass=1:stats=/tmp/x/pass0.log") && tight[0].contains("-an"));
        assert!(tight[1].replace('\\', "/").ends_with("/v/clip_h265.mp4"));
        let calm = Info { bit_rate: Some(1_000_000), ..clip() };
        assert!(commands(&calm, &s)[0].contains("-crf"), "2.5 MB of source is not blown up to 10");
        let shrunk = commands(&calm, &Settings { size: "5".into(), shrink_to_fit: true, ..s.clone() });
        assert!(shrunk.len() == 2 && shrunk[1].contains("720"), "a lower resolution uses all the room: {shrunk:?}");
        let roomy = commands(&clip(), &Settings { size: "500".into(), ..s });
        assert!(roomy[0].contains("-crf 23") && roomy[0].contains("-maxrate"));
        assert_eq!(roomy.len(), 3, "and two exact passes, in case that lands over the limit");
    }

    #[test]
    fn hdr_is_kept_or_tone_mapped_but_never_squeezed() {
        let hdr = Info {
            pix_fmt: Some("yuv420p10le".into()),
            color_transfer: Some("smpte2084".into()),
            ..clip()
        };
        let with = |codec| commands(&hdr, &Settings { codec, ..Default::default() }).remove(0);
        assert!(with(Codec::H265).contains("yuv420p10le") && !with(Codec::H265).contains("tonemap"));
        assert!(with(Codec::H264).contains("tonemap"));
    }

    #[test]
    fn mixing_tracks_re_encodes_and_keeps_their_volume() {
        let s = Settings { audio: AudioMode::Copy, audio_track: AudioTrack::Mix, ..Default::default() };
        let cmd = commands(&clip(), &s).remove(0);
        assert!(cmd.contains("[0:a:0][0:a:1]amix=inputs=2:duration=longest:normalize=0[aout]"));
        assert!(cmd.contains("-c:a aac -b:a 192k") && !cmd.contains("copy"));
    }

    #[test]
    fn outputs_never_land_on_the_source() {
        let (path, info) = (Path::new("/v/song.mp3"), clip());
        let src = source(path, &info);
        let s = Settings { tool: Tool::Audio, ..Default::default() };
        assert_eq!(outputs(&src, &s, None), [Path::new("/v/song_laxy.mp3")]);
        assert_eq!(outputs(&src, &s, Some(Path::new("/o"))), [Path::new("/o/song.mp3")]);
        let taken = [PathBuf::from("/o/song.mp3"), PathBuf::from("/o/song_2.mp3")];
        let free = free_path(Path::new("/o/song.mp3"), |p| taken.iter().any(|t| t == p));
        assert_eq!(free, Path::new("/o/song_3.mp3"));
    }

    #[test]
    fn subtitle_paths_survive_both_parsers() {
        let path = filter_path(Path::new("/v/it's, a [test]: one.srt"));
        // On Windows the drive comes in front.
        assert!(path.ends_with(r"/v/it\\\'s\, a \[test\]\\: one.srt"), "{path}");
    }

    #[test]
    fn an_image_limit_lowers_quality_before_size() {
        let s = Settings { tool: Tool::Images, img_max: ImgMax::Kb256, ..Default::default() };
        let tries = commands(&clip(), &s);
        assert_eq!(tries.len(), 5 + 5);
        assert!(tries[0].contains("-quality 80") && !tries[0].contains("scale"));
        assert!(tries[9].contains("-quality 20") && tries[9].contains("iw*0.3"));
    }

    #[test]
    fn a_split_can_cross_the_seam_between_two_parts() {
        let info = clip();
        let mut src = Source { trim: Some((2.0, Some(8.0))), ..source(Path::new("/v/a.mp4"), &info) };
        src.joined = vec![Source { trim: Some((15.0, None)), ..source(Path::new("/v/a.mp4"), &info) }];
        let takes = takes(&src, "").unwrap();
        let half: Vec<_> = slice(&takes, 5.5, 5.5).iter().map(|t| t.range.unwrap()).collect();
        assert_eq!(half, [(7.5, 0.5), (15.0, 5.0)]);
        let s = Settings { goal: Goal::Split, parts: Parts::P2, ..Default::default() };
        let files = outputs(&src, &s, None);
        let plan = plan(&src, &s, &files, Path::new("/tmp/x")).unwrap();
        let cmd = text(&plan.attempts[0].stages[1]);
        assert!(cmd.contains("-ss 7.500 -t 0.500 -i") && cmd.contains("concat=n=2:v=1:a=1[v][a]"), "{cmd}");
    }

    #[test]
    fn a_tight_limit_lowers_the_resolution_unless_one_was_picked() {
        let s = Settings { goal: Goal::Target, size: "2".into(), ..Default::default() };
        let auto = commands(&clip(), &s);
        assert!(auto[0].contains("scale=-2:"), "{}", auto[0]);
        let picked = commands(&clip(), &Settings { resolution: Resolution::P1080, ..s });
        assert!(picked[0].contains("scale=-2:1080"));
    }

    #[test]
    fn a_loop_limit_keeps_typed_pixels() {
        let mut s = Settings { tool: Tool::Gif, gif_max: ImgMax::Kb256, ..Default::default() };
        assert!(commands(&clip(), &s).iter().any(|c| c.contains("iw*0.24")));
        (s.gif_size, s.gif_custom_w) = (GifSize::Custom, "128".into());
        let typed = commands(&clip(), &s);
        assert!(!typed.iter().any(|c| c.contains("iw*")) && typed.iter().any(|c| c.contains("fps=5")));
    }
}
