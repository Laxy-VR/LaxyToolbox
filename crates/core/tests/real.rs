//! Real conversions with the real tools, checked by reading the results back.
//! Skipped when ffmpeg isn't on PATH.

use laxy_core::convert::{Done, backdrop, convert};
use laxy_core::layers::{Canvas, Layer, What, Words, draw_text};
use laxy_core::media::{Info, probe};
use laxy_core::options::*;
use laxy_core::plan::{CropBox, Source, outputs};
use laxy_core::run::Failure;
use laxy_core::grade::Grade;
use laxy_core::settings::{GifStyle, Settings};
use laxy_core::tools::{self, Scratch};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

static EMPTY: Canvas = Canvas { layers: Vec::new(), caption: String::new(), below: String::new() };

fn make(folder: &Path, name: &str, args: &str) -> PathBuf {
    let file = folder.join(name);
    let mut cmd = tools::command(tools::path("ffmpeg"));
    let status = cmd.args(["-v", "error", "-y"]).args(args.split_whitespace()).arg(&file).status();
    assert!(status.unwrap().success(), "{name}");
    file
}

const PICTURE: &str = "-f lavfi -i testsrc2=s=640x360:r=30:d=4";
const SOUND: &str = "-f lavfi -i sine=440:d=4";

fn run(path: &Path, folder: &Path, s: &Settings, crop: Option<CropBox>) -> (Done, Vec<Info>) {
    run_joined(&[path], folder, s, crop)
}

/// Every part that the settings keep of these files, one after another.
fn run_joined(paths: &[&Path], folder: &Path, s: &Settings, crop: Option<CropBox>) -> (Done, Vec<Info>) {
    let infos: Vec<_> = paths.iter().map(|path| probe(path).unwrap()).collect();
    let mut pieces = Vec::new();
    for (path, info) in paths.iter().zip(&infos) {
        let base = |trim, clip| Source {
            path, info, trim, clip, crop,
            canvas: &s.cut.canvas,
            joined: Vec::new(),
        };
        let parts = s.cut.parts().unwrap();
        if s.tool == Tool::Gif {
            pieces.extend(s.cut.clips().unwrap().into_iter().map(|clip| base(None, clip)));
        } else if parts.is_empty() {
            pieces.push(base(None, (0.0, 0.0)));
        } else {
            pieces.extend(parts.into_iter().map(|part| base(Some(part), (0.0, 0.0))));
        }
    }
    let mut src = pieces.remove(0);
    src.joined = pieces;
    let files = outputs(&src, s, Some(folder));
    let mut last = 0.0;
    let done = convert(&src, s, &files, &AtomicBool::new(false), |at, _| last = at);
    let done = done.unwrap_or_else(|e| panic!("{files:?}: {e:?}"));
    let hidden = std::fs::read_dir(folder).unwrap().flatten();
    assert!(!hidden.into_iter().any(|f| f.file_name().to_string_lossy().starts_with(".laxy")));
    (done, files.iter().map(|f| probe(f).unwrap()).collect())
}

/// Whether to skip.
fn missing() -> bool {
    tools::command(tools::path("ffmpeg")).arg("-version").output().is_err()
}

#[test]
fn compress() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let clip = make(&dir.0, "it's 50% [ü].mp4", &format!("{PICTURE} {SOUND} -pix_fmt yuv420p"));
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let base = Settings { preset: Preset::Ultrafast, ..Default::default() };

    for codec in [Codec::H265, Codec::H264, Codec::Av1] {
        let (done, info) = run(&clip, &out, &Settings { codec, ..base.clone() }, None);
        assert!(done.size > 0 && (info[0].duration - 4.0).abs() < 0.2, "{codec:?}");
        assert_eq!((info[0].width, info[0].height, info[0].audio_tracks), (640, 360, 1));
    }

    let crop = CropBox { w: 320, h: 200, x: 10, y: 20 };
    let mut s = Settings { rotate: Rotate::Right, speed: Speed::X2, ..base.clone() };
    (s.cut.trim_start, s.cut.trim_end) = ("1".into(), "3".into());
    let (_, info) = run(&clip, &out, &s, Some(crop));
    assert_eq!((info[0].width, info[0].height), (200, 320));
    assert!((info[0].duration - 1.0).abs() < 0.2, "{}", info[0].duration);

    let s = Settings { goal: Goal::Target, size: "0.2".into(), ..base.clone() };
    let (done, _) = run(&clip, &out, &s, None);
    assert!(done.size <= 210_000 && !done.over_limit, "{done:?}");

    let s = Settings { goal: Goal::Split, size: "0.2".into(), parts: Parts::P2, ..base.clone() };
    let (done, info) = run(&clip, &out, &s, None);
    assert!(info.len() == 2 && !done.over_limit, "{done:?}");
    assert!(info.iter().all(|i| (i.duration - 2.0).abs() < 0.2));

    let mut s = Settings { cut_only: true, ..base };
    s.cut.trim_end = "2".into();
    let (_, info) = run(&clip, &out, &s, None);
    assert!((info[0].duration - 2.0).abs() < 0.5, "{}", info[0].duration);
}

#[test]
fn loops_and_sound() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let clip = make(&dir.0, "clip.mp4", &format!("{PICTURE} {SOUND} -pix_fmt yuv420p"));
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let mut s = Settings { tool: Tool::Gif, gif_size: GifSize::Custom, ..Default::default() };
    s.gif_custom_w = "160".into();
    s.cut.gif_len = "1".into();
    for gif_format in [GifFormat::Gif, GifFormat::Webp, GifFormat::Mp4] {
        let (_, info) = run(&clip, &out, &Settings { gif_format, ..s.clone() }, None);
        assert_eq!((info[0].width, info[0].height), (160, 90), "{gif_format:?}");
    }
    for aud_format in AudFormat::ALL {
        let s = Settings { tool: Tool::Audio, aud_format: *aud_format, ..Default::default() };
        let (_, info) = run(&clip, &out, &s, None);
        assert!(info[0].width == 0 && (info[0].duration - 4.0).abs() < 0.3, "{aud_format:?}");
    }
}

#[test]
fn several_parts_and_files_become_one() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let a = make(&dir.0, "a's.mp4", &format!("{PICTURE} {SOUND} -pix_fmt yuv420p -g 15"));
    // Another shape, another frame rate and no sound at all.
    let b = make(&dir.0, "b.mkv", "-f lavfi -i testsrc=s=202x360:r=25:d=2 -pix_fmt yuv420p");
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let part = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let near = |info: &Info, seconds: f64| {
        assert!((info.duration - seconds).abs() < 0.25, "{} instead of {seconds}", info.duration);
    };
    let base = Settings { preset: Preset::Ultrafast, codec: Codec::H264, ..Default::default() };

    // Two parts of one file, 1 + 1.5 seconds.
    let mut parts = base.clone();
    (parts.cut.trim_start, parts.cut.trim_end) = part("2.5", "");
    parts.cut.keep = vec![part("0.5", "1.5")];
    for audio in [AudioMode::Aac128, AudioMode::Boost, AudioMode::Remove] {
        let (_, info) = run(&a, &out, &Settings { audio, ..parts.clone() }, None);
        near(&info[0], 2.5);
        assert_eq!(info[0].audio_tracks, u32::from(audio != AudioMode::Remove));
    }
    let (_, info) = run(&a, &out, &Settings { cut_only: true, ..parts.clone() }, None);
    near(&info[0], 2.5);

    // Under a size, and split over two files with the seam inside one of them.
    let sized = Settings { goal: Goal::Target, size: "0.1".into(), speed: Speed::X2, ..parts.clone() };
    let (done, info) = run(&a, &out, &sized, None);
    assert!(!done.over_limit);
    near(&info[0], 1.25);
    let split = Settings { goal: Goal::Split, size: "0.2".into(), parts: Parts::P2, ..parts.clone() };
    let (_, info) = run(&a, &out, &split, None);
    info.iter().for_each(|i| near(i, 1.25));

    // Two files that have nothing in common take the shape of the first.
    let both = [a.as_path(), b.as_path()];
    let (_, info) = run_joined(&both, &out, &Settings { rotate: Rotate::Right, ..base.clone() }, None);
    assert_eq!((info[0].width, info[0].height, info[0].audio_tracks), (360, 640, 1));
    near(&info[0], 6.0);
    assert!(out.join("a's_joined_h264.mp4").exists());
    // The same kind of file twice needs no encoding.
    let (_, info) = run_joined(&[&a, &a], &out, &Settings { cut_only: true, ..base.clone() }, None);
    near(&info[0], 8.0);

    let sound = Settings { tool: Tool::Audio, ..parts.clone() };
    near(&run(&a, &out, &sound, None).1[0], 2.5);
    let mut gif = Settings { tool: Tool::Gif, gif_size: GifSize::Max240, ..base };
    (gif.cut.gif_start, gif.cut.gif_len) = part("0", "0.5");
    gif.cut.gif_keep = vec![part("1", "0.5")];
    for gif_format in [GifFormat::Gif, GifFormat::Webp, GifFormat::Mp4] {
        let (_, info) = run_joined(&both, &out, &Settings { gif_format, ..gif.clone() }, None);
        assert_eq!((info[0].width, info[0].height), (if gif_format == GifFormat::Mp4 { 426 } else { 427 }, 240));
        if gif_format != GifFormat::Webp {
            // ffprobe doesn't say how long those are.
            near(&info[0], 2.0);
        }
    }
}

#[test]
fn loops_that_do_more() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let clip = make(&dir.0, "clip.mp4", &format!("{PICTURE} -pix_fmt yuv420p"));
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let mut s = Settings { tool: Tool::Gif, gif_direction: GifDirection::Seamless, ..Default::default() };
    (s.gif_size, s.gif_dedupe) = (GifSize::Max240, true);
    s.cut.gif_len = "3".into();
    s.cut.canvas.caption = r"100% {sure}: it's \N 旅行, a long line that has to break somewhere".into();
    for gif_format in [GifFormat::Gif, GifFormat::Webp, GifFormat::Mp4] {
        let (_, info) = run(&clip, &out, &Settings { gif_format, ..s.clone() }, None);
        let seconds = info[0].duration;
        assert!(gif_format == GifFormat::Webp || (seconds - 2.4).abs() < 0.2, "{gif_format:?} {seconds}");
        // The same loop as an emote: exactly 128 wide and under 256 KB.
        let mut emote = Settings { gif_format, gif_max: ImgMax::Kb256, gif_size: GifSize::Custom, ..s.clone() };
        (emote.gif_custom_w, emote.gif_custom_h) = ("128".into(), "128".into());
        let (done, info) = run(&clip, &out, &emote, None);
        assert!(!done.over_limit && done.size <= 256 * 1024, "{gif_format:?} {done:?}");
        assert_eq!((info[0].width, info[0].height), (128, 128));
    }
}

/// The color of a pixel on the screen at that time, as red, green, blue and
/// alpha. A frame stays until the next one, which can be a while in a GIF.
fn pixel(file: &Path, seconds: f64, x: u32, y: u32) -> [u8; 4] {
    let mut cmd = tools::command(tools::path("ffmpeg"));
    cmd.args(["-v", "error", "-i"]).arg(file);
    cmd.args(["-vf", &format!("fps=50,tpad=stop_mode=clone:stop_duration=5,select='gte(t,{seconds})',format=rgba,crop=1:1:{x}:{y}"), "-frames:v", "1"]);
    let out = cmd.args(["-f", "rawvideo", "-"]).output().unwrap().stdout;
    out.try_into().unwrap_or_else(|out| panic!("{file:?} {out:?}"))
}

fn near([r, g, b, a]: [u8; 4], color: [u8; 4]) -> bool {
    [r, g, b, a].iter().zip(color).all(|(is, want)| is.abs_diff(want) < 40)
}

/// Text, pictures and covers end up where they were put, when they should.
#[test]
fn layers_land_where_they_were_put() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let blue = make(&dir.0, "blue.mp4", "-f lavfi -i color=blue:s=640x360:r=30:d=3 -pix_fmt yuv420p");
    let red = make(&dir.0, "red, [50%].png", "-f lavfi -i color=red:s=100x50 -frames:v 1");
    // Half green, half clear, and it moves.
    let moving = "-f lavfi -i color=black@0:s=80x80:r=10:d=1,format=rgba,drawbox=w=80:h=40:color=lime:t=fill:replace=1";
    let green = make(&dir.0, "green.png", &format!("{moving} -f apng -plays 0"));
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let layer = |id, what, x, y| Layer::new(id, what, x, y);
    let mut s = Settings { tool: Tool::Gif, gif_size: GifSize::Max240, ..Default::default() };
    s.cut.gif_len = "2".into();
    let cover = |how, color| What::Cover { how, width: 0.2, height: 0.2, strength: 0.5, color };
    let words = Words { text: "████".into(), color: [255, 255, 0], edge: Edge::Off, ..Default::default() };
    s.cut.canvas.layers = vec![
        Layer { turn: 90.0, ..layer(1, What::Picture { path: red.clone(), width: 0.25 }, 0.25, 0.5) },
        Layer { from: 1.0, ..layer(2, What::Picture { path: green, width: 0.2 }, 0.75, 0.5) },
        Layer { from: 0.5, to: Some(1.5), ..layer(3, cover(Cover::Solid, [255; 3]), 0.5, 0.2) },
        layer(4, cover(Cover::Blur, [0; 3]), 0.0, 0.0),
        layer(5, cover(Cover::Pixels, [0; 3]), 1.0, 1.0),
        layer(6, What::Text(words), 0.5, 0.85),
    ];
    let blue_px = [0, 0, 255, 255];
    for gif_format in [GifFormat::Gif, GifFormat::Apng, GifFormat::Mp4] {
        let (_, info) = run(&blue, &out, &Settings { gif_format, ..s.clone() }, None);
        let ending = match gif_format { GifFormat::Gif => ".gif", GifFormat::Apng => ".png", _ => "_loop.mp4" };
        let file = out.join(format!("blue{ending}"));
        let (w, h) = (info[0].width, info[0].height);
        let at = |t: f64, x: f64, y: f64| pixel(&file, t, (x * f64::from(w)) as u32, (y * f64::from(h)) as u32);
        // On its side, so it is taller than it is wide.
        assert!(near(at(0.0, 0.25, 0.32), [255, 0, 0, 255]), "{gif_format:?} {:?}", at(0.0, 0.25, 0.32));
        assert!(near(at(0.0, 0.14, 0.5), blue_px), "{gif_format:?}");
        assert!(near(at(0.5, 0.75, 0.4), blue_px) && near(at(1.2, 0.75, 0.4), [0, 255, 0, 255]), "{gif_format:?}");
        assert!(near(at(1.2, 0.75, 0.6), blue_px), "clear stays clear, {gif_format:?}");
        assert!(near(at(0.3, 0.5, 0.2), blue_px) && near(at(1.0, 0.5, 0.2), [255; 4]), "{gif_format:?}");
        assert!(near(at(1.8, 0.5, 0.2), blue_px), "{gif_format:?}");
        assert!(near(at(1.0, 0.5, 0.85), [255, 255, 0, 255]), "{gif_format:?} {:?}", at(1.0, 0.5, 0.85));
    }
    // The window draws the text itself, so that has to be the same picture.
    let drawn = draw_text(&Words { text: "Hi".into(), ..Default::default() }, (426, 240), &dir.0).unwrap();
    assert!(drawn.width > 20 && drawn.height > 20 && drawn.offset.0.abs() < 3.0, "{:?}", drawn.offset);
    assert_eq!(drawn.rgba.len(), drawn.width * drawn.height * 4);

    std::fs::remove_file(red).unwrap();
    let info = probe(&blue).unwrap();
    let src = Source {
        path: &blue, info: &info, trim: None, clip: (0.0, 1.0), crop: None, canvas: &s.cut.canvas, joined: vec![],
    };
    let failed = convert(&src, &s, &[out.join("x.gif")], &AtomicBool::new(false), |_, _| {});
    assert!(matches!(&failed, Err(Failure::Failed(log)) if log.join("").contains("red, [50%].png")), "{failed:?}");
}

#[test]
fn a_loop_can_be_made_of_photos_and_styled() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let red = make(&dir.0, "red.png", "-f lavfi -i color=red:s=600x400 -frames:v 1");
    let blue = make(&dir.0, "blue.jpg", "-f lavfi -i color=blue:s=300x600 -frames:v 1 -pix_fmt yuvj420p");
    let lime = make(&dir.0, "lime.webp", "-f lavfi -i color=lime:s=50x50 -frames:v 1");
    let all = [red.as_path(), blue.as_path(), lime.as_path()];
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let mut s = Settings { tool: Tool::Gif, gif_still: "0.8".into(), gif_size: GifSize::Sticker, ..Default::default() };
    let gif = out.join("red_joined.gif");
    let is = |t: f64, x, y, color| {
        let found = pixel(&gif, t, x, y);
        assert!(near(found, color), "{t} {x} {y}: {found:?} instead of {color:?}");
    };

    // Hard cuts, every picture cut to the square.
    let (_, info) = run_joined(&all, &out, &s, None);
    assert_eq!((info[0].width, info[0].height), (320, 320));
    assert!((info[0].duration - 2.4).abs() < 0.15, "{}", info[0].duration);
    is(0.4, 5, 5, [255, 0, 0, 255]);
    is(1.2, 5, 5, [0, 0, 255, 255]);
    is(2.0, 160, 160, [0, 255, 0, 255]);

    // Fading, with clear edges, a caption, round corners, a border and a pause.
    s.gif_blend = 0.3;
    s.gif_fit = GifFit::Bars;
    (s.cut.canvas.caption, s.cut.canvas.below) = ("a caption".into(), "and below".into());
    s.gif_style = GifStyle { corners: 1.0, border: 0.2, border_color: [255, 255, 0], pause: 1.0, ..Default::default() };
    let (_, info) = run_joined(&all, &out, &s, None);
    assert!((info[0].duration - (2.4 - 0.6 + 1.0)).abs() < 0.2, "{}", info[0].duration);
    assert_eq!((info[0].width, info[0].height), (320, 320), "the captions are inside the size");
    let photo = probe(&red).unwrap();
    let src = Source {
        path: &red, info: &photo, trim: None, clip: (0.0, 5.0), crop: None,
        canvas: &s.cut.canvas, joined: vec![],
    };
    let (movie, about) = backdrop(&src, &s, &AtomicBool::new(false)).unwrap();
    let (bar, middle) = (about.bars[0], about.bars[0] + about.size.1 / 2);
    let below = about.bars[1];
    assert!((30..90).contains(&bar) && (30..90).contains(&below), "{bar} {below}");
    assert_eq!((about.size, about.whole()), ((320, 320 - bar - below), (320, 320)));
    assert_eq!((movie.width, movie.height), (320, 320));
    is(0.3, 3, 3, [255; 4]);
    is(0.3, 160, bar + 2, [255, 255, 0, 255]);
    is(0.3, 160, middle, [255, 0, 0, 255]);
    is(0.3, 3, 317, [255; 4]);
    let ink = |rows: std::ops::Range<u32>| rows.step_by(2).any(|y| (100..220).step_by(3).any(|x| pixel(&gif, 0.3, x, y)[0] < 90));
    assert!(ink(320 - below + 14..320 - 14), "something is written below it");
    assert_eq!(pixel(&gif, 0.3, 3, bar + 3)[3], 0, "outside a round corner");
    assert_eq!(pixel(&gif, 0.3, 160, bar + 8)[3], 0, "above the picture");
    is(2.7, 160, middle, [0, 255, 0, 255]);

    // One color taken out, turned on its side, black and white, and no pictures lost.
    s.gif_style = GifStyle { clear: true, clear_color: [255, 0, 0], rotate: Rotate::Right, ..Default::default() };
    (s.gif_size, s.cut.canvas) = (GifSize::Max240, Canvas::default());
    let (_, info) = run(&red, &out, &s, None);
    assert_eq!((info[0].width, info[0].height), (160, 240));
    assert_eq!(pixel(&out.join("red.gif"), 0.0, 80, 120)[3], 0);
    for look in Look::ALL {
        let grade = Grade {
            look: *look, brightness: 0.1, contrast: -0.2, shadows: 0.5, highlights: -0.5, fade: 0.5, warmth: -0.3,
            tint: 0.2, saturation: 0.3, hue: 20.0, sharpness: 0.5, vignette: true, ..Default::default()
        };
        s.gif_style = GifStyle {
            grade, fade_in: 0.2, fade_out: 0.2, plays: GifPlays::Twice, ..Default::default()
        };
        run(&red, &out, &s, None);
    }

    // Loose frames go in a folder of their own.
    s = Settings { gif_format: GifFormat::Frames, gif_max: ImgMax::Kb256, ..s };
    s.gif_dedupe = true;
    let folder = dir.0.join("50% off");
    std::fs::create_dir(&folder).unwrap();
    let infos: Vec<_> = all.iter().map(|path| probe(path).unwrap()).collect();
    let piece = |i: usize| Source {
        path: all[i], info: &infos[i], trim: None, clip: (0.0, 5.0), crop: None, canvas: &EMPTY, joined: vec![],
    };
    let src = Source { joined: vec![piece(1), piece(2)], ..piece(0) };
    let files = outputs(&src, &s, Some(&folder));
    assert_eq!(files, [folder.join("red_joined_frames")]);
    let done = convert(&src, &s, &files, &AtomicBool::new(false), |_, _| {}).unwrap();
    let count = std::fs::read_dir(&files[0]).unwrap().count();
    assert!(done.size > 0 && count > 3, "{count} {done:?}");

    // What the editor plays knows how long it is and what is on top.
    s.cut.canvas.caption = "up here".into();
    let src = Source { canvas: &s.cut.canvas, ..src };
    let (_, about) = backdrop(&src, &s, &AtomicBool::new(false)).unwrap();
    assert_eq!(about.size, (360, 240));
    assert!((about.seconds - 1.8).abs() < 0.01 && about.bars[0] > 20);
}

/// The sliders go the way that they say, and a LUT does what it is made for.
#[test]
fn a_picture_is_graded() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let gray = make(&dir.0, "gray.png", "-f lavfi -i color=0x505050:s=64x64,format=rgba,geq=r=80:g=80:b=80:a='255*gt(X,31)' -frames:v 1");
    let lut = dir.0.join("it's, [my] 50% lut.cube");
    // Turns every color into its opposite.
    let table = (0..8).map(|i| format!("{} {} {}\n", 1 - i % 2, 1 - i / 2 % 2, 1 - i / 4)).collect::<String>();
    std::fs::write(&lut, format!("LUT_3D_SIZE 2\n{table}")).unwrap();
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let graded = |img_grade: Grade| {
        let s = Settings { tool: Tool::Images, img_format: ImgFormat::Png, img_grade, ..Default::default() };
        run(&gray, &out, &s, None);
        assert_eq!(pixel(&out.join("gray.png"), 0.0, 5, 32)[3], 0, "clear stays clear");
        pixel(&out.join("gray.png"), 0.0, 50, 32)
    };
    let usual = Grade::default;
    assert_eq!(graded(usual()), [80, 80, 80, 255]);
    let [r, _, b, _] = graded(Grade { warmth: 0.6, ..usual() });
    assert!(r > b + 20, "warm: {r} {b}");
    let [r, g, b, _] = graded(Grade { tint: 0.8, ..usual() });
    assert!(r > g + 10 && b > g + 10, "magenta: {r} {g} {b}");
    let [r, _, b, _] = graded(Grade { dark: ([0, 80, 255], 0.8), ..usual() });
    assert!(b > r + 15, "blue in the dark: {r} {b}");
    let [r, _, b, _] = graded(Grade { light: ([0, 80, 255], 0.8), ..usual() });
    assert!(b.abs_diff(r) < 12, "and this is no light part: {r} {b}");
    assert!(graded(Grade { shadows: 1.0, ..usual() })[1] > 95 && graded(Grade { shadows: -1.0, ..usual() })[1] < 65);
    assert!(graded(Grade { fade: 1.0, ..usual() })[1] > 85);
    assert!(graded(Grade { highlights: 1.0, ..usual() })[1].abs_diff(80) < 12);
    assert_eq!(graded(Grade { lut: Some(lut.clone()), ..usual() }), [175, 175, 175, 255]);

    let s = Settings { tool: Tool::Images, img_grade: Grade { lut: Some(dir.0.join("gone.cube")), ..usual() }, ..Default::default() };
    let info = probe(&gray).unwrap();
    let src = Source { path: &gray, info: &info, trim: None, clip: (0.0, 0.0), crop: None, canvas: &EMPTY, joined: vec![] };
    let failed = convert(&src, &s, &outputs(&src, &s, Some(&out)), &AtomicBool::new(false), |_, _| {});
    assert!(format!("{failed:?}").contains("gone.cube"), "{failed:?}");
}

#[test]
fn images() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let photo = make(&dir.0, "photo.png", "-f lavfi -i testsrc2=s=1600x900 -frames:v 1");
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    for img_format in ImgFormat::ALL {
        let s = Settings { tool: Tool::Images, img_format: *img_format, ..Default::default() };
        let (_, info) = run(&photo, &out, &s, None);
        assert_eq!((info[0].width, info[0].height), (1600, 900), "{img_format:?}");
    }
    let img_max = *ImgMax::ALL.iter().rfind(|m| m.kilobytes().is_some_and(|k| k <= 256)).unwrap();
    let s = Settings { tool: Tool::Images, img_max, ..Default::default() };
    let (done, _) = run(&photo, &out, &s, None);
    assert!(done.size <= img_max.kilobytes().unwrap() * 1024 && !done.over_limit, "{done:?}");
}

#[test]
fn a_failure_or_cancel_keeps_the_older_file() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let clip = make(&dir.0, "clip.mp4", &format!("{PICTURE} -pix_fmt yuv420p"));
    let info = probe(&clip).unwrap();
    let older = dir.0.join("clip_h265.mp4");
    std::fs::write(&older, "older").unwrap();
    let s = Settings::default();
    let src = |path| Source {
        path, info: &info, trim: None, clip: (0.0, 5.0), crop: None, canvas: &EMPTY, joined: vec![],
    };
    let cancelled = convert(&src(&clip), &s, std::slice::from_ref(&older), &AtomicBool::new(true), |_, _| {});
    assert_eq!(cancelled, Err(Failure::Cancelled));
    let gone = dir.0.join("gone.mp4");
    let failed = convert(&src(&gone), &s, std::slice::from_ref(&older), &AtomicBool::new(false), |_, _| {});
    assert!(matches!(failed, Err(Failure::Failed(_))));
    assert_eq!(std::fs::read_to_string(&older).unwrap(), "older");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2);
}
