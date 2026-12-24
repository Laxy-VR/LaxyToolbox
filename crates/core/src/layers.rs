//! What people put on a loop, a picture or a video: text, pictures, and covers
//! that hide something. Places and sizes are parts of the picture, so they hold at
//! every size.

use crate::media::{Info, probe};
use crate::options::{Cover, Edge};
use crate::plan::{Args, filter_path};
use crate::tools;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Red, green, blue.
pub type Color = [u8; 3];

/// Everything that is on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Canvas {
    /// From the back to the front.
    pub layers: Vec<Layer>,
    /// In a white bar above the picture, and in one below it.
    pub caption: String,
    pub below: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// Stays the same when the order changes.
    pub id: u32,
    pub what: What,
    /// Where its middle is: 0.5, 0.5 is the center of the picture.
    pub x: f64,
    pub y: f64,
    /// Degrees, clockwise.
    pub turn: f64,
    pub opacity: f64,
    /// When it shows, in seconds of the finished loop, or of the video as it was.
    /// No end is until the end.
    pub from: f64,
    pub to: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum What {
    Text(Words),
    /// A still or moving picture. The height follows from its shape.
    Picture { path: PathBuf, width: f64 },
    Cover { how: Cover, width: f64, height: f64, strength: f64, color: Color },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Words {
    pub text: String,
    pub font: String,
    /// Height of a line, next to the shorter side of the picture.
    pub size: f64,
    pub color: Color,
    pub bold: bool,
    pub edge: Edge,
    pub edge_color: Color,
    /// How thick the edge is, next to the height of a line.
    pub edge_size: f64,
}

/// The font that comes with the app.
pub const FONT: &str = "Anton";

impl Default for Words {
    fn default() -> Self {
        Self {
            text: String::new(),
            font: FONT.into(),
            size: 0.145,
            color: [255; 3],
            bold: false,
            edge: Edge::Outline,
            edge_color: [0; 3],
            edge_size: 0.067,
        }
    }
}

impl Layer {
    pub fn new(id: u32, what: What, x: f64, y: f64) -> Self {
        Self { id, what, x, y, turn: 0.0, opacity: 1.0, from: 0.0, to: None }
    }

    /// Whether there is anything to see of it.
    pub fn is_empty(&self) -> bool {
        matches!(&self.what, What::Text(words) if words.text.trim().is_empty())
    }

    /// Whether it only blurs what is there, straight and fully, and so has no
    /// colors of its own.
    pub fn blurs(&self) -> bool {
        matches!(&self.what, What::Cover { how, .. } if *how != Cover::Solid)
    }

    pub fn shows_at(&self, seconds: f64) -> bool {
        seconds >= self.from && self.to.is_none_or(|to| seconds < to)
    }
}

fn ass_color([r, g, b]: Color) -> String {
    format!("&H00{b:02X}{g:02X}{r:02X}")
}

fn ass_time(seconds: f64) -> String {
    let cs = (seconds.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

/// A text for libass, which breaks long lines and finds a font for letters
/// that ours doesn't have.
pub(crate) struct Script<'a> {
    pub words: &'a Words,
    /// The whole surface, and the size of the picture on it.
    pub surface: (f64, f64),
    pub picture: (f64, f64),
    /// Where the middle of the text goes, on the surface.
    pub at: (f64, f64),
    pub turn: f64,
    pub opacity: f64,
    pub time: (f64, Option<f64>),
}

impl Script<'_> {
    /// Write it to `folder` and give the filter that draws it.
    pub fn write(&self, folder: &Path) -> std::io::Result<String> {
        let Self { words, surface: (w, h), picture, at: (x, y), .. } = *self;
        let size = picture.0.min(picture.1) * words.size;
        // Lines break a little before the sides of the picture.
        let margin = (w - picture.0 * 0.94) / 2.0;
        let (style, thick) = match words.edge {
            Edge::Outline => (1, words.edge_size * size),
            Edge::Box => (3, words.edge_size * size),
            Edge::Off => (1, 0.0),
        };
        // Braces are commands and \N is a line break. An invisible joiner after
        // each backslash keeps it a backslash.
        let text = words.text.trim().replace('\\', "\\\u{2060}").replace('{', r"\{").replace('}', r"\}");
        let text = text.replace("\r\n", "\n").replace('\n', r"\N");
        let (from, to) = (ass_time(self.time.0), ass_time(self.time.1.unwrap_or(35_999.0)));
        let file = format!(
            "[Script Info]\nScriptType: v4.00+\nPlayResX: {w:.0}\nPlayResY: {h:.0}\nWrapStyle: 0\n\
             ScaledBorderAndShadow: yes\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, \
             OutlineColour, Bold, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
             Style: text,{font},{size:.2},{ink},{edge},{bold},{style},{thick:.2},0,5,{margin:.0},{margin:.0},0,1\n\n\
             [Events]\nFormat: Layer, Start, End, Style, Text\n\
             Dialogue: 0,{from},{to},text,{{\\pos({x:.2},{y:.2})\\frz{turn:.2}\\alpha&H{clear:02X}&}}{text}\n",
            font = words.font.replace([',', '\n'], " "),
            ink = ass_color(words.color),
            edge = ass_color(words.edge_color),
            bold = if words.bold { -1 } else { 0 },
            turn = -self.turn,
            clear = ((1.0 - self.opacity.clamp(0.0, 1.0)) * 255.0).round() as u8,
        );
        // One folder can hold those of many files and moments.
        let mut hash = DefaultHasher::new();
        file.hash(&mut hash);
        let (list, font) = (folder.join(format!("{:x}.ass", hash.finish())), folder.join("Anton-Regular.ttf"));
        std::fs::write(&list, file)?;
        if !font.exists() {
            std::fs::write(font, include_bytes!("../../../assets/Anton-Regular.ttf"))?;
        }
        Ok(format!("subtitles=filename={}:fontsdir={}", filter_path(&list), filter_path(folder)))
    }
}

/// A text as it will look, cut out along its edges.
pub struct TextPicture {
    pub width: usize,
    pub height: usize,
    /// RGBA, with the colors already multiplied by how opaque they are.
    pub rgba: Vec<u8>,
    /// Pixels here for one pixel of the picture it is made for.
    pub scale: f64,
    /// From the point that a layer is placed by to the middle of this, in
    /// pixels of the picture it is made for.
    pub offset: (f64, f64),
}

/// Draw `words` for a picture of this size, with the filter that also puts them
/// on the loop. `folder` is for what that reads. None when nothing is visible.
pub fn draw_text(words: &Words, (w, h): (u32, u32), folder: &Path) -> Option<TextPicture> {
    let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
    // Twice the picture, so a text that sticks out is still whole.
    let surface = (w * 2.0, h * 2.0);
    let scale = 900.0 / w.max(h);
    let (across, down) = ((surface.0 * scale) as usize / 2 * 2, (surface.1 * scale) as usize / 2 * 2);
    let script = Script {
        words, surface, picture: (w, h), at: (w, h), turn: 0.0, opacity: 1.0, time: (0.0, None),
    };
    let draw = script.write(folder).ok()?;
    let mut cmd = tools::command(tools::path("ffmpeg"));
    let blank = format!("color=c=black@0:s={across}x{down}:r=25:d=0.04,format=rgba,{draw}:alpha=1");
    cmd.args(["-v", "error", "-f", "lavfi", "-i", &blank, "-frames:v", "1"]);
    cmd.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
    let raw = tools::output(&mut cmd, Duration::from_secs(20)).ok()?.stdout;
    let rows: Vec<_> = raw.as_chunks::<4>().0.chunks_exact(across).collect();
    let seen = |pixel: &[u8; 4]| pixel[3] > 0;
    let top = rows.iter().position(|row| row.iter().any(seen))?;
    let bottom = rows.iter().rposition(|row| row.iter().any(seen))? + 1;
    let inside = &rows[top..bottom];
    let left = inside.iter().filter_map(|row| row.iter().position(seen)).min()?;
    let right = inside.iter().filter_map(|row| row.iter().rposition(seen)).max()? + 1;
    let middle = |a: usize, b: usize, all: usize| ((a + b) as f64 - all as f64) / 2.0 / scale;
    Some(TextPicture {
        width: right - left,
        height: bottom - top,
        rgba: inside.iter().flat_map(|row| row[left..right].as_flattened()).copied().collect(),
        scale,
        offset: (middle(left, right, across), middle(top, bottom, down)),
    })
}

/// What layers are put on.
pub(crate) struct Surface<'a> {
    pub size: (u32, u32),
    /// The size that the letters are made for: a smaller try keeps its lines.
    pub letters: (u32, u32),
    /// Where the clock of the layers is when this begins. None is a picture, where
    /// all of them show.
    pub start: Option<f64>,
    /// The pixels that ffmpeg mixes them in. "auto" keeps clear parts clear.
    pub pixels: &'static str,
    pub scratch: &'a Path,
}

/// Layers, and what is known about the pictures among them.
#[derive(Clone, Default)]
pub(crate) struct Painting<'a> {
    layers: Vec<&'a Layer>,
    /// By the id of the layer.
    pictures: Vec<(u32, Info)>,
}

impl<'a> Painting<'a> {
    pub fn new(canvas: &'a Canvas) -> Result<Self, String> {
        let layers: Vec<_> = canvas.layers.iter().filter(|layer| !layer.is_empty()).collect();
        let mut pictures = Vec::new();
        for layer in &layers {
            if let What::Picture { path, .. } = &layer.what {
                let info = probe(path).ok().filter(|info| info.width > 0 && info.height > 0);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let info = info.ok_or_else(|| format!("the picture {name} on it can't be read anymore"))?;
                pictures.push((layer.id, info));
            }
        }
        Ok(Self { layers, pictures })
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// How many inputs it needs.
    pub fn pictures(&self) -> usize {
        self.pictures.len()
    }

    /// Whether anything but the picture itself shows.
    pub fn has_colors(&self) -> bool {
        self.layers.iter().any(|layer| !layer.blurs())
    }

    pub fn inputs(&self, mut args: Args) -> Args {
        for layer in &self.layers {
            if let What::Picture { path, .. } = &layer.what {
                let moves = self.pictures.iter().any(|(id, info)| *id == layer.id && !info.still);
                args = if moves { args.add(["-stream_loop", "-1"]) } else { args };
                args = args.and_input(path, None);
            }
        }
        args
    }

    /// The filters that put them on what comes before. `input` is the first of the
    /// inputs, and `tag` makes the names in the graph its own.
    pub fn filters(&self, on: &Surface, mut input: usize, tag: &str) -> Result<String, String> {
        let mut graph = String::new();
        for (n, layer) in self.layers.iter().enumerate() {
            graph += &self.layer(on, layer, input, &format!("{tag}{n}"))?;
            input += usize::from(matches!(layer.what, What::Picture { .. }));
        }
        Ok(graph)
    }

    fn layer(&self, on: &Surface, layer: &Layer, input: usize, n: &str) -> Result<String, String> {
        let (w, h) = (f64::from(on.size.0), f64::from(on.size.1));
        let start = on.start.unwrap_or(0.0);
        let (from, to) = (layer.from - start, layer.to.map(|to| to - start));
        let when = match to {
            _ if on.start.is_none() => String::new(),
            None if from <= 0.0 => String::new(),
            None => format!(":enable='gte(t,{from:.3})'"),
            Some(to) => format!(":enable='gte(t,{from:.3})*lt(t,{to:.3})'"),
        };
        let see = match layer.opacity {
            1.0.. => String::new(),
            part => format!(",colorchannelmixer=aa={:.3}", part.max(0.0)),
        };
        let turned = if layer.turn == 0.0 { String::new() } else {
            let angle = layer.turn.to_radians();
            format!(",rotate={angle:.5}:ow=rotw({angle:.5}):oh=roth({angle:.5}):c=none")
        };
        let mix = format!("format={}", on.pixels);
        let center = format!("x={:.2}-w/2:y={:.2}-h/2:{mix}", layer.x * w, layer.y * h);
        Ok(match &layer.what {
            What::Text(words) => {
                let size = (f64::from(on.letters.0), f64::from(on.letters.1));
                let script = Script {
                    words,
                    surface: size,
                    picture: size,
                    at: (layer.x * size.0, layer.y * size.1),
                    turn: layer.turn,
                    opacity: layer.opacity,
                    time: if on.start.is_none() { (0.0, None) } else { (from, to) },
                };
                let draw = script.write(on.scratch).map_err(|e| e.to_string())?;
                format!(",{draw}{}", if on.pixels == "auto" { ":alpha=1" } else { "" })
            }
            What::Picture { width, .. } => {
                let info = self.pictures.iter().find(|(id, _)| *id == layer.id).map(|(_, info)| info);
                let info = info.ok_or("a picture on it is missing")?;
                let across = (width * w).max(1.0);
                let down = (across * f64::from(info.height) / f64::from(info.width)).max(1.0);
                // A moving one starts when it appears, and ends with what it is on.
                let (begin, end) = if info.still || on.start.is_none() {
                    (String::new(), "")
                } else {
                    // Rounds that are over by now don't have to be played first.
                    let begin = if from < 0.0 { from % info.duration.max(0.1) } else { from };
                    (format!(",setpts=PTS-STARTPTS+{begin:.3}/TB"), ":shortest=1")
                };
                format!(
                    "[l{n}];{}format=rgba,scale={across:.0}:{down:.0}:flags=lanczos{turned}{see}{begin}[p{n}];\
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
                     [l{n}][p{n}]overlay=x={x}:y={y}:{mix}{when}"
                )
            }
        })
    }
}

/// `[0:v:0]`, or the group that holds the tiles of an iPhone photo.
pub(crate) fn stream(input: usize, info: &Info) -> String {
    info.tile_group.map_or(format!("[{input}:v:0]"), |group| format!("[{input}:g:{group}]"))
}

pub(crate) fn hex([r, g, b]: Color) -> String {
    format!("0x{r:02X}{g:02X}{b:02X}")
}

/// Files with the shape of a frame of this size: how opaque each pixel is with
/// round corners, and the border itself.
pub(crate) fn frame_files(
    folder: &Path,
    (w, h): (u32, u32),
    radius: f64,
    border: f64,
    color: Color,
) -> std::io::Result<(PathBuf, PathBuf)> {
    let mask_file = folder.join(format!("corners_{w}x{h}.pgm"));
    let ring_file = folder.join(format!("border_{w}x{h}.pam"));
    if ring_file.exists() {
        // From an earlier try at the same size, with another quality.
        return Ok((mask_file, ring_file));
    }
    // How far a pixel is outside a rounded box that starts `inset` from the sides.
    let outside = |x: u32, y: u32, inset: f64| {
        let radius = (radius - inset).max(0.0);
        let side = |at: u32, all: u32| {
            (f64::from(at) + 0.5 - f64::from(all) / 2.0).abs() - (f64::from(all) / 2.0 - inset - radius)
        };
        let (dx, dy) = (side(x, w), side(y, h));
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
    };
    let cover = |distance: f64| (0.5 - distance).clamp(0.0, 1.0);
    let (mut mask, mut ring) = (Vec::new(), Vec::new());
    for y in 0..h {
        for x in 0..w {
            mask.push((cover(outside(x, y, 0.0)) * 255.0).round() as u8);
            let inner = if border > 0.0 { cover(outside(x, y, border)) } else { 1.0 };
            ring.extend(color);
            ring.push(((1.0 - inner) * 255.0).round() as u8);
        }
    }
    let write = |file: &Path, head: String, pixels: Vec<u8>| std::fs::write(file, [head.into_bytes(), pixels].concat());
    write(&mask_file, format!("P5\n{w} {h}\n255\n"), mask)?;
    let head = format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n");
    write(&ring_file, head, ring)?;
    Ok((mask_file, ring_file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Scratch;

    #[test]
    fn a_frame_is_round_outside_and_open_inside() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let (mask, ring) = frame_files(&dir.0, (40, 20), 8.0, 3.0, [1, 2, 3]).unwrap();
        let (mask, ring) = (std::fs::read(mask).unwrap(), std::fs::read(ring).unwrap());
        let mask = &mask[mask.len() - 800..];
        let ring = &ring[ring.len() - 3200..];
        let (corner, side, middle) = (0, 20, 10 * 40 + 20);
        assert_eq!((mask[corner], mask[side], mask[middle]), (0, 255, 255));
        assert_eq!((ring[side * 4 + 3], ring[middle * 4 + 3]), (255, 0));
        assert_eq!(ring[middle * 4..middle * 4 + 3], [1, 2, 3]);
    }

    #[test]
    fn text_can_say_anything_and_stays_text() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let words = Words { text: " {\\b1}a\nb\\N ".into(), font: "Odd, Font".into(), ..Default::default() };
        let script = Script {
            words: &words, surface: (100.0, 50.0), picture: (100.0, 50.0), at: (10.0, 20.0),
            turn: 90.0, opacity: 0.5, time: (1.5, Some(62.25)),
        };
        script.write(&dir.0).unwrap();
        let mut files = std::fs::read_dir(&dir.0).unwrap().map(|file| file.unwrap().path());
        let file = std::fs::read_to_string(files.find(|file| file.extension().unwrap() == "ass").unwrap()).unwrap();
        assert!(file.contains("Style: text,Odd  Font,7.25,"), "{file}");
        let line = "Dialogue: 0,0:00:01.50,0:01:02.25,text,{\\pos(10.00,20.00)\\frz-90.00\\alpha&H80&}";
        assert!(file.contains(line), "{file}");
        assert!(file.trim_end().ends_with("}\\{\\\u{2060}b1\\}a\\Nb\\\u{2060}N"), "{file}");
    }
}
