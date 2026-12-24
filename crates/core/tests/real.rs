//! Real conversions with the real tools, checked by reading the results back.
//! Skipped when ffmpeg isn't on PATH.

use laxy_core::convert::{Done, backdrop, convert, export};
use laxy_core::effects::{Effect, KINDS, band_gain};
use laxy_core::layers::{Canvas, Layer, What, Words, draw_text};
use laxy_core::media::{Info, probe};
use laxy_core::mix::{Clip, Project, RATE, Recording, Track};
use laxy_core::options::*;
use laxy_core::plan::{CropBox, Source, outputs};
use laxy_core::run::Failure;
use laxy_core::grade::Grade;
use laxy_core::settings::{GifStyle, Settings};
use laxy_core::tools::{self, Scratch};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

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
            canvas: s.cut.on(s.tool),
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

    let crop = CropBox { w: 320, h: 200, x: 10, y: 20, turn: 3.0 };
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

/// How loud the sound of a file is, in dB.
fn loudness(file: &Path) -> f64 {
    let mut cmd = tools::command(tools::path("ffmpeg"));
    let out = cmd.arg("-i").arg(file).args(["-af", "volumedetect", "-vn", "-f", "null", "-"]).output().unwrap();
    let log = String::from_utf8_lossy(&out.stderr).into_owned();
    let at = log.split("mean_volume: ").nth(1).unwrap_or_else(|| panic!("no sound in {file:?}: {log}"));
    at.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn a_video_is_drawn_on_and_gets_louder() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    // With two tracks.
    let film = "-f lavfi -i color=blue:s=640x360:r=30:d=4 -f lavfi -i sine=440:d=4 -f lavfi -i sine=880:d=4 \
                -map 0 -map 1 -map 2 -pix_fmt yuv420p";
    let blue = make(&dir.0, "blue.mp4", film);
    let red = make(&dir.0, "red.png", "-f lavfi -i color=red:s=100x50 -frames:v 1");
    // A video with a sound of its own, which must stay out of it.
    let lime = make(&dir.0, "lime.mp4", "-f lavfi -i color=lime:s=80x80:r=10:d=1 -f lavfi -i anoisesrc=d=1:a=1 -shortest");
    let stripes = make(&dir.0, "stripes.png", r"-f lavfi -i color=black:s=320x180,format=yuv444p,geq=lum=255*lt(mod(X\,16)\,8):cb=128:cr=128 -frames:v 1");
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let words = Words { text: "████".into(), color: [255, 255, 0], edge: Edge::Off, ..Default::default() };
    let cover = |how, color| What::Cover { how, width: 0.2, height: 0.2, strength: 1.0, color };
    let layer = |id, what, x, y| Layer::new(id, what, x, y);
    let mut s = Settings { preset: Preset::Ultrafast, crf: 16, ..Default::default() };
    s.cut.film.layers = vec![
        layer(1, What::Picture { path: red, width: 0.2 }, 0.2, 0.2),
        // Seconds of the video as it was, whatever is cut off.
        Layer { from: 2.0, ..layer(2, What::Picture { path: lime, width: 0.1 }, 0.8, 0.2) },
        Layer { from: 1.5, to: Some(2.5), ..layer(3, cover(Cover::Solid, [255; 3]), 0.5, 0.2) },
        layer(4, What::Text(words), 0.5, 0.85),
        layer(5, What::Picture { path: stripes, width: 0.4 }, 0.5, 0.5),
        layer(6, cover(Cover::Blur, [0; 3]), 0.5, 0.5),
    ];
    s.cut.trim_start = "1".into();
    let (red_px, blue_px, lime_px, yellow) = ([255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255], [255, 255, 0, 255]);
    let check = |file: &Path, speed: f64, what: &str| {
        let info = probe(file).unwrap();
        let at = |t: f64, x: f64, y: f64| {
            // From a moment of the source to one of the file.
            pixel(file, (t - 1.0) / speed, (x * f64::from(info.width)) as u32, (y * f64::from(info.height)) as u32)
        };
        let is = |t, x, y, color| {
            let found = at(t, x, y);
            assert!(near(found, color), "{what}: {t} {x} {y} is {found:?} instead of {color:?}");
        };
        is(1.2, 0.2, 0.2, red_px);
        is(1.2, 0.95, 0.5, blue_px);
        is(1.2, 0.5, 0.85, yellow);
        for (t, sticker, box_px) in [(1.2, blue_px, blue_px), (2.2, lime_px, [255; 4]), (2.8, lime_px, blue_px), (3.6, lime_px, blue_px)] {
            is(t, 0.8, 0.2, sticker);
            is(t, 0.5, 0.2, box_px);
        }
        // White and black became gray under the blur.
        let gray = at(1.2, 0.5, 0.5);
        assert!((60..200).contains(&gray[0]) && gray[0].abs_diff(gray[1]) < 30, "{what}: {gray:?}");
        (info.width, info.height, info.duration, info.audio_tracks)
    };
    let video = out.join("blue_h265.mp4");
    run(&blue, &out, &s, None);
    assert_eq!(check(&video, 1.0, "plain").3, 1);
    let usual = loudness(&video);

    // Every way that the sound can go has to live with the extra inputs.
    let faster = Settings { speed: Speed::X2, audio_track: AudioTrack::Mix, crop: Crop::Square, ..s.clone() };
    run(&blue, &out, &faster, None);
    let (w, h, seconds, _) = check(&video, 2.0, "faster and square");
    assert!((w, h) == (360, 360) && (seconds - 1.5).abs() < 0.1, "{w} {h} {seconds}");
    run(&blue, &out, &Settings { audio: AudioMode::Remove, codec: Codec::H265, ..s.clone() }, None);
    assert_eq!(check(&video, 1.0, "silent").3, 0);
    let small = Settings { goal: Goal::Target, size: "0.1".into(), shrink_to_fit: false, volume: 2.0, ..s.clone() };
    run(&blue, &out, &small, None);
    check(&video, 1.0, "two passes");
    let louder = loudness(&video) - usual;
    assert!((louder - 6.0).abs() < 0.7, "twice as loud is 6 dB, not {louder}");

    // Two parts of it, one after another: everything stays with its own moment.
    let mut parts = s.clone();
    (parts.cut.trim_start, parts.cut.trim_end) = ("1".into(), "1.4".into());
    parts.cut.keep = vec![("2.1".into(), "4".into())];
    run(&blue, &out, &parts, None);
    let at = |t, x, y| pixel(&video, t, x, y);
    assert!(near(at(0.2, 512, 72), blue_px) && near(at(0.6, 512, 72), lime_px) && near(at(0.6, 128, 72), red_px));
    assert!(near(at(0.6, 320, 72), [255; 4]) && near(at(1.2, 320, 72), blue_px));
    let joined = loudness(&video) - usual;
    assert!(joined.abs() < 0.7, "mono stays as loud as it was, not {joined} dB");
    run(&blue, &out, &Settings { volume: 0.5, ..parts }, None);
    let quieter = usual - loudness(&video);
    assert!((quieter - 6.0).abs() < 0.7, "{quieter}");

    // What the window shows is the same picture.
    let info = probe(&blue).unwrap();
    let src = Source {
        path: &blue, info: &info, trim: Some((2.2, None)), clip: (0.0, 0.0), crop: None, canvas: &s.cut.film, joined: vec![],
    };
    let (movie, about) = backdrop(&src, &s, &AtomicBool::new(false)).unwrap();
    assert_eq!((movie.frames(), movie.width, about.size, about.seconds.round()), (1, 640, (640, 360), 4.0));
    let at = |x: usize, y: usize| *movie.frame(0)[(y * 640 + x) * 4..].first_chunk::<4>().unwrap();
    assert!(near(at(128, 72), red_px) && near(at(512, 72), lime_px) && near(at(320, 72), [255; 4]));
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
    let made = make(&dir.0, "photo.png", "-f lavfi -i testsrc2=s=1600x900 -frames:v 1");
    // ffmpeg would read this as the place for a number of five digits.
    let photo = dir.0.join("100%5d off.png");
    std::fs::rename(made, &photo).unwrap();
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

/// Everything that can be done to a picture, in every format.
#[test]
fn a_picture_is_edited() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let blue = make(&dir.0, "blue.png", "-f lavfi -i color=blue:s=401x301 -frames:v 1");
    let red = make(&dir.0, "red.png", "-f lavfi -i color=red:s=100x50 -frames:v 1");
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    let mut s = Settings { tool: Tool::Images, img_corners: 0.5, img_border: 0.5, ..Default::default() };
    s.img_border_color = [0, 255, 0];
    let words = Words { text: "████".into(), color: [255, 255, 0], edge: Edge::Off, ..Default::default() };
    // A time that was set for a GIF says nothing here.
    let late = Layer { from: 2.0, ..Layer::new(1, What::Picture { path: red, width: 0.25 }, 0.3, 0.3) };
    s.cut.canvas.layers = vec![late, Layer::new(2, What::Text(words), 0.5, 0.75)];
    s.cut.canvas.caption = "Hi".into();
    for img_format in ImgFormat::ALL {
        let (_, info) = run(&blue, &out, &Settings { img_format: *img_format, ..s.clone() }, None);
        let ending = match img_format { ImgFormat::Webp => "webp", ImgFormat::Avif => "avif", ImgFormat::Jpeg => "jpg", ImgFormat::Png => "png" };
        let file = out.join(format!("blue.{ending}"));
        let (w, h) = (info[0].width, info[0].height);
        let even = if *img_format == ImgFormat::Avif { (400, 300) } else { (401, 301) };
        assert_eq!(w, even.0, "{img_format:?}");
        let bar = h - even.1;
        assert!((30..90).contains(&bar), "{img_format:?} {bar}");
        let at = |x: u32, y: u32| pixel(&file, 0.0, x, bar + y);
        assert!(near(at(120, 90), [255, 0, 0, 255]), "{img_format:?} {:?}", at(120, 90));
        assert!(near(at(200, 225), [255, 255, 0, 255]), "{img_format:?} {:?}", at(200, 225));
        assert!(near(at(200, 150), [0, 0, 255, 255]) && near(at(200, 3), [0, 255, 0, 255]), "{img_format:?}");
        // Behind the bar of a caption nothing is clear, below it is.
        let corner = at(1, even.1 - 2);
        let flat = matches!(img_format, ImgFormat::Jpeg | ImgFormat::Avif);
        assert!(if flat { near(corner, [255; 4]) } else { corner[3] < 40 }, "{img_format:?} {corner:?}");
        // The window shows the same thing while it is worked on.
        let info = probe(&blue).unwrap();
        let src = Source { path: &blue, info: &info, trim: None, clip: (0.0, 0.0), crop: None, canvas: &s.cut.canvas, joined: vec![] };
        let (movie, about) = backdrop(&src, &Settings { img_format: *img_format, ..s.clone() }, &AtomicBool::new(false)).unwrap();
        assert_eq!((movie.frames(), about.whole()), (1, (w, h)), "{img_format:?}");
    }

    let plain = Settings { tool: Tool::Images, img_format: ImgFormat::Png, ..Default::default() };
    let sized = |w: &str, h: &str, img_fit| Settings {
        img_resize: ImgResize::Custom, img_custom_w: w.into(), img_custom_h: h.into(), img_fit, ..plain.clone()
    };
    let size = |s: &Settings, crop| {
        let (_, info) = run(&blue, &out, s, crop);
        (info[0].width, info[0].height)
    };
    assert_eq!(size(&sized("200", "", GifFit::Fill), None), (200, 150));
    assert_eq!(size(&Settings { img_resize: ImgResize::X2, img_rotate: Rotate::Left, ..plain.clone() }, None), (602, 802));
    let mut small = sized("128", "128", GifFit::Bars);
    small.img_max = ImgMax::Kb256;
    assert_eq!(size(&small, None), (128, 128));
    assert_eq!(pixel(&out.join("blue.png"), 0.0, 64, 3)[3], 0, "empty edges are clear");
    assert!(near(pixel(&out.join("blue.png"), 0.0, 64, 64), [0, 0, 255, 255]));
    // Turned a little, with a box that stays inside the picture.
    let crop = CropBox { w: 300, h: 200, x: 50, y: 50, turn: 10.0 };
    assert_eq!(size(&plain, Some(crop)), (300, 200));
    for (x, y) in [(0, 0), (299, 0), (0, 199), (299, 199)] {
        assert!(near(pixel(&out.join("blue.png"), 0.0, x, y), [0, 0, 255, 255]), "{x} {y}");
    }

    // Less noise, and what was clear stays clear.
    let noisy = make(&dir.0, "noisy.png", "-f lavfi -i color=gray:s=200x200,noise=alls=20,format=rgba,geq=r=r(X\\,Y):g=g(X\\,Y):b=b(X\\,Y):a=255*gt(X\\,31) -frames:v 1");
    let rough = |s: &Settings| {
        run(&noisy, &out, s, None);
        let line: Vec<_> = (100..130).map(|x| f64::from(pixel(&out.join("noisy.png"), 0.0, x, 100)[1])).collect();
        line.windows(2).map(|two| (two[0] - two[1]).abs()).sum::<f64>()
    };
    let (before, after) = (rough(&plain), rough(&Settings { img_denoise: 0.6, ..plain.clone() }));
    assert!(after < before / 3.0, "{before} {after}");
    assert_eq!(pixel(&out.join("noisy.png"), 0.0, 5, 100)[3], 0);
}

/// The place where a photo was taken is what people strip it for.
#[test]
fn a_stripped_picture_says_nothing_about_itself() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let photo = make(&dir.0, "photo.png", "-f lavfi -i color=red:s=64x64 -frames:v 1");
    // One tag, the maker of the camera, right after the header of the PNG.
    let exif = [b"II*\0\x08\0\0\0\x01\0\x0f\x01\x02\0\x08\0\0\0\x1a\0\0\0\0\0\0\0".as_slice(), b"TestCam\0"].concat();
    let mut chunk = [b"eXIf".as_slice(), &exif].concat();
    let crc = !chunk.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg()))
    });
    chunk.splice(0..0, (exif.len() as u32).to_be_bytes());
    chunk.extend(crc.to_be_bytes());
    let mut bytes = std::fs::read(&photo).unwrap();
    bytes.splice(33..33, chunk);
    std::fs::write(&photo, bytes).unwrap();
    let out = dir.0.join("out");
    std::fs::create_dir(&out).unwrap();
    for img_format in ImgFormat::ALL {
        for img_strip in [false, true] {
            let s = Settings { tool: Tool::Images, img_format: *img_format, img_strip, ..Default::default() };
            run(&photo, &out, &s, None);
            let file = std::fs::read_dir(&out).unwrap().next().unwrap().unwrap().path();
            let says = std::fs::read(&file).unwrap().windows(7).any(|part| part == b"TestCam");
            assert!(!(img_strip && says), "{img_format:?}");
            if *img_format == ImgFormat::Png {
                assert_eq!(says, !img_strip, "it is there to begin with");
            }
            std::fs::remove_file(file).unwrap();
        }
    }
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

// ---- The audio editor ----

/// Both ears of a project, from -1 to 1.
fn heard(project: &Project) -> [Vec<f64>; 2] {
    let recipe = project.recipe().unwrap();
    let (send, bytes) = channel();
    let taken = recipe.render(&AtomicBool::new(false), move |mut out| {
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes).unwrap();
        send.send(bytes).unwrap();
    });
    taken.unwrap_or_else(|e| panic!("{e:?}\n{recipe:?}"));
    let bytes = bytes.recv().unwrap();
    assert_eq!(bytes.len() as f64 / 4.0, (recipe.seconds * f64::from(RATE)).round(), "as long as it says");
    let ear = |n: usize| {
        let samples = bytes.as_chunks::<4>().0.iter().map(|b| i16::from_le_bytes([b[n * 2], b[n * 2 + 1]]));
        samples.map(|s| f64::from(s) / 32768.0).collect()
    };
    [ear(0), ear(1)]
}

/// How loud it is on average between two moments.
fn rms(ear: &[f64], from: f64, to: f64) -> f64 {
    let part = &ear[(from * f64::from(RATE)) as usize..(to * f64::from(RATE)) as usize];
    (part.iter().map(|s| s * s).sum::<f64>() / part.len() as f64).sqrt()
}

/// When something is first heard, in seconds.
fn begins(ear: &[f64]) -> f64 {
    let loud = ear.iter().fold(0.0, |most: f64, s| most.max(s.abs())) * 0.1;
    ear.iter().position(|s| s.abs() > loud).unwrap() as f64 / f64::from(RATE)
}

/// How often a second it goes up through the middle.
fn tone(ear: &[f64], from: f64, to: f64) -> f64 {
    let part = &ear[(from * f64::from(RATE)) as usize..(to * f64::from(RATE)) as usize];
    part.windows(2).filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count() as f64 / (to - from)
}

fn solo(clips: Vec<Clip>) -> Project {
    Project { tracks: vec![Track { clips, ..Track::new(1, "one") }], ..Default::default() }
}

#[test]
fn clips_are_heard_where_they_lie() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    // A sine of ffmpeg is 1/8 of what fits.
    let level = 0.125 / 2f64.sqrt();
    let wav = make(&dir.0, "it's [mono].wav", "-f lavfi -i sine=440:d=4");
    let mono = Recording::all(&wav).unwrap().remove(0);
    let video = make(&dir.0, "video.mp4", &format!("{PICTURE} -f lavfi -i sine=1000:d=4 -af pan=stereo|c0=c0|c1=c0 -pix_fmt yuv420p"));
    let stereo = Recording::all(&video).unwrap().remove(0);
    let clip = |id, start, from, to| Clip { from, to, ..Clip::new(id, mono.clone(), start) };

    let one = solo(vec![clip(1, 1.5, 1.2, 2.2)]);
    let [left, right] = heard(&one);
    assert!((begins(&left) - 1.5).abs() < 0.001, "{}", begins(&left));
    assert_eq!(left, right);
    assert!((rms(&left, 1.6, 2.4) - level).abs() < 0.001, "mono keeps its level: {}", rms(&left, 1.6, 2.4));

    // Cut in two it is the same, down to the sample.
    let mut cut = one.clone();
    assert!(cut.split(1, 1.987, 2));
    let most = heard(&cut)[0].iter().zip(&left).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(most < 0.001, "{most}");

    // Louder on its own track, softer on the left, and with silence between.
    let mut two = solo(vec![clip(1, 0.5, 0.0, 1.0), clip(2, 2.0, 3.0, 4.0)]);
    (two.tracks[0].volume, two.tracks[0].balance) = (6.0, 50.0);
    let [left, right] = heard(&two);
    assert!((rms(&right, 0.6, 1.4) / level - 1.995).abs() < 0.02 && (rms(&left, 2.1, 2.9) / level - 0.998).abs() < 0.02);
    assert_eq!((rms(&right, 0.0, 0.49), rms(&right, 1.51, 1.99)), (0.0, 0.0));

    // Twice as fast, with and without the pitch.
    for (record, hz) in [(false, 440.0), (true, 880.0)] {
        let fast = solo(vec![Clip { speed: 2.0, record, ..clip(1, 1.0, 0.0, 4.0) }]);
        let [left, _] = heard(&fast);
        assert_eq!(left.len(), 3 * RATE as usize);
        assert!((tone(&left, 1.5, 2.5) - hz).abs() < 6.0, "{}", tone(&left, 1.5, 2.5));
    }

    // Two that overlap fade into each other: 440 Hz, both, 1000 Hz.
    let mut over = solo(vec![clip(1, 0.0, 0.0, 2.0), Clip { to: 2.0, ..Clip::new(2, stereo.clone(), 1.0) }]);
    let [left, _] = heard(&over);
    assert!((tone(&left, 0.1, 0.9) - 440.0).abs() < 4.0 && (tone(&left, 2.1, 2.9) - 1000.0).abs() < 4.0);
    assert!((rms(&left, 1.4, 1.6) / rms(&left, 0.2, 0.8) - 1.0).abs() < 0.1, "as loud halfway");

    // A track of its own, that is the only one or none at all.
    over.tracks.push(Track { clips: vec![clip(3, 0.0, 0.0, 1.0)], solo: true, ..Track::new(2, "two") });
    assert_eq!(rms(&heard(&over)[0], 1.01, 2.99), 0.0);
    over.tracks[1].mute = true;
    assert_eq!(rms(&heard(&over)[0], 0.0, 3.0), 0.0);

    // What the window draws is as loud as what is heard.
    stereo.listen().unwrap();
    assert!((stereo.peak(1.0, 2.0) / 0.125 - 1.0).abs() < 0.1, "{}", stereo.peak(1.0, 2.0));

    // And the file.
    for (aud_format, name) in [(AudFormat::Mp3, "it's [mono]_mix.mp3"), (AudFormat::M4a, "it's [mono]_mix.m4a"),
        (AudFormat::Opus, "it's [mono]_mix.ogg"), (AudFormat::Flac, "it's [mono]_mix.flac"), (AudFormat::Wav, "it's [mono]_mix.wav")]
    {
        let s = Settings { aud_format, ..Default::default() };
        let file = two.output(&s, None).unwrap();
        assert_eq!(file, dir.0.join(name));
        let done = export(&two.recipe().unwrap(), &s, &file, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(done.size > 1000 && (probe(&file).unwrap().duration - 3.0).abs() < 0.08, "{name}");
    }
}

#[test]
fn every_effect_works_from_end_to_end() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    // A tone with some noise, for one second.
    let source = "-f lavfi -i aevalsrc=0.4*sin(2*PI*440*t)+0.1*(random(0)-0.5)|0.3*sin(2*PI*440*t):d=1";
    let burst = Recording::all(&make(&dir.0, "burst.wav", source)).unwrap().remove(0);
    let with = |effect: Effect| {
        let mut project = solo(vec![Clip::new(1, burst.clone(), 1.0)]);
        project.tracks[0].effects = vec![effect];
        // Something after it, to hear if it is still in time.
        project.tracks.push(Track { clips: vec![Clip::new(2, burst.clone(), 2.5)], mute: true, ..Track::new(2, "") });
        project
    };
    let (with, kinds) = (&with, Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let kinds = kinds.clone();
            scope.spawn(move || {
                while let Some(kind) = KINDS.get(kinds.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let lowest: Vec<_> = kind.dials.iter().map(|dial| dial.low).enumerate().collect();
                    let highest: Vec<_> = kind.dials.iter().map(|dial| dial.high).enumerate().collect();
                    for extreme in [lowest, highest] {
                        heard(&with(Effect::new(9, kind.name, &extreme)));
                    }
                    let [left, right] = heard(&with(Effect::new(9, kind.name, &[])));
                    let (start, loud) = (begins(&left), rms(&left, 1.3, 1.8));
                    assert!((start - 1.0).abs() < 0.012, "{} begins at {start}", kind.name);
                    assert!((0.05..0.6).contains(&loud), "{} is {loud} loud", kind.name);
                    assert!(rms(&right, 1.3, 1.8) > 0.03, "{} is on both sides", kind.name);
                }
            });
        }
    });

    // An echo goes on after the clip, also when that is the last thing there is.
    let mut echo = solo(vec![Clip::new(1, burst.clone(), 0.0)]);
    echo.tracks[0].effects = vec![Effect::new(9, "Reverb", &[(3, 50.0)])];
    assert!(echo.seconds() > 2.0 && rms(&heard(&echo)[0], 1.1, 1.3) > 0.01);
}

/// The curve in the window is what ffmpeg does.
#[test]
fn the_curve_of_the_equalizer_is_true() {
    if missing() {
        return;
    }
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let effect = Effect::new(9, "Parametric EQ", &[(1, -9.0), (4, -3.0), (10, 6.0), (13, 4.0)]);
    for hz in [60, 300, 1000, 3500, 12_000] {
        let file = make(&dir.0, &format!("{hz}.wav"), &format!("-f lavfi -i sine={hz}:d=2"));
        let mut project = solo(vec![Clip::new(1, Recording::all(&file).unwrap().remove(0), 0.0)]);
        let plain = rms(&heard(&project)[0], 0.5, 1.5);
        project.tracks[0].effects = vec![effect.clone()];
        let made = 20.0 * (rms(&heard(&project)[0], 0.5, 1.5) / plain).log10();
        let drawn: f64 = (0..5).map(|band| band_gain(band, &effect.values, f64::from(hz))).sum();
        assert!((made - drawn).abs() < 0.2, "{hz} Hz: {made} heard, {drawn} drawn");
    }
}
