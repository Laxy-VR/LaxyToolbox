//! One module per tool. To add one: write its module with a `PAGE`, then list
//! it in `laxy_core::options::Tool` and in `page` below.

mod audio;
mod compress;
mod download;
mod gif;
mod images;

use crate::app::{Action, Job};
use crate::loops::LoopView;
use crate::theme::Icon;
use crate::widgets::Weight;
use crate::work::{Previews, Slot};
use crate::{theme, widgets};
use eframe::egui::*;
use laxy_core::grade::Grade;
use laxy_core::layers::Canvas;
use laxy_core::options::{AudioTrack, Choice, Hardware, Tool};
use laxy_core::settings::{Cut, Settings};
use laxy_core::text::{exact_clock, parse_time};
use laxy_core::tools::Gpu;

pub struct Page {
    /// Shown in the sidebar and as the path in the header.
    pub name: &'static str,
    pub icon: Icon,
    /// What the main button says.
    pub action: &'static str,
    /// Whether this tool does anything with a file.
    pub accepts: fn(&Job) -> bool,
    pub settings: fn(&mut Ui, &mut Cx),
}

pub fn page(tool: Tool) -> &'static Page {
    match tool {
        Tool::Compress => &compress::PAGE,
        Tool::Gif => &gif::PAGE,
        Tool::Images => &images::PAGE,
        Tool::Audio => &audio::PAGE,
        Tool::Download => &download::PAGE,
    }
}

/// What a tool's settings can see and change.
pub struct Cx<'a> {
    pub s: &'a mut Settings,
    /// Which part of the selected file to use, or of every file.
    pub cut: &'a mut Cut,
    pub same_cut: &'a mut bool,
    /// The selected file, when this tool can use it.
    pub job: Option<&'a Job>,
    /// There is more than one file in the queue.
    pub several: bool,
    /// The names of the audio tracks, when there is more than one. They can be
    /// empty.
    pub tracks: &'a [String],
    /// How many files the open tool can work on.
    pub usable: usize,
    /// They are all photos, for the GIF tool.
    pub photos: bool,
    /// They become one file.
    pub joined: bool,
    /// What is on the loop, and which layer of it is selected.
    pub canvas: &'a mut Canvas,
    pub layer: &'a mut Option<u32>,
    pub fonts: &'a [String],
    pub gpus: &'a [Gpu],
    pub gpus_pending: bool,
    /// A sample is being made.
    pub sampling: bool,
    /// The preview above the queue is on, which has frames and a range of its own.
    pub staged: bool,
    /// The loop editor, when it shows.
    pub editor: Option<&'a mut LoopView>,
    pub previews: &'a mut Previews,
    pub url: &'a mut String,
    /// Set this to have the app do something.
    pub action: &'a mut Option<Action>,
}

impl Cx<'_> {
    /// What this computer can really encode the chosen codec on.
    fn hardware(&self) -> Vec<Hardware> {
        let chosen = self.s.hardware;
        let works = |hw: Hardware| self.gpus.iter().any(|g| g.hardware == hw && g.codecs.contains(&self.s.codec));
        // Until the cards have been tried, believe what a preset says.
        let offered = |hw: &Hardware| {
            *hw == Hardware::Cpu || works(*hw) || self.gpus_pending && *hw == chosen
        };
        Hardware::ALL.iter().copied().filter(offered).collect()
    }
}

/// Seconds as short as they can be written: 5 or 12.3.
fn seconds_text(seconds: f64) -> String {
    format!("{seconds:.1}").trim_end_matches(".0").to_owned()
}

fn percent(value: f64) -> String {
    format!("{:.0}%", value * 100.0)
}

fn degrees(value: f64) -> String {
    format!("{value:.0}°")
}

/// Color grading, for loops and pictures.
fn colors(ui: &mut Ui, grade: &mut Grade, action: &mut Option<Action>) {
    widgets::menu(ui, "Look", &mut grade.look, true, "A quick start. The sliders work on top of it.");
    let slider = |ui: &mut Ui, name, value: &mut f64, low, tip| {
        widgets::amount(ui, name, value, low..=1.0, 0.0, percent, true, tip);
    };
    slider(ui, "Brightness", &mut grade.brightness, -1.0, "");
    slider(ui, "Contrast", &mut grade.contrast, -1.0, "");
    slider(ui, "Shadows", &mut grade.shadows, -1.0, "Only the dark parts, lighter or darker.");
    slider(ui, "Highlights", &mut grade.highlights, -1.0, "Only the light parts, lighter or darker.");
    slider(ui, "Fade", &mut grade.fade, 0.0, "Turns black into dark gray, like old film.");
    slider(ui, "Warmth", &mut grade.warmth, -1.0, "To the right is orange, to the left is blue.");
    slider(ui, "Tint", &mut grade.tint, -1.0, "To the right is magenta, to the left is green.");
    slider(ui, "Saturation", &mut grade.saturation, -1.0, "");
    let tip = "Moves every color around the color wheel.";
    widgets::amount(ui, "Hue", &mut grade.hue, -180.0..=180.0, 0.0, degrees, true, tip);
    for (name, (color, much), tip) in [
        ("In the dark", &mut grade.dark, "Gives the dark parts a color of their own. Teal here and orange below is the look of many films."),
        ("In the light", &mut grade.light, "Gives the light parts a color of their own."),
    ] {
        widgets::row(ui, name, |ui, label| {
            ui.color_edit_button_srgb(color).labelled_by(label);
            let width = ui.available_width() - 52.0;
            let response = widgets::slider_style(ui, width, Slider::new(much, 0.0..=1.0).show_value(false));
            ui.label(RichText::new(percent(*much)).font(theme::mono(12.5)));
            if response.double_clicked() {
                *much = 0.0;
            }
            response.labelled_by(label)
        })
        .on_hover_text(tip);
    }
    slider(ui, "Sharpness", &mut grade.sharpness, -1.0, "To the left is a blur.");
    widgets::check(ui, &mut grade.vignette, "Dark corners", true, "");
    widgets::row(ui, "LUT", |ui, _| {
        let name = grade.lut.as_deref().map(crate::app::file_name);
        let button = widgets::button(ui, None, if name.is_some() { "Another" } else { "Choose a file" }, Weight::Normal);
        if button.clicked() {
            *action = Some(Action::PickLut);
        }
        if let Some(name) = name {
            if widgets::icon_button(ui, Icon::Close, "Remove the LUT").clicked() {
                grade.lut = None;
            }
            ui.add(Label::new(RichText::new(name).font(theme::mono(12.0))).truncate());
        }
        button
    })
    .on_hover_text("A .cube file with a color style from a video editor or the internet.");
    if *grade != Grade::default() && widgets::button(ui, None, "Back to the original colors", Weight::Normal).clicked() {
        *grade = Grade::default();
    }
}

/// Any width and height. While nothing is `typed` the fields say what it will
/// be `now`, and typing in one is all it takes: then this is true.
fn pixels(ui: &mut Ui, typed: bool, w: &mut String, h: &mut String, now: Option<(u32, u32)>) -> bool {
    let hint = |side: Option<u32>| side.map_or("auto".into(), |side| side.to_string());
    let hints = (hint(now.map(|n| n.0)), hint(now.map(|n| n.1)));
    let mut new = if typed { (w.clone(), h.clone()) } else { Default::default() };
    widgets::row(ui, "Pixels", |ui, label| {
        let across = widgets::field(ui, &mut new.0, &hints.0, 64.0, label);
        ui.label("×");
        across | widgets::field(ui, &mut new.1, &hints.1, 64.0, label)
    })
    .on_hover_text("Type any width or height. Leave one empty and it follows the shape of the picture.");
    let started = !typed && new != Default::default();
    if typed || started {
        (*w, *h) = new;
    }
    started
}

/// First and last frame of a range, side by side.
fn frame_pair(ui: &mut Ui, cx: &mut Cx, start: f64, end: f64) {
    let Some(job) = cx.job.filter(|j| j.info.as_ref().is_some_and(|i| i.width > 0)) else { return };
    let p = theme::Palette::of(ui.ctx());
    // The very last frame often can't be read, so stop just short of it.
    let frames = [(Slot::Start, start, "start"), (Slot::End, (end - 0.1).max(start), "end")];
    ui.columns(2, |columns| {
        for (ui, (slot, at, name)) in columns.iter_mut().zip(frames) {
            let tiles = job.info.as_ref().and_then(|i| i.tile_group);
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::hover());
            ui.painter().rect_filled(rect, 7.0, p.ground);
            if let Some(texture) = cx.previews.frame(slot, &job.path, tiles, at) {
                fit_image(ui.painter(), rect, &texture, 7.0);
            }
            let text = format!("{name} {}", laxy_core::text::clock(at));
            widgets::tag(ui.painter(), rect.left_bottom() + vec2(4.0, -4.0), Align2::LEFT_BOTTOM, text);
            let corner = Rect::from_min_size(rect.right_top() + vec2(-32.0, 4.0), Vec2::splat(28.0));
            ui.painter().rect_filled(corner, 7.0, Color32::from_black_alpha(120));
            let id = ui.scope_id().with(("save", name));
            let save = widgets::icon_button_at(ui, corner, id, Icon::Download, "Save this frame as a picture");
            if save.clicked() {
                *cx.action = Some(Action::SaveFrame(at));
            }
        }
    });
}

/// The largest area of this shape inside `rect`, centered. A small picture is
/// made larger, but not without end.
pub fn fitted(rect: Rect, size: Vec2) -> Rect {
    let scale = (rect.width() / size.x).min(rect.height() / size.y).min(4.0);
    Rect::from_center_size(rect.center(), size * scale)
}

/// The whole picture inside `rect`, centered.
pub fn fit_image(painter: &Painter, rect: Rect, texture: &TextureHandle, radius: f32) {
    let area = fitted(rect, texture.resolution_vec2());
    let shape = epaint::RectShape::filled(area, radius, Color32::WHITE);
    painter.add(shape.with_texture(texture.id(), widgets::WHOLE));
}

/// Whether there is a range to set: with one each, a file has to be selected.
fn has_range(ui: &mut Ui, cx: &mut Cx) -> bool {
    if cx.several || *cx.same_cut {
        let tip = if cx.s.tool == Tool::Audio {
            "Off: every file has its own range, and you set it for the selected one."
        } else {
            "Off: every file has its own range, and its own text and stickers. On: all of them get the \
             same, like your name in a corner."
        };
        widgets::check(ui, cx.same_cut, "Same for every file", true, tip);
    }
    let ready = *cx.same_cut || cx.job.is_some();
    if !ready {
        let ink = theme::Palette::of(ui.ctx()).ink_3;
        ui.label(RichText::new("Add or select a file first.").size(12.5).color(ink));
    }
    ready
}

/// A box drawn on the picture of the selected file.
fn crop(ui: &mut Ui, cx: &mut Cx, enabled: bool) {
    let Some(job) = cx.job.filter(|j| j.info.as_ref().is_some_and(|i| i.width > 0)) else { return };
    let ink = theme::Palette::of(ui.ctx()).ink_2;
    widgets::row(ui, "Crop box", |ui, _| {
        let text = if job.crop.is_some() { "Change" } else { "Crop or straighten" };
        let button = |ui: &mut Ui, text| {
            ui.add_enabled_ui(enabled, |ui| widgets::button(ui, None, text, Weight::Normal)).inner
        };
        let draw = button(ui, text);
        if draw.clicked() {
            *cx.action = Some(Action::Crop);
        }
        if let Some(c) = job.crop {
            if button(ui, "Clear").clicked() {
                *cx.action = Some(Action::ClearCrop);
            }
            ui.label(RichText::new(format!("{}×{}", c.w, c.h)).font(theme::mono(12.5)).color(ink));
        }
        draw
    })
    .on_hover_text("Only for the selected file.");
}

/// Which audio track, by the names the recorder gave them.
fn track(ui: &mut Ui, label: &str, value: &mut AudioTrack, tracks: &[String], enabled: bool) {
    if tracks.len() < 2 {
        return;
    }
    let exists = |t: &AudioTrack| t.index().is_none_or(|i| (i as usize) < tracks.len());
    let options: Vec<_> = AudioTrack::ALL.iter().copied().filter(exists).collect();
    let name = |track: AudioTrack| match track.index().and_then(|i| tracks.get(i as usize)) {
        Some(name) if !name.is_empty() => format!("{}: {name}", track.label()),
        _ => track.label().into(),
    };
    let tip = "For files with several audio tracks (OBS: game and mic apart): keep one, or mix them \
               all into one.";
    widgets::menu_named(ui, label, value, &options, enabled, tip, name);
}

/// One file out of the whole queue.
fn join(ui: &mut Ui, cx: &mut Cx, enabled: bool) {
    if cx.usable < 2 {
        return;
    }
    let label = format!("Join all {} files into one", cx.usable);
    let tip = "One after another, in the order of the queue. Drag the rows to change that. Files of \
               another shape get black bars.";
    widgets::check(ui, &mut cx.s.join, &label, enabled, tip);
}

/// More parts of the same file, that end up behind each other. The one in the
/// fields above is `now`; a click on another swaps the two. `lengths` says
/// that the second of each pair is a length instead of an end.
fn parts(
    ui: &mut Ui,
    now: (&mut String, &mut String),
    keep: &mut Vec<(String, String)>,
    duration: f64,
    lengths: bool,
) {
    let read = |start: &str, end: &str| {
        let start = parse_time(start).unwrap_or(0.0);
        let end = parse_time(end).map_or(duration, |end| if lengths { start + end } else { end });
        (start, end.min(duration))
    };
    let current = read(now.0, now.1);
    let whole = current.0 <= 0.0 && current.1 >= duration - 0.05;
    let more = ui.add_enabled_ui(!whole, |ui| {
        widgets::button(ui, Some(Icon::Plus), "Keep another part", Weight::Normal)
    });
    let tip = "Keep more than one part of this file. They end up behind each other in one file.";
    if more.inner.on_hover_text(tip).on_disabled_hover_text("Pick a part first.").clicked() {
        keep.push((now.0.clone(), now.1.clone()));
        // Go on where the last one ends, with one that is just as long.
        let last = keep.iter().map(|(a, b)| read(a, b).1).fold(0.0, f64::max);
        let start = if last + 0.5 < duration { last } else { 0.0 };
        let end = (start + current.1 - current.0).min(duration);
        *now.0 = seconds_text(start);
        *now.1 = seconds_text(if lengths { end - start } else { end });
        return;
    }
    if keep.is_empty() {
        return;
    }
    let p = theme::Palette::of(ui.ctx());
    // None is the one in the fields.
    let mut rows: Vec<_> = keep.iter().enumerate().map(|(i, (a, b))| (Some(i), read(a, b))).collect();
    rows.push((None, current));
    rows.sort_by(|a, b| a.1.0.total_cmp(&b.1.0));
    let (mut pick, mut remove) = (None, None);
    for (n, (which, (start, end))) in rows.iter().enumerate() {
        ui.horizontal(|ui| {
            let here = which.is_none();
            let text = format!("{}  {} to {}", n + 1, exact_clock(*start), exact_clock(*end));
            let ink = if here { p.ink } else { p.ink_2 };
            if ui.selectable_label(here, RichText::new(text).font(theme::mono(12.5)).color(ink)).clicked() {
                pick = *which;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, Icon::Close, &format!("Remove part {}", n + 1)).clicked() {
                    remove = Some(*which);
                }
            });
        });
    }
    let total: f64 = rows.iter().map(|(_, (start, end))| (end - start).max(0.0)).sum();
    let text = format!("{} parts, {total:.1} seconds together", rows.len());
    ui.label(RichText::new(text).size(12.5).color(p.ink_3));
    if let Some(i) = pick {
        std::mem::swap(now.0, &mut keep[i].0);
        std::mem::swap(now.1, &mut keep[i].1);
    }
    match remove {
        Some(Some(i)) => drop(keep.remove(i)),
        Some(None) => (*now.0, *now.1) = keep.remove(0),
        None => {}
    }
}

/// Which part of a file of this long is kept: the one in the fields.
pub fn trim_range(cut: &Cut, duration: f64) -> (f64, f64) {
    let start = parse_time(&cut.trim_start).unwrap_or(0.0).min(duration);
    (start, parse_time(&cut.trim_end).unwrap_or(duration).clamp(start, duration.max(start)))
}

pub fn set_trim(cut: &mut Cut, start: f64, end: f64, duration: f64) {
    cut.trim_start = if start > 0.0 { seconds_text(start) } else { String::new() };
    cut.trim_end = if end < duration - 0.05 { seconds_text(end) } else { String::new() };
}

/// Trim start and end: fields to type in, a slider to drag, frames to look at.
fn trim(ui: &mut Ui, cx: &mut Cx) {
    if !has_range(ui, cx) {
        return;
    }
    widgets::row(ui, "From", |ui, label| {
        // Two fields with "to" between them.
        let width = (ui.available_width() - 30.0) / 2.0;
        let from = widgets::field(ui, &mut cx.cut.trim_start, "start", width, label);
        ui.label("to");
        from | widgets::field(ui, &mut cx.cut.trim_end, "end", width, label)
    })
    .on_hover_text("Seconds or mm:ss. Leave a side empty to keep that end of the file.");
    let Some(duration) = cx.job.and_then(|j| j.info.as_ref()).map(|i| i.duration) else { return };
    if duration <= 0.0 {
        return;
    }
    // Above the queue there is a larger one.
    if !cx.staged {
        let (mut start, mut end) = trim_range(cx.cut, duration);
        if range(ui, &mut start, &mut end, duration) {
            set_trim(cx.cut, start, end, duration);
        }
        frame_pair(ui, cx, start, end);
    }
    let Cut { trim_start, trim_end, keep, .. } = &mut *cx.cut;
    parts(ui, (trim_start, trim_end), keep, duration, false);
}

/// A two handle slider over the length of the file. True when it moved.
fn range(ui: &mut Ui, start: &mut f64, end: &mut f64, duration: f64) -> bool {
    let slider = RangeSlider::new(start, end, 0.0..=duration)
        .min_separation(0.1_f64.min(duration))
        .show_value(false);
    let width = ui.available_width();
    widgets::slider_style(ui, width, slider).accessible_name("Range").changed()
}
