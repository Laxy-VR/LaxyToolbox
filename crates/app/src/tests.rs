//! Drives the real window without a screen.
//!
//! `SHOTS=<folder> MEDIA=<folder> cargo test shots` writes a picture of every
//! screen, to look at after a change to the interface.

use crate::app::{App, Status};
use eframe::egui::{Event, HoveredFile, Key, Modifiers, Pos2, ViewportEvent, ViewportId, pos2, vec2};
use egui_kittest::{Harness, kittest::{NodeT, Queryable}};
use egui_system_font_provider::SystemFontProvider;
use laxy_core::layers::{What, Words};
use laxy_core::options::{Cover, Tool};
use laxy_core::tools::{self, Scratch};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn open<'a>(files: Vec<PathBuf>, size: (f32, f32)) -> Harness<'a, App> {
    let mut harness = Harness::builder()
        .with_size(vec2(size.0, size.1))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(60)
        .build_eframe(|cc| {
            // What eframe does for the real window.
            cc.egui_ctx.add_font_provider(Arc::new(SystemFontProvider::new()));
            App::new(&cc.egui_ctx, files, None)
        });
    harness.run_steps(3);
    harness
}

/// Let the background threads finish and the animations settle.
fn settle(harness: &mut Harness<App>) {
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(60));
        harness.run_steps(4);
    }
}

/// Wait until what is above the queue is done, too.
fn settle_stage(harness: &mut Harness<App>) {
    wait(harness, "the preview", |app| match app.settings.tool {
        Tool::Compress | Tool::Images => app.stage.is_current(),
        Tool::Gif => app.looping.as_ref().is_some_and(|view| view.is_current() && view.frames() > 0),
        Tool::Audio | Tool::Download => true,
    });
    settle(harness);
}

#[test]
fn every_tool_opens_and_empty_queue_cannot_start() {
    let mut harness = open(vec![], (1240.0, 800.0));
    for (tool, action) in [
        ("gif", "Make GIFs"),
        ("images", "Convert images"),
        ("audio", "Extract audio"),
        ("download", "Download"),
        ("compress", "Start compression"),
    ] {
        harness.get_by_label(tool).click();
        harness.run();
        assert!(harness.get_by_label(action).accesskit_node().is_disabled(), "{tool}");
    }
}

/// Step until `ready`, or fail after 40 seconds.
fn wait(harness: &mut Harness<App>, what: &str, ready: impl Fn(&App) -> bool) {
    for _ in 0..2000 {
        harness.run_steps(1);
        if ready(harness.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never happened: {what}");
}

fn clip(folder: &Path, name: &str) -> Option<PathBuf> {
    let file = folder.join(name);
    let args = "-v error -f lavfi -i testsrc2=s=320x180:r=30:d=2 -pix_fmt yuv420p";
    let mut cmd = tools::command(tools::path("ffmpeg"));
    cmd.args(args.split(' ')).arg(&file).status().is_ok_and(|s| s.success()).then_some(file)
}

/// The way through the app that everybody takes, with real files.
#[test]
fn from_two_files_to_two_results() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    // Skipped without ffmpeg.
    let (Some(a), Some(b)) = (clip(&dir.0, "a.mp4"), clip(&dir.0, "b.mp4")) else { return };
    let mut harness = open(vec![a, b], (1240.0, 800.0));
    wait(&mut harness, "both read", |app| app.jobs.iter().all(|j| j.info.is_some()));

    // Only the first file gets a trim.
    let first = harness.state().jobs[0].id;
    harness.state_mut().selected = Some(first);
    harness.state_mut().jobs[0].cut.trim_end = "1".into();
    let finished = |app: &App| {
        app.batch.is_none() && app.jobs.iter().all(|j| matches!(j.status, Status::Done { .. }))
    };
    harness.get_by_label("Start compression").click();
    wait(&mut harness, "converted", finished);
    let seconds = |name: &str| laxy_core::media::probe(&dir.0.join(name)).unwrap().duration;
    assert!((seconds("a_h265.mp4") - 1.0).abs() < 0.2);
    assert!((seconds("b_h265.mp4") - 2.0).abs() < 0.2);

    // Again: the names are taken now, so it asks first.
    harness.get_by_label("Start compression").click();
    harness.run_steps(5);
    assert!(harness.state().batch.is_none() && harness.state().ask.is_some());
    harness.get_by_label("Keep both").click();
    harness.run_steps(2);
    wait(&mut harness, "converted again", finished);
    assert!(dir.0.join("a_h265_2.mp4").exists() && dir.0.join("b_h265_2.mp4").exists());

    // A cancel leaves no trace.
    harness.state_mut().settings.outdir = dir.0.join("new").to_string_lossy().into_owned();
    harness.get_by_label("Start compression").click();
    harness.run_steps(2);
    harness.get_by_label("Cancel").click();
    wait(&mut harness, "cancelled", |app| app.batch.is_none());
    let left = std::fs::read_dir(dir.0.join("new")).unwrap().flatten();
    assert!(left.into_iter().all(|f| f.file_name() == "a_h265.mp4"), "at most a finished one");
}

#[test]
fn a_queue_becomes_one_file() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let (Some(a), Some(b)) = (clip(&dir.0, "a.mp4"), clip(&dir.0, "b.mp4")) else { return };
    let mut harness = open(vec![a, b], (1240.0, 1600.0));
    wait(&mut harness, "both read", |app| app.jobs.iter().all(|j| j.info.is_some()));
    wait(&mut harness, "compared", |app| app.stage.is_current());
    settle(&mut harness);
    // Fails when something keeps asking for a new frame: that costs battery.
    harness.run();
    // Two parts of the first file, by the buttons.
    let first = harness.state().jobs[0].id;
    harness.state_mut().selected = Some(first);
    harness.state_mut().jobs[0].cut.trim_end = "0.5".into();
    harness.run_steps(3);
    harness.get_by_label("Keep another part").click();
    harness.run_steps(3);
    assert_eq!(harness.state().jobs[0].cut.parts(), Ok(vec![(0.0, Some(1.0))]), "touching parts are one");
    harness.state_mut().jobs[0].cut.trim_start = "1.5".into();
    harness.state_mut().jobs[0].cut.trim_end = "2".into();
    harness.run_steps(3);
    harness.get_by_label("Join all 2 files into one").click();
    harness.run_steps(3);
    harness.get_by_label("Start compression").click();
    wait(&mut harness, "joined", |app| app.batch.is_none() && app.jobs[1].status == Status::Joined);
    let one = laxy_core::media::probe(&dir.0.join("a_joined_h265.mp4")).unwrap();
    assert!((one.duration - 3.0).abs() < 0.2, "0.5 + 0.5 + 2 seconds, not {}", one.duration);
    let app = harness.state();
    assert!(matches!(app.jobs[0].status, Status::Done { from, .. } if from > app.jobs[0].info.as_ref().unwrap().size.unwrap()));
    assert_eq!(app.jobs[1].results(), [dir.0.join("a_joined_h265.mp4")]);
}

#[test]
fn the_loop_player_follows_the_settings() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let Some(a) = clip(&dir.0, "a.mp4") else { return };
    let mut harness = open(vec![a], (1240.0, 1600.0));
    wait(&mut harness, "read", |app| app.jobs[0].info.is_some());
    harness.get_by_label("gif").click();
    harness.run_steps(2);
    let frames = |app: &App| app.looping.as_ref().map_or(0, |view| view.frames());
    wait(&mut harness, "2 seconds at 15 fps", |app| frames(app) == 30);
    harness.state_mut().jobs[0].cut.gif_len = "1".into();
    harness.state_mut().jobs[0].cut.canvas.caption = "hello".into();
    wait(&mut harness, "made again, shorter", |app| frames(app) == 15);
    wait(&mut harness, "the fonts of this computer", |app| !app.fonts.is_empty());

    // Click on the picture to say which color becomes see-through.
    harness.get_by_label("edges and background").click();
    harness.run_steps(3);
    harness.get_by_label("See-through background").click();
    harness.run_steps(3);
    harness.get_by_label("Pick from the picture").click();
    harness.run_steps(3);
    let before = harness.state().settings.gif_style.clear_color;
    let middle = harness.state().looping.as_ref().unwrap().area.unwrap().center();
    drag(&mut harness, middle, middle);
    let app = harness.state();
    assert!(!app.looping.as_ref().unwrap().picking, "one click is enough");
    assert_ne!(app.settings.gif_style.clear_color, before);
    harness.get_by_label("Hide the preview").click();
    harness.run_steps(3);
    assert!(!harness.state().is_editing());
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1, "nothing is left behind");
}

/// Drag from one place to another.
fn drag(harness: &mut Harness<App>, from: Pos2, to: Pos2) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.drag_at(from);
    harness.run_steps(2);
    for part in [0.3, 0.7, 1.0] {
        harness.hover_at(from + (to - from) * part);
        harness.run_steps(2);
    }
    harness.drop_at(to);
    harness.run_steps(2);
}

#[test]
fn layers_are_added_dragged_resized_and_removed() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let Some(a) = clip(&dir.0, "a.mp4") else { return };
    let mut harness = open(vec![a], (1240.0, 1600.0));
    wait(&mut harness, "read", |app| app.jobs[0].info.is_some());
    harness.get_by_label("gif").click();
    harness.run_steps(3);
    harness.get_by_label("Text").click();
    let made = |app: &App| app.looping.as_ref().is_some_and(|view| view.frames() > 0);
    wait(&mut harness, "made with a text", made);
    let layer = |harness: &Harness<App>| harness.state().jobs[0].cut.canvas.layers[0].clone();
    assert_eq!((layer(&harness).x, layer(&harness).y), (0.5, 0.12));
    // Typing goes into the text at once, over what was there.
    harness.event(Event::Text("hi there".into()));
    harness.run_steps(3);
    assert!(matches!(layer(&harness).what, What::Text(words) if words.text == "hi there"));
    wait(&mut harness, "made with the new words", made);

    let picture = harness.state().looping.as_ref().unwrap().area.unwrap();
    assert_eq!(harness.state().config.prefs.panel, Some(430.0), "nothing pushed the settings wider");
    let spot = |x: f32, y: f32| picture.min + vec2(x, y) * picture.size();
    drag(&mut harness, spot(0.5, 0.12), spot(0.3, 0.7));
    let moved = layer(&harness);
    assert!((moved.x - 0.3).abs() < 0.01 && (moved.y - 0.7).abs() < 0.01, "{} {}", moved.x, moved.y);
    // Next to the middle it goes to the middle.
    drag(&mut harness, spot(0.3, 0.7), spot(0.5, 0.7) + vec2(3.0, 0.0));
    assert_eq!(layer(&harness).x, 0.5);

    harness.get_by_label("Hide").click();
    wait(&mut harness, "made with a cover", made);
    drag(&mut harness, spot(0.625, 0.625), spot(0.75, 0.8));
    let What::Cover { width, height, .. } = harness.state().jobs[0].cut.canvas.layers[1].what else { panic!() };
    assert!((width - 0.5).abs() < 0.02 && (height - 0.6).abs() < 0.02, "{width} {height}");
    harness.key_press(Key::Delete);
    harness.run_steps(3);
    assert_eq!(harness.state().jobs[0].cut.canvas.layers.len(), 1, "the text is still there");
    assert_eq!(harness.state().jobs.len(), 1, "and so is the file");
}

#[test]
fn photos_become_one_loop_of_any_size() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let Some(a) = clip(&dir.0, "a.mp4") else { return };
    let photo = |name: &str, color| {
        let path = dir.0.join(name);
        image::RgbImage::from_pixel(320, 240, image::Rgb(color)).save(&path).unwrap();
        path
    };
    let (red, blue) = (photo("red.png", [200, 0, 0]), photo("blue.png", [0, 0, 200]));
    let mut harness = open(vec![red, blue], (1240.0, 1600.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    harness.get_by_label("gif").click();
    harness.run_steps(3);
    harness.get_by_label("All 2 pictures become one GIF, in the order of the queue.");
    // Typing a size is all it takes.
    harness.get_all_by_label("Pixels").next().unwrap().focus();
    harness.run_steps(2);
    harness.event(Event::Text("100".into()));
    harness.run_steps(3);
    assert_eq!(harness.state().settings.gif_custom_w, "100");
    harness.get_by_label("Make GIFs").click();
    wait(&mut harness, "one GIF", |app| app.batch.is_none() && app.jobs[1].status == Status::Joined);
    let made = harness.state().jobs[0].results()[0].clone();
    let info = laxy_core::media::probe(&made).unwrap();
    assert_eq!((info.width, info.height, info.duration), (100, 75, 2.0), "{made:?}");

    // With a video next to them, photos stay out of it.
    harness.state_mut().add(&eframe::egui::Context::default(), vec![a]);
    wait(&mut harness, "read", |app| app.jobs[2].info.is_some());
    let app = harness.state();
    assert_eq!(app.jobs.iter().map(|job| app.uses(job)).collect::<Vec<_>>(), [false, false, true]);
}

#[test]
fn the_settings_can_be_dragged_wider() {
    let mut harness = open(vec![], (1240.0, 800.0));
    let before = harness.state().config.prefs.panel.unwrap();
    let edge = pos2(1240.0 - before, 400.0);
    drag(&mut harness, edge, edge - vec2(80.0, 0.0));
    let after = harness.state().config.prefs.panel.unwrap();
    assert!((after - before - 80.0).abs() < 3.0, "{before} to {after}");
}

#[test]
fn keys_only_reach_the_queue_when_nothing_else_has_the_focus() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let Some(a) = clip(&dir.0, "a.mp4") else { return };
    let mut harness = open(vec![a], (1240.0, 800.0));
    wait(&mut harness, "read", |app| app.jobs[0].info.is_some());
    harness.get_by_label("settings").click();
    harness.run_steps(3);
    harness.key_press(Key::Delete);
    harness.run_steps(3);
    assert_eq!(harness.state().jobs.len(), 1, "not from the settings page");
    harness.get_by_label("compress").click();
    harness.run_steps(3);
    harness.get_by_label("Quality").focus();
    harness.run_steps(3);
    harness.key_press(Key::Delete);
    harness.run_steps(3);
    assert_eq!(harness.state().jobs.len(), 1, "not while a slider has the focus");
}

#[test]
fn the_queue_works_with_the_keyboard() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let (Some(a), Some(b)) = (clip(&dir.0, "a.mp4"), clip(&dir.0, "b.mp4")) else { return };
    let mut harness = open(vec![a, b], (1240.0, 800.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    harness.get_by_label("settings").click();
    harness.run_steps(3);
    harness.key_press(Key::Escape);
    harness.run_steps(3);
    harness.get_by_label("Start compression");
    let ids: Vec<_> = harness.state().jobs.iter().map(|job| job.id).collect();
    // By itself it is the one that was read first.
    harness.state_mut().selected = Some(ids[0]);
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
    harness.run_steps(3);
    assert_eq!(harness.state().jobs.iter().map(|job| job.id).collect::<Vec<_>>(), [ids[1], ids[0]]);
    assert_eq!(harness.state().selected, Some(ids[0]), "it stays selected");
    // Also right after a click on a file.
    let row = harness.get_all_by_label_contains("b.mp4").find(|row| row.rect().height() > 40.0).unwrap().rect().center();
    drag(&mut harness, row, row);
    assert_eq!(harness.state().selected, Some(ids[1]));
    harness.key_press(Key::Enter);
    harness.run_steps(3);
    assert!(harness.state().batch.is_some(), "Enter starts it");
    wait(&mut harness, "done", |app| app.batch.is_none());
}

/// What is above the queue: the picture before and after, and the bar to trim.
#[test]
fn the_preview_compares_and_trims() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let Some(a) = clip(&dir.0, "a.mp4") else { return };
    let photo = dir.0.join("photo.png");
    image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([x as u8, y as u8, 90])).save(&photo).unwrap();
    let mut harness = open(vec![a, photo], (1240.0, 900.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    let ids: Vec<_> = harness.state().jobs.iter().map(|job| job.id).collect();
    harness.state_mut().selected = Some(ids[0]);
    let current = |app: &App| app.stage.is_current();
    wait(&mut harness, "compared", current);
    assert_eq!(harness.state().stage.at, 1.0, "it starts in the middle");

    let area = harness.state().stage.area.unwrap();
    drag(&mut harness, area.center(), area.center() - vec2(60.0, 0.0));
    let split = harness.state().stage.split;
    assert!((-0.3..-0.02).contains(&split), "{split}");

    // The bar goes from 8 points in to 8 points from the other side.
    let bar = |part: f32| pos2(area.left() + 8.0 + (area.width() - 16.0) * part, area.bottom() + 32.0);
    drag(&mut harness, bar(1.0), bar(0.5));
    let cut = harness.state().jobs[0].cut.clone();
    let end: f64 = cut.trim_end.parse().unwrap();
    assert!((end - 1.0).abs() < 0.06 && cut.trim_start.is_empty(), "{cut:?}");
    drag(&mut harness, bar(0.2), bar(0.25));
    assert!((harness.state().stage.at - 0.5).abs() < 0.06, "elsewhere on the bar looks around");
    harness.key_press(Key::I);
    harness.run_steps(3);
    let start: f64 = harness.state().jobs[0].cut.trim_start.parse().unwrap();
    assert!((start - 0.5).abs() < 0.06, "{start}");
    wait(&mut harness, "compared again", current);

    harness.get_by_label("images").click();
    harness.state_mut().selected = Some(ids[1]);
    wait(&mut harness, "the picture", current);
    let size = harness.state().made_size().unwrap();
    harness.state_mut().settings.img_resize = laxy_core::options::ImgResize::X05;
    wait(&mut harness, "smaller", |app| app.made_size().is_some_and(|now| now < size));
    // What is wrong with older settings can come in late, and is no news then.
    harness.state_mut().settings.img_grade.lut = Some("gone.cube".into());
    harness.run_steps(1);
    wait(&mut harness, "started", |app| app.stage.cancel().is_some());
    harness.state_mut().settings.img_grade.lut = None;
    wait(&mut harness, "the picture again", current);
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2, "nothing is left behind");

    // On a GIF, a photo goes on it and a video goes to the queue.
    harness.get_by_label("gif").click();
    harness.run_steps(3);
    let app = harness.state();
    assert!(app.takes_pictures(&["b.png".into()]) && !app.takes_pictures(&["b.png".into(), "b.mp4".into()]));
}

/// Text on a photo, next to the original, and a slanted horizon.
#[test]
fn a_photo_is_edited_and_straightened() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    if clip(&dir.0, "a.mp4").is_none() {
        return;
    }
    std::fs::remove_file(dir.0.join("a.mp4")).unwrap();
    let photo = |name: &str| {
        let path = dir.0.join(name);
        image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([x as u8, y as u8, 90])).save(&path).unwrap();
        path
    };
    let mut harness = open(vec![photo("a.png"), photo("b.png")], (1240.0, 1300.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    harness.get_by_label("images").click();
    let id = harness.state().jobs[0].id;
    harness.state_mut().selected = Some(id);
    wait(&mut harness, "compared", |app| app.stage.is_current());
    let bare = harness.state().made_size().unwrap();

    harness.get_by_label("Text").click();
    harness.run_steps(3);
    harness.event(Event::Text("hello".into()));
    harness.run_steps(3);
    assert!(harness.state().is_editing());
    wait(&mut harness, "made with the text", |app| app.made_size().is_some_and(|now| now != bare));
    let picture = harness.state().looping.as_ref().unwrap().area.unwrap();
    let spot = |x: f32, y: f32| picture.min + vec2(x, y) * picture.size();
    drag(&mut harness, spot(0.5, 0.12), spot(0.3, 0.7));
    let layer = harness.state().jobs[0].cut.canvas.layers[0].clone();
    assert!((layer.x - 0.3).abs() < 0.01 && (layer.y - 0.7).abs() < 0.01, "{} {}", layer.x, layer.y);
    assert!(harness.state().jobs[1].cut.canvas.layers.is_empty(), "the other photo has its own");
    assert_eq!(harness.state().config.prefs.panel, Some(430.0), "nothing pushed the settings wider");

    harness.get_by_label("Compare").click();
    harness.run_steps(3);
    assert!(!harness.state().is_editing());
    wait(&mut harness, "compared with the text", |app| app.stage.is_current());
    harness.get_by_label("Edit").click();
    harness.run_steps(3);
    assert!(harness.state().is_editing());

    harness.get_by_label("Crop or straighten").click();
    harness.run_steps(3);
    harness.state_mut().crop.as_mut().unwrap().turn = 5.0;
    harness.run_steps(3);
    harness.get_by_label("Use this crop").click();
    harness.run_steps(3);
    let crop = harness.state().jobs[0].crop.unwrap();
    assert!(crop.turn == 5.0 && (230..290).contains(&crop.w) && (150..190).contains(&crop.h), "{crop:?}");
    let shape = |app: &App| app.looping.as_ref().and_then(|view| view.size()).is_some();
    wait(&mut harness, "made again", shape);
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2, "nothing is left behind");
    harness.get_by_label("Convert images").click();
    wait(&mut harness, "converted", |app| app.batch.is_none() && app.jobs.iter().all(|job| matches!(job.status, Status::Done { .. })));
    let made = laxy_core::media::probe(&dir.0.join("a.webp")).unwrap();
    assert_eq!((made.width, made.height), (crop.w, crop.h));
}

/// Takes over the clipboard, so only by hand, best on a screen of its own:
/// `cargo test a_picture_is_copied -- --ignored`.
#[test]
#[ignore]
fn a_picture_is_copied() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let photo = dir.0.join("photo.png");
    image::RgbaImage::from_fn(300, 200, |x, y| image::Rgba([x as u8, y as u8, 90, if x < 150 { 0 } else { 255 }])).save(&photo).unwrap();
    let mut harness = open(vec![photo], (1240.0, 900.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    harness.get_by_label("images").click();
    harness.run_steps(3);
    harness.get_by_label("Convert images").click();
    wait(&mut harness, "converted", |app| app.batch.is_none() && matches!(app.jobs[0].status, Status::Done { .. }));
    harness.get_by_label("Copy the picture itself, to paste it in a chat or a document").click();
    harness.run_steps(3);
    let start = std::time::Instant::now();
    let copied = loop {
        harness.run_steps(1);
        match arboard::Clipboard::new().unwrap().get_image() {
            Ok(image) => break image,
            Err(problem) => assert!(start.elapsed() < Duration::from_secs(10), "{problem}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!((copied.width, copied.height), (300, 200));
    let pixel = |x: usize, y: usize| &copied.bytes[(y * 300 + x) * 4..][..4];
    assert!(pixel(20, 100)[3] == 0 && pixel(200, 100)[3] == 255 && pixel(200, 100)[0].abs_diff(200) < 12, "{:?}", pixel(200, 100));
}

/// Text on a video, for a part of it, while the bar under it still works.
#[test]
fn a_video_is_drawn_on() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let (Some(a), Some(b)) = (clip(&dir.0, "a.mp4"), clip(&dir.0, "b.mp4")) else { return };
    let mut harness = open(vec![a, b], (1240.0, 1500.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    let id = harness.state().jobs[0].id;
    harness.state_mut().selected = Some(id);
    harness.run_steps(3);
    harness.get_by_label("Text").click();
    harness.run_steps(3);
    harness.event(Event::Text("hello".into()));
    let drawn = |app: &App| app.looping.as_ref().is_some_and(|view| view.frames() == 1);
    wait(&mut harness, "drawn", drawn);
    let layer = |harness: &Harness<App>| harness.state().jobs[0].cut.film.layers[0].clone();
    assert!(matches!(&layer(&harness).what, What::Text(words) if words.text == "hello"));
    let picture = harness.state().looping.as_ref().unwrap().area.unwrap();
    let spot = |x: f32, y: f32| picture.min + vec2(x, y) * picture.size();
    drag(&mut harness, spot(0.5, 0.12), spot(0.3, 0.7));
    assert!((layer(&harness).x - 0.3).abs() < 0.01 && (layer(&harness).y - 0.7).abs() < 0.01);

    // It goes when that was said, and looking around doesn't let go of it.
    let area = harness.state().stage.area.unwrap();
    let bar = |part: f32| pos2(area.left() + 8.0 + (area.width() - 16.0) * part, area.bottom() + 32.0);
    drag(&mut harness, bar(0.6), bar(0.75));
    assert!((harness.state().stage.at - 1.5).abs() < 0.06, "{}", harness.state().stage.at);
    harness.get_by_label("Until here").click();
    harness.run_steps(3);
    assert!((layer(&harness).to.unwrap() - 1.5).abs() < 0.06 && layer(&harness).from == 0.0);
    wait(&mut harness, "drawn again", drawn);
    harness.key_press(Key::ArrowLeft);
    harness.run_steps(3);
    assert!(harness.state().stage.at > 1.4 && layer(&harness).x < 0.3, "the arrows are for the text now");

    harness.get_by_label("Compare").click();
    harness.run_steps(3);
    assert!(!harness.state().is_editing());
    wait(&mut harness, "compared", |app| app.stage.is_current());
    harness.get_by_label("Edit").click();
    harness.run_steps(3);
    assert!(harness.state().is_editing());

    // The GIF tool has a clock of its own, so nothing goes along to it.
    let app = harness.state();
    assert!(app.jobs[0].cut.canvas.layers.is_empty() && app.jobs[1].cut.film.layers.is_empty());
    harness.state_mut().settings.join = true;
    harness.run_steps(3);
    assert!(harness.state().is_editing(), "joined videos keep their own");
    let Some(What::Text(words)) = harness.state_mut().jobs[0].cut.film.layers.first_mut().map(|layer| &mut layer.what) else { panic!() };
    (words.text, words.color, words.size) = ("████".into(), [255, 0, 255], 0.5);
    harness.get_by_label("Start compression").click();
    wait(&mut harness, "converted", |app| app.batch.is_none() && matches!(app.jobs[0].status, Status::Done { .. }));
    let file = harness.state().jobs[0].results()[0].clone();
    let pink = |at: f64| {
        let frame = image::load_from_memory(&laxy_core::media::frame_png(&file, None, at, None).unwrap()).unwrap().into_rgb8();
        let [r, g, b] = frame.get_pixel((0.29 * 320.0) as u32, (0.7 * 180.0) as u32).0;
        r > 200 && g < 60 && b > 200
    };
    assert!(pink(1.0) && !pink(1.8) && !pink(3.0), "only there, and only in the first of the two");
}

#[test]
fn settings_change_the_window_and_go_back() {
    let mut harness = open(vec![], (1240.0, 1100.0));
    harness.get_by_label("settings").click();
    harness.run_steps(3);
    let accent = |harness: &Harness<App>| crate::theme::Palette::of(&harness.ctx).accent;
    let purple = accent(&harness);
    harness.get_by_label("Color").focus();
    harness.run_steps(2);
    harness.key_press(Key::ArrowRight);
    harness.run_steps(3);
    assert_eq!(harness.state().config.prefs.hue, laxy_core::config::PURPLE + 3.0);
    assert_ne!(accent(&harness), purple);
    harness.get_by_label("Large").click();
    harness.run_steps(3);
    assert_eq!(harness.ctx.zoom_factor(), 1.15);
    harness.state_mut().settings.crf = 33;
    harness.state_mut().config.presets.insert("mine".into(), Default::default());
    harness.get_by_label("Reset everything").click();
    harness.run_steps(5);
    harness.get_by_label("Reset").click();
    harness.run_steps(5);
    assert_eq!((harness.ctx.zoom_factor(), accent(&harness)), (1.0, purple));
    let app = harness.state();
    assert_ne!(app.settings.crf, 33);
    assert_eq!(app.config.presets.len(), 1, "presets stay");
}

fn sound(folder: &Path, name: &str, wave: &str, seconds: f64) -> Option<PathBuf> {
    let file = folder.join(name);
    let mut cmd = tools::command(tools::path("ffmpeg"));
    cmd.args(["-v", "error", "-f", "lavfi", "-i", &format!("aevalsrc='{wave}':s=48000:d={seconds}")]).arg(&file);
    cmd.status().is_ok_and(|s| s.success()).then_some(file)
}

/// Wait until the whole mix is there.
fn settle_mix(harness: &mut Harness<App>, seconds: f64) {
    wait(harness, &format!("a mix of {seconds} s"), |app| {
        app.mixer.sound.as_ref().is_some_and(|sound| sound.has(f64::MAX) && (sound.seconds() - seconds).abs() < 0.2)
    });
}

/// The audio editor, by the mouse and the keyboard, up to a file.
#[test]
fn clips_are_moved_split_played_and_exported() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    // Skipped without ffmpeg.
    let Some(voice) = sound(&dir.0, "voice.wav", "0.3*sin(2*PI*300*t)", 20.0) else { return };
    let boom = sound(&dir.0, "boom.wav", "0.9*exp(-3*t)*sin(2*PI*80*t)", 3.0).unwrap();
    let mut harness = open(vec![voice, boom], (1240.0, 800.0));
    wait(&mut harness, "both read", |app| app.jobs.iter().all(|j| j.info.is_some()));
    harness.get_by_label("audio").click();
    harness.run();
    harness.get_by_label("Editor").click();
    settle_mix(&mut harness, 20.0);
    harness.run();
    let boom = |harness: &Harness<App>| harness.query_by_label("boom.wav at 0:00").is_some();
    assert!(boom(&harness), "the queue came along");
    // From its own track to the one above, and to the right.
    let from = harness.get_by_label("boom.wav at 0:00").rect().center();
    drag(&mut harness, from, from + vec2(420.0, -82.0));
    assert!(!boom(&harness), "it moved");
    settle_mix(&mut harness, 20.0);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run();
    assert!(boom(&harness), "one step back is the whole drag");
    settle_mix(&mut harness, 20.0);

    let clips = |harness: &Harness<App>| harness.query_all_by_label_contains("voice.wav at").count();
    harness.get_by_label("voice.wav at 0:00").click();
    harness.state_mut().mixer.at = 8.0;
    harness.run();
    harness.key_press(Key::S);
    harness.run();
    assert_eq!(clips(&harness), 2, "split where the line is");
    harness.key_press(Key::Delete);
    harness.run();
    assert_eq!(clips(&harness), 1);
    settle_mix(&mut harness, 8.0);

    harness.get_by_label("Add effect").click();
    harness.run();
    harness.get_by_label("Chorus").click();
    harness.run();
    assert!(harness.query_by_label("Chorus on").is_some());
    let wide = harness.state().config.prefs.panel;
    harness.run_steps(60);
    assert_eq!(harness.state().config.prefs.panel, wide, "the panel doesn't grow by itself");
    assert_eq!(wide, Some(430.0));

    // It plays until the end, and stops asking for frames then.
    harness.key_press(Key::Escape);
    harness.run_steps(3);
    harness.state_mut().mixer.at = 7.0;
    settle_mix(&mut harness, 8.0);
    harness.get_by_label("Play (Space)").click();
    harness.run_steps(30);
    let at = harness.state().mixer.at;
    assert!(harness.query_by_label("Pause (Space)").is_some() && (7.3..7.7).contains(&at), "{at}");
    harness.run_steps(60);
    harness.run();
    assert!(harness.query_by_label("Play (Space)").is_some() && harness.state().mixer.at == 8.0);

    // Closing the app would lose the tracks, so it asks first.
    harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
    harness.run_steps(1);
    harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().events.clear();
    harness.run_steps(3);
    harness.get_by_label("All your progress in the audio editor will be lost.");
    if let Some((shots, _)) = shot_folders() {
        shoot(&mut harness, &shots, "closing");
    }
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(harness.state().ask.is_none() && !harness.state().mixer.is_empty());
    harness.get_by_label("Export the mix").click();
    harness.run_steps(2);
    // A file that comes in now has nothing to do with that.
    harness.state_mut().open_tool(Tool::Compress);
    let ctx = harness.ctx.clone();
    harness.state_mut().add(&ctx, vec![clip(&dir.0, "later.mp4").unwrap()]);
    harness.state_mut().open_tool(Tool::Audio);
    let file = dir.0.join("voice_mix.mp3");
    wait(&mut harness, "the file", |app| app.batch.is_none() && file.exists());
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    assert!(harness.state().jobs.iter().all(|job| matches!(job.status, Status::Ready)));
    assert!((laxy_core::media::probe(&file).unwrap().duration - 8.0).abs() < 0.1);
    harness.run_steps(2);
    harness.get_by_label("Back to the queue").click();
    harness.run();
    assert!(harness.query_by_label("Extract audio").is_some());
}

/// Songs have names that are wider than the panel.
#[test]
fn a_long_name_stays_inside_the_panel() {
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let name = "Somebody +81 feat. SOMEBODY ELSE - A SONG WITH A NAME (Official MV) [Theme for A LONG SERIES].wav";
    let Some(song) = sound(&dir.0, name, "0.3*sin(2*PI*300*t)", 5.0) else { return };
    let mut harness = open(vec![], (1240.0, 800.0));
    harness.get_by_label("audio").click();
    harness.run();
    harness.get_by_label("Editor").click();
    harness.run();
    let ctx = harness.ctx.clone();
    harness.state_mut().add(&ctx, vec![song]);
    settle_mix(&mut harness, 5.0);
    harness.run_steps(60);
    assert_eq!(harness.state().config.prefs.panel, Some(430.0));
    let button = harness.get_by_label("Add effect").rect();
    assert!((810.0..840.0).contains(&button.left()), "{button:?}");
    if let Some((shots, _)) = shot_folders() {
        shoot(&mut harness, &shots, "mixer_long");
    }
}

fn shot_folders() -> Option<(PathBuf, PathBuf)> {
    Some((std::env::var_os("SHOTS")?.into(), std::env::var_os("MEDIA")?.into()))
}

fn shoot(harness: &mut Harness<App>, folder: &Path, name: &str) {
    let image = harness.render().expect("no graphics to render with");
    image.save(folder.join(format!("{name}.png"))).unwrap();
}

#[test]
fn shots() {
    let Some((shots, media)) = shot_folders() else { return };
    let shoot = |harness: &mut Harness<App>, name: &str| shoot(harness, &shots, name);

    let mut empty = open(vec![], (1240.0, 800.0));
    settle(&mut empty);
    shoot(&mut empty, "empty");

    let mut harness = open(vec![media.clone()], (1240.0, 800.0));
    // The clip in there is all noise, which takes its time.
    harness.state_mut().settings.preset = laxy_core::options::Preset::Ultrafast;
    settle_stage(&mut harness);
    shoot(&mut harness, "compress");
    for tool in ["gif", "images", "audio", "download", "settings"] {
        harness.get_by_label(tool).click();
        harness.run_steps(3);
        settle_stage(&mut harness);
        shoot(&mut harness, tool);
    }
    harness.get_by_label("compress").click();
    settle(&mut harness);
    // Not by a click: it is below the edge, where a click hits the main button.
    harness.state_mut().settings.advanced = true;
    settle(&mut harness);
    shoot(&mut harness, "advanced");
    harness.state_mut().settings.advanced = false;
    harness.get_by_label("settings").click();
    settle(&mut harness);
    crate::theme::apply(&harness.ctx, 155.0);
    harness.get_by_label("compress").click();
    harness.run_steps(3);
    settle_stage(&mut harness);
    shoot(&mut harness, "green");
    crate::theme::apply(&harness.ctx, laxy_core::config::PURPLE);
    settle(&mut harness);
    harness.get_by_label("Presets").click();
    harness.run_steps(20);
    shoot(&mut harness, "presets");
    harness.key_press(Key::Escape);
    harness.run_steps(5);
    let id = harness.state().selected.unwrap();
    harness.state_mut().edit_crop(id);
    settle(&mut harness);
    shoot(&mut harness, "crop");
    harness.state_mut().finish_crop(true);
    harness.run_steps(5);
    harness.get_by_label("Target size").click();
    let out = Scratch::new(&std::env::temp_dir()).unwrap();
    harness.state_mut().settings.outdir = out.0.to_string_lossy().into_owned();
    harness.get_by_label("Start compression").click();
    wait(&mut harness, "halfway", |app| app.batch.as_ref().is_none_or(|b| b.overall() > 0.4));
    shoot(&mut harness, "running");
    wait(&mut harness, "done", |app| app.batch.is_none());
    harness.run_steps(10);
    shoot(&mut harness, "done");
    harness.get_by_label("Start compression").click();
    harness.run_steps(20);
    shoot(&mut harness, "question");
    harness.get_by_label("Cancel").click();
    harness.run_steps(20);
    harness.input_mut().hovered_files = vec![HoveredFile::default()];
    harness.run_steps(30);
    shoot(&mut harness, "drop");
    harness.event(Event::PointerGone);

}

/// The same for joining, parts, track names and the loop player.
#[test]
fn shots_of_more() {
    let Some((shots, media)) = shot_folders() else { return };
    let shoot = |harness: &mut Harness<App>, name: &str| shoot(harness, &shots, name);
    let mut tall = open(vec![media], (1240.0, 1500.0));
    settle(&mut tall);
    let long = |j: &crate::app::Job| j.info.as_ref().is_some_and(|i| i.duration > 8.0 && i.width > 0);
    let at = tall.state().jobs.iter().position(long).unwrap();
    let id = tall.state().jobs[at].id;
    tall.state_mut().selected = Some(id);
    tall.state_mut().settings.advanced = true;
    tall.state_mut().settings.preset = laxy_core::options::Preset::Ultrafast;
    tall.state_mut().settings.join = true;
    tall.state_mut().settings.goal = laxy_core::options::Goal::Target;
    tall.state_mut().settings.size = "20".into();
    let part = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    tall.state_mut().jobs[at].cut.keep = vec![part("0.5", "2"), part("6", "7.5")];
    (tall.state_mut().jobs[at].cut.trim_start, tall.state_mut().jobs[at].cut.trim_end) = part("3", "4");
    settle_stage(&mut tall);
    shoot(&mut tall, "join");
    tall.get_by_label("gif").click();
    tall.state_mut().selected = Some(id);
    let s = &mut tall.state_mut().settings;
    (s.gif_direction, s.gif_max) = (laxy_core::options::GifDirection::Seamless, laxy_core::options::ImgMax::Mb1);
    s.join = false;
    tall.run_steps(3);
    settle_stage(&mut tall);
    shoot(&mut tall, "gif_tall");
    let photo = tall.state().jobs.iter().find(|j| j.info.as_ref().is_some_and(|i| i.still)).unwrap().path.clone();
    let words = |text: &str| What::Text(Words { text: text.into(), ..Default::default() });
    let cover = What::Cover { how: Cover::Pixels, width: 0.2, height: 0.3, strength: 0.4, color: [0; 3] };
    tall.state_mut().add_layer(cover);
    tall.state_mut().add_layer(What::Picture { path: photo, width: 0.25 });
    tall.state_mut().add_layer(words("when it compiles"));
    tall.state_mut().add_layer(words("on the first try"));
    let layers = &mut tall.state_mut().jobs[at].cut.canvas.layers;
    (layers[0].x, layers[0].y) = (0.2, 0.6);
    (layers[1].x, layers[1].turn) = (0.8, -12.0);
    let made = |app: &App| app.looping.as_ref().is_some_and(|view| view.frames() > 0);
    wait(&mut tall, "loop", made);
    tall.run_steps(10);
    shoot(&mut tall, "loop");
    // The same drawn live: these two pictures have to look alike.
    tall.state_mut().looping.as_mut().unwrap().live = true;
    tall.run_steps(3);
    shoot(&mut tall, "loop_live");
}

#[test]
fn shots_of_a_normal_window() {
    let Some((shots, media)) = shot_folders() else { return };
    let shoot = |harness: &mut Harness<App>, name: &str| shoot(harness, &shots, name);
    let mut normal = open(vec![media.clone()], (1240.0, 800.0));
    settle(&mut normal);
    normal.get_by_label("gif").click();
    let long = |j: &&crate::app::Job| j.info.as_ref().is_some_and(|i| i.duration > 8.0 && i.width > 0);
    let id = normal.state().jobs.iter().find(long).unwrap().id;
    normal.state_mut().selected = Some(id);
    normal.run_steps(3);
    normal.state_mut().add_layer(What::Cover {
        how: Cover::Blur, width: 0.2, height: 0.3, strength: 0.4, color: [0; 3],
    });
    wait(&mut normal, "loop", |app| app.looping.as_ref().is_some_and(|view| view.frames() > 0));
    normal.run_steps(10);
    shoot(&mut normal, "loop_normal");

    let mut small = open(vec![media], (980.0, 620.0));
    small.state_mut().settings.preset = laxy_core::options::Preset::Ultrafast;
    settle_stage(&mut small);
    shoot(&mut small, "small");
}

#[test]
fn shots_of_a_styled_loop() {
    let Some((shots, media)) = shot_folders() else { return };
    let mut tall = open(vec![media.join("holiday photo.jpg"), media.join("phone video.mov")], (1240.0, 1900.0));
    wait(&mut tall, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    tall.get_by_label("gif").click();
    tall.run_steps(3);
    let app = tall.state_mut();
    app.settings.join = true;
    app.settings.cut.canvas.caption = "both in one, with a caption that is long enough for two lines".into();
    app.settings.gif_size = laxy_core::options::GifSize::Custom;
    (app.settings.gif_custom_w, app.settings.gif_custom_h) = ("400".into(), "300".into());
    app.settings.gif_fit = laxy_core::options::GifFit::Bars;
    let style = &mut app.settings.gif_style;
    (style.corners, style.border, style.pause) = (0.2, 0.2, 1.0);
    app.add_layer(What::Text(Words { text: "hello\n旅行 🎉".into(), size: 0.2, ..Default::default() }));
    tall.run_steps(3);
    for fold in ["start and end", "colors", "edges and background"] {
        tall.get_by_label(fold).click();
        tall.run_steps(3);
    }
    wait(&mut tall, "loop", |app| app.looping.as_ref().is_some_and(|view| view.frames() > 0));
    tall.run_steps(20);
    shoot(&mut tall, &shots, "loop_styled");
    tall.state_mut().looping.as_mut().unwrap().live = true;
    tall.run_steps(3);
    shoot(&mut tall, &shots, "loop_styled_live");
}

#[test]
fn shots_of_colors() {
    let Some((shots, media)) = shot_folders() else { return };
    let mut tall = open(vec![media.join("holiday photo.jpg")], (1240.0, 1650.0));
    wait(&mut tall, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    tall.get_by_label("images").click();
    tall.run_steps(3);
    tall.get_by_label("colors").click();
    let grade = &mut tall.state_mut().settings.img_grade;
    (grade.look, grade.contrast, grade.vignette) = (laxy_core::options::Look::Teal, 0.3, true);
    grade.lut = Some("a style from the internet.cube".into());
    tall.run_steps(3);
    tall.get_by_label("Remove the LUT").click();
    tall.run_steps(3);
    settle_stage(&mut tall);
    shoot(&mut tall, &shots, "colors");
    tall.get_by_label("Back to the original colors").click();
    tall.run_steps(3);
    assert_eq!(tall.state().settings.img_grade, Default::default());
}

/// The pictures in `docs/`, made with a clip of Big Buck Bunny in MEDIA.
/// Something that looks like music, a voice and an effect.
fn studio(folder: &Path) -> Vec<PathBuf> {
    let voice = "0.7*sin(2*PI*220*t)*pow(sin(PI*mod(t*2.7,1)),2)*(0.4+0.6*sin(floor(t*2.7)*12.9))*lt(mod(t,5.5),4.6)";
    let song = "(0.3+0.35*gt(t,8))*(sin(2*PI*110*t)*exp(-5*mod(t*2,1))+0.3*(random(0)*2-1))";
    let boom = "0.95*exp(-1.6*t)*sin(2*PI*60*t)";
    let files = [("late night.mp3", song, 48.0), ("voice take 2.wav", voice, 26.0), ("boom.wav", boom, 3.0)];
    files.into_iter().filter_map(|(name, wave, seconds)| sound(folder, name, wave, seconds)).collect()
}

/// Put the files of `studio` in their places, with effects on the voice.
fn mix_a_little(harness: &mut Harness<App>) {
    settle_mix(harness, 48.0);
    settle(harness);
    let voice = harness.get_by_label("voice take 2.wav at 0:00").rect();
    drag(harness, voice.center(), voice.center() + vec2(60.0, 0.0));
    let boom = harness.get_by_label("boom.wav at 0:00").rect();
    drag(harness, boom.center(), boom.center() + vec2(240.0, 0.0));
    settle_mix(harness, 48.0);
    harness.get_by_label("Track voice take 2").click();
    harness.state_mut().mixer.at = 14.0;
    harness.run_steps(5);
    harness.get_by_label("Presets").click();
    harness.run_steps(5);
    harness.get_by_label("Clearer voice").click();
    settle_mix(harness, 48.0);
    settle(harness);
}

#[test]
fn shots_of_the_mixer() {
    let Some((shots, _)) = shot_folders() else { return };
    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let files = studio(&dir.0);
    for (name, size) in [("mixer", (1440.0, 900.0)), ("mixer_small", (980.0, 620.0))] {
        let mut harness = open(vec![], size);
        harness.get_by_label("audio").click();
        harness.run();
        harness.get_by_label("Editor").click();
        settle(&mut harness);
        shoot(&mut harness, &shots, &format!("{name}_empty"));
        let ctx = harness.ctx.clone();
        harness.state_mut().add(&ctx, files.clone());
        mix_a_little(&mut harness);
        shoot(&mut harness, &shots, name);
        harness.get_by_label("Track mix").click();
        harness.run_steps(5);
        harness.get_by_label("Play (Space)").click();
        harness.run_steps(20);
        shoot(&mut harness, &shots, &format!("{name}_mix"));
    }
}

#[test]
fn shots_of_a_photo() {
    let Some((shots, media)) = shot_folders() else { return };
    let photo = media.join("lake at dusk.jpg");
    if !photo.exists() {
        return;
    }
    for (name, size) in [("photo", (1440.0, 900.0)), ("photo_small", (1024.0, 700.0))] {
        let mut harness = open(vec![photo.clone()], size);
        wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
        harness.get_by_label("images").click();
        harness.run_steps(3);
        settle_stage(&mut harness);
        shoot(&mut harness, &shots, name);
        let app = harness.state_mut();
        app.add_layer(What::Picture { path: media.join("smile.png"), width: 0.15 });
        app.add_layer(What::Text(Words { text: "greetings from the lake".into(), ..Default::default() }));
        app.settings.img_denoise = 0.5;
        app.settings.img_corners = 0.2;
        app.settings.img_border = 0.3;
        harness.run_steps(3);
        wait(&mut harness, "made", |app| app.made_size().is_some());
        harness.run_steps(3);
        shoot(&mut harness, &shots, &format!("{name}_edited"));
        harness.get_by_label("Compare").click();
        harness.run_steps(3);
        settle_stage(&mut harness);
        shoot(&mut harness, &shots, &format!("{name}_compared"));
        let id = harness.state().jobs[0].id;
        harness.state_mut().edit_crop(id);
        harness.state_mut().crop.as_mut().unwrap().turn = -4.0;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            harness.run_steps(1);
        }
        shoot(&mut harness, &shots, &format!("{name}_crop"));
    }
}

#[test]
fn shots_of_a_video() {
    let Some((shots, media)) = shot_folders() else { return };
    let film = media.join("Big Buck Bunny.mp4");
    if !film.exists() {
        return;
    }
    for (name, size) in [("video", (1440.0, 1380.0)), ("video_small", (1024.0, 700.0))] {
        let mut harness = open(vec![film.clone()], size);
        wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
        settle_stage(&mut harness);
        let app = harness.state_mut();
        let face = What::Cover { how: Cover::Pixels, width: 0.2, height: 0.3, strength: 0.4, color: [0; 3] };
        app.add_layer(face);
        app.add_layer(What::Text(Words { text: "laxy.nl".into(), size: 0.1, ..Default::default() }));
        let layers = &mut app.jobs[0].cut.film.layers;
        (layers[0].x, layers[0].y) = (0.45, 0.3);
        (layers[1].x, layers[1].y, layers[1].from, layers[1].to) = (0.86, 0.9, 2.0, Some(6.0));
        harness.run_steps(3);
        wait(&mut harness, "drawn", |app| app.looping.as_ref().is_some_and(|view| view.frames() == 1));
        settle(&mut harness);
        shoot(&mut harness, &shots, name);
        harness.get_by_label("Compare").click();
        harness.run_steps(3);
        settle_stage(&mut harness);
        shoot(&mut harness, &shots, &format!("{name}_compared"));
    }
}

#[test]
fn shots_for_the_readme() {
    let Some((shots, media)) = shot_folders() else { return };
    let film = media.join("Big Buck Bunny.mp4");
    if !film.exists() {
        return;
    }
    let mut harness = open(vec![media], (1240.0, 860.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    let id = harness.state().jobs.iter().find(|job| job.path == film).unwrap().id;
    harness.state_mut().selected = Some(id);
    settle_stage(&mut harness);
    shoot(&mut harness, &shots, "compress");
    harness.get_by_label("gif").click();
    harness.run_steps(3);
    let app = harness.state_mut();
    let cut = &mut app.jobs.iter_mut().find(|job| job.id == id).unwrap().cut;
    (cut.gif_start, cut.gif_len) = ("1".into(), "2.5".into());
    app.add_layer(What::Text(Words { text: "WAIT, IT'S DUE TODAY?".into(), ..Default::default() }));
    settle_stage(&mut harness);
    shoot(&mut harness, &shots, "gif");

    let dir = Scratch::new(&std::env::temp_dir()).unwrap();
    let photo = dir.0.join("caught.png");
    std::fs::write(&photo, laxy_core::media::frame_png(&film, None, 4.0, None).unwrap()).unwrap();
    let mut harness = open(vec![photo], (1240.0, 860.0));
    wait(&mut harness, "read", |app| app.jobs.iter().all(|job| job.info.is_some()));
    harness.get_by_label("images").click();
    harness.run_steps(3);
    let app = harness.state_mut();
    app.add_layer(What::Text(Words { text: "PLEASE KNOCK FIRST".into(), ..Default::default() }));
    (app.settings.img_corners, app.settings.img_border) = (0.12, 0.25);
    harness.run_steps(3);
    wait(&mut harness, "made", |app| app.made_size().is_some());
    settle(&mut harness);
    shoot(&mut harness, &shots, "images");

    let mut harness = open(vec![], (1240.0, 860.0));
    harness.get_by_label("audio").click();
    harness.run();
    harness.get_by_label("Editor").click();
    harness.run_steps(3);
    let ctx = harness.ctx.clone();
    harness.state_mut().add(&ctx, studio(&dir.0));
    mix_a_little(&mut harness);
    shoot(&mut harness, &shots, "audio");
}
