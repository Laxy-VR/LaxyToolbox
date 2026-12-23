//! Loops: GIF, WebP, APNG, MP4 and loose frames, with everything on them.

use crate::estimate::{blend, gif_output_dims, gif_output_duration, loop_fps, seam};
use crate::gifenc;
use crate::grade::keep_clear;
use crate::layers::{Layer, Script, What, Words, draw_text, frame_files};
use crate::media::{Info, probe};
use crate::options::*;
use crate::plan::{Args, Attempt, CropBox, Plan, Source, Stage, TONEMAP, Take, is_mixed, pieces};
use crate::settings::{GifStyle, Settings};
use std::path::Path;

/// How hard one attempt squeezes a loop to get it under a limit.
#[derive(Clone, Copy)]
struct Squeeze {
    /// 0 is the quality that was picked, 3 the worst that still looks like it.
    level: usize,
    shrink: f64,
    /// The part of the frames that stays.
    frames: f64,
}

/// Lower quality first, then fewer pixels.
const SQUEEZES: [(usize, f64, f64); 9] = [
    (0, 1.0, 1.0), (1, 1.0, 1.0), (2, 1.0, 1.0), (2, 0.85, 1.0), (2, 0.7, 1.0), (2, 0.55, 1.0),
    (2, 0.42, 1.0), (3, 0.32, 1.0), (3, 0.24, 1.0),
];
/// The same in smaller steps, for a GIF: with a limit that is easy to miss, the
/// largest one that fits is worth trying more often.
const GIF_SQUEEZES: [(usize, f64, f64); 15] = [
    (0, 1.0, 1.0), (1, 1.0, 1.0), (2, 1.0, 1.0), (2, 0.92, 1.0), (2, 0.85, 1.0), (2, 0.78, 1.0), (2, 0.7, 1.0),
    (2, 0.63, 1.0), (2, 0.55, 1.0), (2, 0.48, 1.0), (2, 0.42, 1.0), (3, 0.37, 1.0), (3, 0.32, 1.0),
    (3, 0.28, 1.0), (3, 0.24, 1.0),
];
/// Pixels that were typed in stay (an emote has to be 128x128), so there the
/// frames pay for it.
const TYPED_SQUEEZES: [(usize, f64, f64); 7] = [
    (0, 1.0, 1.0), (1, 1.0, 1.0), (2, 1.0, 1.0), (3, 1.0, 1.0), (3, 1.0, 0.67), (3, 1.0, 0.5), (3, 1.0, 0.34),
];

/// The clip of one file, kept inside it.
fn clip_of<'a>(src: &'a Source<'a>, s: &Settings) -> Result<Take<'a>, String> {
    if src.info.still {
        return Ok(Take { src, range: None, seconds: s.still_seconds()?, crop: src.crop });
    }
    let (mut start, mut length) = src.clip;
    if src.info.duration > 0.0 {
        start = start.min((src.info.duration - 0.1).max(0.0));
        length = length.min(src.info.duration - start);
    }
    if length <= 0.0 {
        return Err("clip start is past the end of this file".into());
    }
    Ok(Take { src, range: Some((start, length)), seconds: length, crop: src.crop })
}

/// What stays the same however hard a loop is squeezed.
struct Loop<'a> {
    s: &'a Settings,
    takes: Vec<Take<'a>>,
    scratch: &'a Path,
    layers: Vec<&'a Layer>,
    /// What the pictures among those layers are, by the id of the layer.
    pictures: Vec<(u32, Info)>,
    /// What is written above and below it.
    captions: [Option<Words>; 2],
    fps: u32,
    /// Seconds that the pieces fade into each other.
    blend: f64,
    /// Seconds of source, and of loop without the pause at its end.
    length: f64,
    seconds: f64,
    /// Without the bars of the captions, and the height of those next to the width.
    size: (u32, u32),
    bars: [f64; 2],
    /// The size that the letters of the captions are made for.
    letters: (u32, u32),
}

pub(crate) fn gif(src: &Source, s: &Settings, output: &Path, scratch: &Path) -> Result<Plan, String> {
    let film = Loop::new(src, s, scratch)?;
    if s.gif_format == GifFormat::Frames {
        std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
    }
    let make = |squeeze| film.stages(output, squeeze);
    let limit = s.gif_max.kilobytes().filter(|_| s.gif_format != GifFormat::Frames);
    let Some(kilobytes) = limit else {
        return Ok(Plan::once(make(Squeeze { level: 0, shrink: 1.0, frames: 1.0 })?));
    };
    // How much smaller each level is, measured on two films.
    let levels = match s.gif_format {
        GifFormat::Gif | GifFormat::Frames => [0, 1, 2, 3].map(|level| gifenc::share(loss(s, level))),
        GifFormat::Webp => [1.0, 0.83, 0.7, 0.56],
        GifFormat::Mp4 => [1.0, 0.63, 0.41, 0.27],
        // Every color, then 256, 128 and 64 of them.
        GifFormat::Apng => [1.0, 0.27, 0.21, 0.15],
    };
    let typed = s.gif_custom() != (None, None);
    let squeezes: &[_] = match s.gif_format {
        _ if typed => &TYPED_SQUEEZES,
        GifFormat::Gif => &GIF_SQUEEZES,
        _ => &SQUEEZES,
    };
    let attempts = squeezes.iter().map(|&(level, shrink, frames)| {
        let stages = make(Squeeze { level, shrink, frames })?;
        Ok(Attempt { stages, weight: levels[level] * shrink * shrink * frames })
    });
    Ok(Plan { attempts: attempts.collect::<Result<_, String>>()?, max_bytes: Some(kilobytes * 1024) })
}

/// How far the colors of a GIF may be off. Below 2 it hardly gets smaller, so
/// only the very top of the slider goes there.
pub(crate) fn loss(s: &Settings, level: usize) -> f32 {
    let picked = if s.gif_quality >= 100 { 0.0 } else { 1.5 + 0.17 * (100 - s.gif_quality) as f32 };
    (picked + [0.0, 2.0, 4.0, 10.0][level]).min(20.0)
}

/// What the layers go on, to move them around on it.
pub struct Backdrop {
    /// Seconds without the pause at the end, which is all that layers know.
    pub seconds: f64,
    pub pause: f64,
    pub fps: u32,
    /// Pixels of the picture in the finished file, and of the bars above and
    /// below it.
    pub size: (u32, u32),
    pub bars: [u32; 2],
}

impl Backdrop {
    /// The whole file.
    pub fn whole(&self) -> (u32, u32) {
        (self.size.0, self.size.1 + self.bars[0] + self.bars[1])
    }
}

/// The command for a loop without its layers, not larger than a window.
pub(crate) fn backdrop(src: &Source, s: &Settings, output: &Path, scratch: &Path) -> Result<(Stage, Backdrop), String> {
    const LARGE: f64 = 960.0;
    let film = Loop { layers: Vec::new(), pictures: Vec::new(), ..Loop::new(src, s, scratch)? };
    let shrink = (LARGE / f64::from(film.size.0.max(film.size.1))).min(1.0);
    let (args, graph) = film.graph(Squeeze { level: 0, shrink, frames: 1.0 })?;
    let args = args.add(["-filter_complex", &graph, "-c:v", "ffv1", "-pix_fmt", "bgra", "-an"]);
    let pause = s.gif_style.pause;
    let about = Backdrop { seconds: film.seconds, pause, fps: film.fps, size: film.size, bars: film.bar_heights(film.size) };
    Ok((args.write(output, film.seconds + pause), about))
}

/// `[0:v:0]`, or the group that holds the tiles of an iPhone photo.
fn stream(input: usize, info: &Info) -> String {
    info.tile_group.map_or(format!("[{input}:v:0]"), |group| format!("[{input}:g:{group}]"))
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("0x{r:02X}{g:02X}{b:02X}")
}

impl<'a> Loop<'a> {
    fn new(src: &'a Source<'a>, s: &'a Settings, scratch: &'a Path) -> Result<Self, String> {
        let takes = pieces(src).map(|piece| clip_of(piece, s)).collect::<Result<Vec<_>, _>>()?;
        let each: Vec<f64> = takes.iter().map(|t| t.seconds).collect();
        let (speed, blend) = (s.gif_speed.factor(), blend(&each, s));
        let length = each.iter().sum::<f64>() - blend * speed * (takes.len() - 1) as f64;
        if s.gif_direction == GifDirection::Seamless && length / speed < 1.0 {
            return Err("a seamless loop needs at least a second".into());
        }
        let first = &takes[0];
        let (w, h) = first.crop.map_or((first.src.info.width, first.src.info.height), |c| (c.w, c.h));
        let (w, h) = gif_output_dims(w, h, s);
        let size = if s.gif_format == GifFormat::Mp4 { (w / 2 * 2, h / 2 * 2) } else { (w.max(1), h.max(1)) };
        let layers: Vec<_> = src.canvas.layers.iter().filter(|layer| !layer.is_empty()).collect();
        let mut pictures = Vec::new();
        for layer in &layers {
            if let What::Picture { path, .. } = &layer.what {
                let info = probe(path).ok().filter(|info| info.width > 0 && info.height > 0);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let info = info.ok_or_else(|| format!("the picture {name} on it can't be read anymore"))?;
                pictures.push((layer.id, info));
            }
        }
        let captions = [&src.canvas.caption, &src.canvas.below].map(|text| {
            (!text.trim().is_empty()).then(|| Words {
                text: text.clone(),
                size: 0.13,
                color: [0; 3],
                edge: Edge::Off,
                ..Default::default()
            })
        });
        let letters = size;
        let bars = [0, 1].map(|n| {
            let text = captions[n].as_ref().and_then(|words| draw_text(words, size, scratch));
            text.map_or(0.0, |text| text.height as f64 / text.scale / f64::from(size.0) + 0.06)
        });
        let fps = loop_fps(first.src.info, s);
        let seconds = gif_output_duration(length, s);
        let mut film =
            Self { s, takes, scratch, layers, pictures, captions, fps, blend, length, seconds, size, bars, letters };
        if film.is_exact() {
            // An emote is 128 pixels high with its caption, not without it.
            let bar = film.bar_heights(size).iter().sum::<u32>();
            if bar * 2 > size.1 {
                return Err("that caption is too long for a loop of this size".into());
            }
            film.size.1 -= bar;
        }
        Ok(film)
    }

    /// Whether both sides were asked for.
    fn is_exact(&self) -> bool {
        matches!(self.s.gif_custom(), (Some(_), Some(_)))
    }

    fn mp4(&self) -> bool {
        self.s.gif_format == GifFormat::Mp4
    }

    /// In whole even pixels, so an MP4 keeps even sides.
    fn bar_heights(&self, (w, _): (u32, u32)) -> [u32; 2] {
        self.bars.map(|bar| (bar * f64::from(w) / 2.0).round() as u32 * 2)
    }

    /// Whether the frames can have clear parts before anything is done to them.
    fn is_transparent(&self, shaped: bool) -> bool {
        self.takes.iter().any(|t| t.src.info.may_be_transparent())
            || shaped && self.s.gif_fit == GifFit::Bars && !self.mp4()
    }

    /// The filters for one piece, up to the size and the frame rate they share.
    fn piece(&self, take: &Take, fps: u32, shaped: bool, mixed: bool) -> String {
        let (s, info) = (self.s, take.src.info);
        let mut chain: Vec<String> = Vec::new();
        if info.is_interlaced() {
            chain.push("bwdif".into());
        }
        chain.extend(take.crop.map(CropBox::filter));
        if info.is_hdr() {
            chain.push(TONEMAP.into());
        }
        chain.extend(s.gif_style.rotate.filter().map(Into::into));
        let mut time = Vec::new();
        if info.still {
            // One frame that repeats, 25 times a second.
            time.push(format!("settb=1/1000,loop=loop=-1:size=1,setpts=N*40,trim=duration={:.3}", take.seconds));
        }
        if s.gif_speed != GifSpeed::X1 {
            time.push(format!("setpts=PTS/{}", s.gif_speed.factor()));
        }
        // After the speed change, so 2x really halves the number of frames.
        time.push(format!("fps={fps}"));
        let mut scale: Vec<String> = if shaped { vec![self.fit()] } else { self.scale().into_iter().collect() };
        if mixed {
            scale.push(format!("setsar=1,format={}", if self.mp4() { "yuv420p" } else { "rgba" }));
        }
        // A photo is scaled once, not for every time that it repeats.
        chain.extend(if info.still { [scale, time].concat() } else { [time, scale].concat() });
        chain.join(",")
    }

    /// The size from the menu, for pictures that keep their shape. An MP4 needs
    /// even sides.
    fn scale(&self) -> Option<String> {
        let mp4 = self.mp4();
        match (self.s.gif_custom(), self.s.gif_size.max_height()) {
            ((None, None), Some(h)) if mp4 => {
                Some(format!(r"scale=-2:trunc(min({h}\,ih)/2)*2:flags=lanczos"))
            }
            ((None, None), Some(h)) => Some(format!(r"scale=-2:min({h}\,ih):flags=lanczos")),
            ((None, None), None) if mp4 => Some("scale=trunc(iw/2)*2:trunc(ih/2)*2".into()),
            ((None, None), None) => None,
            ((w, h), _) => {
                let side = |px: Option<u32>| match px {
                    Some(px) if mp4 => (px - px % 2).to_string(),
                    Some(px) => px.to_string(),
                    None => (if mp4 { "-2" } else { "-1" }).into(),
                };
                Some(format!("scale={}:{}:flags=lanczos", side(w), side(h)))
            }
        }
    }

    /// Exactly this size, for pictures that may have any shape.
    fn fit(&self) -> String {
        let (w, h) = self.size;
        let shape = |how: &str| format!("scale={w}:{h}:force_original_aspect_ratio={how}:flags=lanczos");
        match self.s.gif_fit {
            GifFit::Stretch => format!("scale={w}:{h}:flags=lanczos"),
            GifFit::Fill => format!("{},crop={w}:{h}", shape("increase")),
            GifFit::Bars if self.mp4() => format!("{},pad={w}:{h}:-1:-1", shape("decrease")),
            GifFit::Bars => format!("format=rgba,{},pad={w}:{h}:-1:-1:color=black@0", shape("decrease")),
        }
    }

    /// The pieces behind each other, or fading into each other.
    fn joined(&self, fps: u32, shaped: bool) -> String {
        let mixed = is_mixed(&self.takes);
        let shaped = shaped || mixed;
        let source = |i: usize, take: &Take| stream(i, take.src.info);
        if let [take] = self.takes.as_slice() {
            // With more than one input it has to be said which one this is.
            let plain = take.src.info.tile_group.is_none() && self.pictures.is_empty();
            let label = if plain && !self.has_frame() { String::new() } else { source(0, take) };
            return label + &self.piece(take, fps, shaped, mixed);
        }
        let n = self.takes.len();
        let speed = self.s.gif_speed.factor();
        let mut graph = String::new();
        for (i, take) in self.takes.iter().enumerate() {
            graph += &format!("{}{}", source(i, take), self.piece(take, fps, shaped, mixed));
            if self.blend > 0.0 {
                // A file can end a little sooner than it says, and a fade that
                // starts after that would swallow everything behind it.
                let seconds = take.seconds / speed;
                graph += &format!(",tpad=stop_mode=clone:stop_duration=1,trim=duration={seconds:.3},fps={fps}");
            }
            graph += &format!("[v{i}];");
        }
        if self.blend <= 0.0 {
            let order: String = (0..n).map(|i| format!("[v{i}]")).collect();
            return format!("{graph}{order}concat=n={n}:v=1:a=0");
        }
        let (mut at, mut last) = (0.0, "[v0]".to_owned());
        for i in 1..n {
            at += self.takes[i - 1].seconds / speed - self.blend;
            graph += &format!("{last}[v{i}]xfade=transition=fade:duration={:.3}:offset={at:.3}", self.blend);
            last = format!("[x{i}]");
            if i + 1 < n {
                graph += &format!("{last};");
            }
        }
        graph
    }

    /// Whether pictures of a border and round corners come in as inputs.
    fn has_frame(&self) -> bool {
        let style = &self.s.gif_style;
        style.border > 0.0 || style.corners > 0.0 && !self.mp4()
    }

    /// Nothing on it and nothing done to it.
    fn is_plain(&self) -> bool {
        self.layers.is_empty() && self.captions == [None, None] && self.s.gif_style == GifStyle::default()
    }

    /// The colors, and what becomes see-through.
    fn colors(&self, (w, _): (u32, u32), transparent: bool) -> Result<String, String> {
        let style = &self.s.gif_style;
        let mut chain = style.grade.filters(f64::from(w))?;
        let clear = style.clear && !self.mp4();
        if chain.is_empty() && !clear {
            return Ok(String::new());
        }
        chain.push("format=rgba".into());
        if clear {
            // Half clear pixels are fine everywhere except in a GIF.
            let soft = if self.s.gif_format == GifFormat::Gif { 0.0 } else { 0.06 };
            let reach = 0.01 + style.clear_reach.clamp(0.0, 1.0) * 0.5;
            chain.push(format!("colorkey={}:{reach:.3}:{soft}", hex(style.clear_color)));
        }
        let chain = chain.join(",");
        Ok(format!(",{}", if transparent { keep_clear(&chain, clear) } else { chain }))
    }

    /// One layer on top of what is there. `input` is the next free one.
    fn layer(&self, n: usize, layer: &Layer, (w, h): (u32, u32), input: usize) -> Result<String, String> {
        let (w, h) = (f64::from(w), f64::from(h));
        let when = match layer.to {
            None if layer.from <= 0.0 => String::new(),
            None => format!(":enable='gte(t,{:.3})'", layer.from),
            Some(to) => format!(":enable='gte(t,{:.3})*lt(t,{to:.3})'", layer.from),
        };
        let see = match layer.opacity {
            1.0.. => String::new(),
            part => format!(",colorchannelmixer=aa={:.3}", part.max(0.0)),
        };
        let turned = if layer.turn == 0.0 { String::new() } else {
            let angle = layer.turn.to_radians();
            format!(",rotate={angle:.5}:ow=rotw({angle:.5}):oh=roth({angle:.5}):c=none")
        };
        let center = format!("x={:.2}-w/2:y={:.2}-h/2:format=auto", layer.x * w, layer.y * h);
        Ok(match &layer.what {
            What::Text(words) => {
                let size = (f64::from(self.size.0), f64::from(self.size.1));
                let script = Script {
                    words,
                    surface: size,
                    picture: size,
                    at: (layer.x * size.0, layer.y * size.1),
                    turn: layer.turn,
                    opacity: layer.opacity,
                    time: (layer.from, layer.to),
                };
                let draw = script.write(self.scratch, &format!("text{n}.ass")).map_err(|e| e.to_string())?;
                format!(",{draw}")
            }
            What::Picture { width, .. } => {
                let info = self.pictures.iter().find(|(id, _)| *id == layer.id).map(|(_, info)| info);
                let info = info.ok_or("a picture on it is missing")?;
                let across = (width * w).max(1.0);
                let down = (across * f64::from(info.height) / f64::from(info.width)).max(1.0);
                // A moving one starts when it appears, and ends with the loop.
                let (start, end) = if info.still {
                    (String::new(), "")
                } else {
                    (format!(",setpts=PTS-STARTPTS+{:.3}/TB", layer.from), ":shortest=1")
                };
                format!(
                    "[l{n}];{}format=rgba,scale={across:.0}:{down:.0}:flags=lanczos{turned}{see}{start}[p{n}];\
                     [l{n}][p{n}]overlay={center}{end}{when}",
                    stream(input, info)
                )
            }
            What::Cover { how: Cover::Solid, width, height, color, .. } => {
                let (across, down) = ((width * w).max(1.0), (height * h).max(1.0));
                format!(
                    "[l{n}];color=c={}:s={across:.0}x{down:.0}:r=25:d=0.04,format=rgba{turned}{see}[p{n}];\
                     [l{n}][p{n}]overlay={center}{when}",
                    hex(*color)
                )
            }
            What::Cover { how, width, height, strength, .. } => {
                // Kept inside the picture: there is nothing to blur outside it.
                let span = |middle: f64, part: f64, all: f64| {
                    let from = ((middle - part / 2.0) * all).round().clamp(0.0, all - 2.0);
                    let to = ((middle + part / 2.0) * all).round().clamp(from + 2.0, all);
                    (from, to - from)
                };
                let ((x, across), (y, down)) = (span(layer.x, *width, w), span(layer.y, *height, h));
                let filter = if *how == Cover::Blur {
                    format!("gblur=sigma={:.2}", (across.min(down) * (0.03 + 0.2 * strength)).max(1.0))
                } else {
                    let block = (across.max(down) * (0.04 + 0.2 * strength)).round().max(2.0);
                    format!("pixelize=w={block}:h={block}")
                };
                format!(
                    ",split[l{n}][m{n}];[m{n}]crop={across}:{down}:{x}:{y},{filter}[p{n}];\
                     [l{n}][p{n}]overlay=x={x}:y={y}:format=auto{when}"
                )
            }
        })
    }

    fn rate(&self, squeeze: Squeeze) -> u32 {
        match squeeze.frames {
            part if part < 1.0 => ((f64::from(self.fps) * part).round() as u32).max(5),
            _ => self.fps,
        }
    }

    fn side(&self, side: u32, squeeze: Squeeze) -> u32 {
        match squeeze.shrink {
            part if part < 1.0 => ((f64::from(side) * part / 2.0) as u32 * 2).max(2),
            _ => side,
        }
    }

    /// The inputs, and the filters that turn them into the finished pictures.
    fn graph(&self, squeeze: Squeeze) -> Result<(Args, String), String> {
        let (s, style, mp4) = (self.s, &self.s.gif_style, self.mp4());
        let fps = self.rate(squeeze);
        let shaped = self.is_exact();
        let mut args = Args::inputs(&self.takes);
        let mut graph = self.joined(fps, shaped);
        if squeeze.shrink < 1.0 {
            let f = squeeze.shrink;
            graph += &format!(",scale=trunc(iw*{f}/2)*2:trunc(ih*{f}/2)*2:flags=lanczos");
        }
        let plain = self.is_plain();
        let side = |side: u32| self.side(side, squeeze);
        let (w, h) = (side(self.size.0), side(self.size.1));
        if !plain {
            // From here on the exact size matters.
            graph += &format!(",scale={w}:{h},setsar=1,format=rgba");
            graph += &self.colors((w, h), self.is_transparent(shaped || is_mixed(&self.takes)))?;
        }
        if s.gif_direction == GifDirection::Seamless {
            // It starts `fade` seconds in, and that skipped piece comes back at the
            // end as what the last frames fade into. The spare tenth is for files
            // that end a little sooner than they say.
            let once = self.length / s.gif_speed.factor();
            let fade = seam(once);
            graph += &format!(
                ",split[l0][l1];[l0]trim=start={fade:.3},setpts=PTS-STARTPTS[l2];\
                 [l1]trim=end={fade:.3},setpts=PTS-STARTPTS[l3];\
                 [l2][l3]xfade=transition=fade:duration={fade:.3}:offset={:.3}",
                self.seconds - fade
            );
        }
        // A GIF leaves out what doesn't move by itself.
        let dedupe = s.gif_dedupe && s.gif_format != GifFormat::Gif;
        if dedupe && plain {
            // After fps, which would put the dropped frames right back.
            graph += ",mpdecimate";
        }
        // These hold the whole clip in memory, so they go after it got smaller.
        match s.gif_direction {
            GifDirection::Forward | GifDirection::Seamless => {}
            GifDirection::Reverse => graph += ",reverse",
            GifDirection::Boomerang => graph += ",split[f][b];[b]reverse[r];[f][r]concat=n=2:v=1",
        }
        let mut input = self.takes.len();
        for (n, layer) in self.layers.iter().enumerate() {
            // The seam above uses l0 to l3.
            graph += &self.layer(n + 10, layer, (w, h), input)?;
            if let What::Picture { path, .. } = &layer.what {
                let moves = self.pictures.iter().any(|(id, info)| *id == layer.id && !info.still);
                args = if moves { args.add(["-stream_loop", "-1"]) } else { args };
                args = args.and_input(path, None);
                input += 1;
            }
        }
        let fade = |seconds: f64| seconds.clamp(0.0, self.seconds / 2.0);
        if style.fade_in > 0.0 {
            graph += &format!(",fade=t=in:st=0:d={:.3}", fade(style.fade_in));
        }
        if style.fade_out > 0.0 {
            let seconds = fade(style.fade_out);
            // Black has to be a frame of its own, not come right after the last.
            let start = (self.seconds - seconds - 1.0 / f64::from(fps)).max(0.0);
            graph += &format!(",fade=t=out:st={start:.3}:d={seconds:.3}");
        }
        if self.has_frame() {
            let short = f64::from(w.min(h));
            let radius = if mp4 { 0.0 } else { style.corners.clamp(0.0, 1.0) * short / 2.0 };
            let border = (style.border.clamp(0.0, 1.0) * short * 0.1).ceil();
            let (mask, ring) = frame_files(self.scratch, (w, h), radius, border, style.border_color)
                .map_err(|e| e.to_string())?;
            args = args.and_input(&ring, None);
            graph += &format!("[f0];[f0][{input}:v:0]overlay=format=auto");
            if radius > 0.0 {
                args = args.and_input(&mask, None);
                graph += &format!(
                    ",format=rgba,split[f1][f2];[f2]alphaextract[f3];[f3][{}:v:0]blend=all_mode=multiply[f4];\
                     [f1][f4]alphamerge",
                    input + 1
                );
            }
        }
        if self.captions != [None, None] {
            let [above, below] = self.bar_heights((w, h));
            graph += &format!(",pad={w}:{}:0:{above}:color=white", h + above + below);
        }
        let bars = self.bar_heights(self.size).map(f64::from);
        let (across, down) = (f64::from(self.size.0), f64::from(self.size.1));
        let middles = [bars[0] / 2.0, bars[0] + down + bars[1] / 2.0];
        for (n, words) in self.captions.iter().enumerate() {
            let Some(words) = words else { continue };
            // Lines have room for letters above and below, so the ink is a bit low.
            let offset = draw_text(words, self.letters, self.scratch).map_or(0.0, |text| text.offset.1);
            let script = Script {
                words,
                surface: (across, down + bars[0] + bars[1]),
                picture: (f64::from(self.letters.0), f64::from(self.letters.1)),
                at: (across / 2.0, middles[n] - offset),
                turn: 0.0,
                opacity: 1.0,
                time: (0.0, None),
            };
            let draw = script.write(self.scratch, &format!("caption{n}.ass")).map_err(|e| e.to_string())?;
            graph += &format!(",{draw}");
        }
        if dedupe && !plain {
            // Not sooner: a layer can move while the picture under it is still.
            graph += ",mpdecimate";
        }
        if style.pause > 0.0 {
            graph += &format!(",tpad=stop_mode=clone:stop_duration={:.3}", style.pause);
        }
        Ok((args, graph))
    }

    fn stages(&self, output: &Path, squeeze: Squeeze) -> Result<Vec<Stage>, String> {
        let s = self.s;
        let (args, mut graph) = self.graph(squeeze)?;
        let level = squeeze.level;
        let seconds = self.seconds + s.gif_style.pause;
        let plays = s.gif_style.plays.times();
        if s.gif_format == GifFormat::Gif {
            let side = |side: u32| self.side(side, squeeze);
            let (w, h) = (side(self.size.0), side(self.size.1));
            let size = (w, h + self.bar_heights((w, h)).iter().sum::<u32>());
            // It has to know the size of what comes in, to the pixel.
            graph += &format!(",scale={}:{},format=rgba", size.0, size.1);
            let target = gifenc::Target {
                path: output.to_owned(),
                size,
                fps: self.rate(squeeze),
                loss: loss(s, level),
                colors: s.gif_colors.count(),
                mix: s.gif_dither != GifDither::Off,
                plays,
            };
            return Ok(vec![args.add(["-filter_complex", &graph]).write_gif(target, seconds)]);
        }
        if s.gif_format == GifFormat::Apng && level > 0 {
            // "diff" suits a video, but it forgets the colors of what appears
            // once and then stays: a photo, a sticker.
            let steady = !self.is_plain() || self.takes.len() > 1 || self.takes[0].src.info.still;
            graph += &format!(
                ",split[s0][s1];[s0]palettegen=max_colors={}:stats_mode={}[p];\
                 [s1][p]paletteuse=dither={}:diff_mode=rectangle",
                [256, 256, 128, 64][level],
                if steady { "full" } else { "diff" },
                if s.gif_dither == GifDither::Off { "none" } else { "bayer:bayer_scale=5" }
            );
        }
        let args = args.add(["-filter_complex", &graph]);
        // At 85, where the slider starts, these are 75 and 23.
        let quality = s.gif_quality.saturating_sub(10 + 15 * level as u32).max(5).to_string();
        let crf = (40 + 4 * level as u32 - s.gif_quality.min(100) / 5).min(45).to_string();
        let times = plays.unwrap_or(0).to_string();
        // Clear parts make the highest level four times slower for 1% less.
        let effort = if self.is_plain() { "6" } else { "4" };
        let args = match s.gif_format {
            GifFormat::Webp => args.add([
                "-c:v", "libwebp", "-quality", &quality, "-compression_level", effort, "-loop", &times, "-an",
                "-pix_fmt", "yuva420p",
            ]),
            GifFormat::Mp4 => args.add([
                "-c:v", "libx264", "-preset", "veryfast", "-crf", &crf, "-pix_fmt", "yuv420p", "-an",
            ]),
            // The best settings take three times as long for a tenth less.
            GifFormat::Apng => args.add([
                "-f", "apng", "-pred", if level > 0 { "none" } else { "paeth" }, "-compression_level",
                if level > 0 { "9" } else { "3" }, "-plays", &times, "-an",
            ]),
            GifFormat::Gif | GifFormat::Frames => args.add(["-f", "image2", "-c:v", "png", "-fps_mode", "passthrough"]),
        };
        if s.gif_format == GifFormat::Frames {
            // ffmpeg fills in the number, and reads every % as one.
            let folder = output.to_string_lossy().replace('%', "%%");
            return Ok(vec![args.write(&Path::new(&folder).join("frame_%04d.png"), seconds)]);
        }
        Ok(vec![args.write(output, seconds)])
    }
}
