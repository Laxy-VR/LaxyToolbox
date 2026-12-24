//! What is above the queue in every tool: the selected file, and what comes
//! out of it with these settings. The GIF tool has its own, in `loops.rs`.

use crate::app::{Action, App, JobId};
use crate::loops::checkers;
use crate::theme::{Icon, Palette, mono, sans};
use crate::tools::{fit_image, fitted, set_trim, trim_range};
use crate::widgets::{self, WHOLE, Weight, button, check, focus_ring, icon_button};
use crate::work::{self, Compared, Redo, Slot, Task};
use eframe::egui::*;
use laxy_core::errors::explain;
use laxy_core::estimate::{output_shape, suggest_parts, trimmed_duration};
use laxy_core::grade::Grade;
use laxy_core::options::*;
use laxy_core::run::Failure;
use laxy_core::settings::Settings;
use laxy_core::text::{exact_clock, human_size, parse_time};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// How many small pictures are under a video.
const STRIP: u8 = 10;

/// What the pointer has hold of on the bar under it.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Start,
    End,
    Time,
}

/// The file before and after.
struct Pair {
    /// What it was made from, and with which settings the first of the two.
    of: (Task, Settings),
    before: TextureHandle,
    /// How wide that is in the file: what a graphics card takes has a limit.
    width: u32,
    after: TextureHandle,
    /// Of the result, like the bytes.
    shape: (u32, u32),
    bytes: u64,
    clear: bool,
}

struct Wave {
    of: (PathBuf, u32),
    /// None until it is in.
    texture: Option<TextureHandle>,
}

#[derive(Default)]
pub struct Stage {
    job: Option<JobId>,
    /// The moment that it shows, in seconds of the file.
    pub at: f64,
    grip: Option<Grip>,
    redo: Redo,
    pair: Option<Pair>,
    /// What the pair that is being made is of.
    next: Option<(Task, Settings)>,
    problem: Option<String>,
    /// Where the line is, from the middle: -0.5 to 0.5.
    pub split: f32,
    /// A picture with something on it, but now next to the original.
    pub comparing: bool,
    /// In real pixels, with this part of the picture in the middle.
    zoom: Option<Vec2>,
    wave: Option<Wave>,
    #[cfg(test)]
    pub area: Option<Rect>,
}

impl Stage {
    pub fn cancel(&self) -> Option<&Arc<AtomicBool>> {
        self.redo.cancel()
    }

    pub fn is_current(&self) -> bool {
        self.redo.is_over() && self.problem.is_none() && self.pair.is_some()
    }

    /// Whether the bar under it is being dragged.
    pub fn is_held(&self) -> bool {
        self.grip.is_some()
    }

    /// The bytes of the result, once it is up to date.
    pub fn size(&self) -> Option<u64> {
        self.pair.as_ref().filter(|_| self.is_current()).map(|pair| pair.bytes)
    }
}

/// The same picture, stored as well as possible.
fn plain(s: &Settings, hdr: bool) -> Settings {
    let usual = Settings::default();
    Settings {
        goal: Goal::Quality,
        crf: 12,
        preset: Preset::Ultrafast,
        // One that keeps HDR when the other does, so they can be compared.
        codec: if hdr { s.codec } else { Codec::H264 },
        hardware: Hardware::Cpu,
        resolution: Resolution::Keep,
        denoise: Denoise::Off,
        audio: AudioMode::Remove,
        img_format: ImgFormat::Png,
        img_quality: usual.img_quality,
        img_max: ImgMax::Off,
        // The same shape, so they lie on top of each other.
        img_resize: if matches!(s.img_custom(), (Some(_), Some(_))) { s.img_resize } else { ImgResize::Keep },
        img_strip: false,
        img_grade: Grade::default(),
        img_denoise: 0.0,
        img_corners: 0.0,
        img_border: 0.0,
        ..s.clone()
    }
}

/// Seconds of source that go into the file of this task.
fn seconds_of(task: &Task) -> f64 {
    let all = std::iter::once(task).chain(&task.joined);
    all.map(|part| trimmed_duration(part.info.duration, part.trim)).sum()
}

impl App {
    /// Whether there is something to show above the queue. Not during a batch:
    /// then the queue is what matters, and it needs the processor.
    pub fn is_staged(&self) -> bool {
        self.config.prefs.preview
            && self.batch.is_none()
            && self.settings.tool != Tool::Download
            && self.used().next().is_some()
    }

    pub fn show_stage(&mut self, ui: &mut Ui) {
        if self.layer.is_some() {
            self.stage.comparing = false;
        }
        if self.is_editing() && self.settings.tool != Tool::Compress {
            self.loop_editor(ui);
            return;
        }
        let Some(job) = self.selected_job().filter(|job| self.uses(job)) else {
            let p = Palette::of(ui.ctx());
            let area = ui.available_rect_before_wrap();
            ui.painter().rect_filled(area, 10.0, p.surface);
            let text = "Select a file that this tool can use.";
            ui.painter().text(area.center(), Align2::CENTER_CENTER, text, sans(14.0), p.ink_2);
            return;
        };
        let (id, duration) = (job.id, job.info.as_ref().map_or(0.0, |info| info.duration));
        if self.stage.job != Some(id) {
            let (start, end) = trim_range(self.cut_of(job), duration);
            self.stage.job = Some(id);
            (self.stage.at, self.stage.zoom, self.stage.grip) = ((start + end) / 2.0, None, None);
            self.stage.comparing = false;
        }
        self.stage.at = self.stage.at.clamp(0.0, duration.max(0.0));
        match self.settings.tool {
            Tool::Audio => self.sound_stage(ui, id, duration),
            tool => self.picture_stage(ui, id, if tool == Tool::Images { 0.0 } else { duration }),
        }
    }

    /// The selected video from the moment that shows.
    pub fn moment_task(&self) -> Result<Task, String> {
        let job = self.selected_job().filter(|job| self.uses(job));
        let mut task = self.task(job.ok_or("Select a file that this tool can use.")?)?;
        task.trim = Some((self.stage.at, None));
        task.joined.clear();
        Ok(task)
    }

    /// Make both pictures again when something changed.
    fn refresh_pair(&mut self, ctx: &Context, id: JobId) {
        let film = self.settings.tool == Tool::Compress;
        if !self.config.prefs.compare || film && self.settings.cut_only {
            self.stage.redo.forget();
            (self.stage.pair, self.stage.problem) = (None, None);
            return;
        }
        let Some(task) = self.job(id).map(|job| self.task(job)) else { return };
        let mut task = match task {
            Ok(task) => task,
            Err(problem) => {
                self.stage.redo.forget();
                self.stage.problem = Some(problem);
                return;
            }
        };
        let mut s = work::quiet(&self.settings);
        let mut moment = 0.0;
        if film {
            // A little around it. A size limit is scaled to that, and needs more
            // time to spread it over.
            let long = if s.goal == Goal::Quality { 1.0 } else { 2.0 };
            let from = (self.stage.at - long / 2.0).clamp(0.0, (task.info.duration - long).max(0.0));
            let to = (from + long).min(task.info.duration);
            let all = if self.joins() { self.loop_task().map_or(1.0, |all| seconds_of(&all)) } else { seconds_of(&task) };
            if s.goal != Goal::Quality && let Some(mb) = s.size_mb() {
                let shape = output_shape(&task.info, task.crop, &s);
                let parts = if s.goal == Goal::Target { 1 } else {
                    s.parts.count().unwrap_or_else(|| suggest_parts(all / s.speed.factor(), mb, shape))
                };
                s.size = format!("{:.5}", mb * f64::from(parts) * ((to - from) / all).min(1.0));
                s.goal = Goal::Target;
            }
            moment = (self.stage.at - from).min(to - from - 0.05).max(0.0) / s.speed.factor();
            task.trim = Some((from, Some(to)));
            task.joined.clear();
        }
        let hold = self.stage.grip.is_some();
        let plain = plain(&s, task.info.is_hdr());
        if self.stage.redo.recipe.as_ref().is_none_or(|(old, was)| *old != task || *was != s) {
            self.stage.problem = None;
        }
        let Some(cancel) = self.stage.redo.due(ctx, (task.clone(), s.clone()), hold) else { return };
        let next = (task.bare(), plain.clone());
        let renew = self.stage.pair.as_ref().is_none_or(|pair| pair.of != next);
        self.stage.next = Some(next);
        let (mail, run) = (self.mail.clone(), self.stage.redo.run);
        let thread = work::run_compare(mail, run, task, s, renew.then_some(plain), moment, cancel);
        self.keep(thread);
    }

    pub fn compared(&mut self, ctx: &Context, run: u64, result: Result<Compared, Failure>) {
        let stage = &mut self.stage;
        if !stage.redo.is_on(run) {
            return;
        }
        let made = match result {
            // Something changed, and the next one is on its way.
            Err(Failure::Cancelled) => return,
            Err(Failure::Failed(log)) => {
                stage.problem = Some(explain(&log));
                stage.redo.over();
                return;
            }
            Ok(made) => made,
        };
        stage.redo.over();
        let load = |image| ctx.load_texture("compared", image, TextureOptions::LINEAR);
        let (before, width) = match (made.before, stage.pair.take()) {
            (Some(made), _) => (load(made.image), made.shape.0),
            (None, Some(pair)) => (pair.before, pair.width),
            (None, None) => return,
        };
        let Some(of) = stage.next.take() else { return };
        let work::Made { image, shape, bytes } = made.after;
        let clear = image.pixels().iter().any(|pixel| pixel.a() < 255);
        stage.pair = Some(Pair { of, before, width, after: load(image), shape, bytes, clear });
    }

    /// Videos and pictures: the original on the left, the result on the right. Or a
    /// video with something on it, to move that around.
    fn picture_stage(&mut self, ui: &mut Ui, id: JobId, duration: f64) {
        let editing = self.is_editing();
        if !editing {
            self.refresh_pair(ui.ctx(), id);
        }
        let p = Palette::of(ui.ctx());
        let space = ui.available_rect_before_wrap();
        let film = duration > 0.0;
        let under = if film { 100.0 } else { 40.0 };
        let area = Rect::from_min_max(space.min, space.max - vec2(0.0, under));
        ui.painter().rect_filled(area, 10.0, p.surface);
        #[cfg(test)]
        (self.stage.area = Some(area));
        let Some(job) = self.job(id) else { return };
        let path = job.path.clone();
        let source = job.info.as_ref().and_then(|info| info.size).unwrap_or(0);
        let tiles = job.info.as_ref().and_then(|info| info.tile_group);

        // Older settings may show until the new ones are in, another file or
        // another moment may not.
        let spot = |task: &Task| (task.id, task.trim, task.crop);
        let wanted = self.stage.redo.recipe.as_ref().map(|(task, _)| spot(task));
        let fits = !editing && self.stage.pair.as_ref().is_some_and(|pair| Some(spot(&pair.of.0)) == wanted);
        let mut span = None;
        if editing {
            let raw = self.previews.frame(Slot::Stage, &path, tiles, self.stage.at);
            span = self.edit_layers(ui, area, raw);
        } else if fits && self.stage.grip.is_none() {
            self.stage.show_pair(ui, area, if film { 0 } else { source });
        } else if let Some(texture) = self.previews.frame(Slot::Stage, &path, tiles, self.stage.at) {
            // shortcut: not cropped or turned yet, that shows when the result is in.
            fit_image(ui.painter(), area.shrink(14.0), &texture, 0.0);
        }

        let mut line = area.bottom() + 6.0;
        if film {
            let bar = Rect::from_min_size(pos2(space.left() + 8.0, line + 4.0), vec2(space.width() - 16.0, 44.0));
            self.film_strip(ui, bar, &path, duration);
            self.trim_bar(ui, bar, id, duration);
            if let Some((from, to)) = span {
                // When the selected layer shows.
                let x = |at: f64| bar.left() + bar.width() * (at / duration).clamp(0.0, 1.0) as f32;
                let shown = Rect::from_x_y_ranges(x(from)..=x(to.unwrap_or(duration)), bar.bottom() + 2.0..=bar.bottom() + 6.0);
                ui.painter().rect_filled(shown, 2.0, p.accent_ink);
            }
            line = bar.bottom() + 8.0;
        }
        let row = Rect::from_min_size(pos2(space.left(), line), vec2(space.width(), 32.0));
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
            if editing {
                self.editor_row(ui, &format!("{}  ·  ", self.keeps(id, duration)));
                return;
            }
            let copies = film && self.settings.cut_only;
            let tip = "Makes a small piece with your settings, so you see what you will get. Drag the line \
                       over the picture to compare.";
            check(ui, &mut self.config.prefs.compare, "Show the result", !copies, tip);
            if fits && let Some(pair) = &self.stage.pair {
                let real = self.stage.zoom.is_some();
                let tip = "Close up. A double click on the picture does the same, on that spot.";
                let percent = 100.0 * pair.before.resolution_vec2().x / pair.width.max(1) as f32;
                let text = if real { "Fit".to_owned() } else { format!("{percent:.0}%") };
                if button(ui, None, &text, Weight::Normal).on_hover_text(tip).clicked() {
                    self.stage.zoom = if real { None } else { Some(vec2(0.5, 0.5)) };
                }
            }
            if self.stage.comparing && button(ui, None, "Edit", Weight::Normal).clicked() {
                self.stage.comparing = false;
            }
            if film && icon_button(ui, Icon::Image, "Save this frame as a picture").clicked() {
                self.act(ui.ctx(), Action::SaveFrame(self.stage.at));
            }
            let (mut text, mut color) = (if film { self.keeps(id, duration) } else { String::new() }, p.ink_2);
            if let Some(problem) = &self.stage.problem {
                (text, color) = (problem.clone(), p.crit);
            } else if copies {
                text = format!("{text}  ·  a cut keeps the picture as it is");
            } else if !self.stage.redo.is_over() {
                text = format!("{text}  ·  making it…").trim_start_matches("  ·  ").into();
            } else if !film && fits && let Some(Pair { shape: (w, h), .. }) = self.stage.pair {
                text = format!("{w}×{h}");
            }
            say(ui, &text, color);
        });
        ui.allocate_rect(space, Sense::hover());
    }

    /// Small pictures from start to end.
    fn film_strip(&mut self, ui: &Ui, bar: Rect, path: &std::path::Path, duration: f64) {
        let p = Palette::of(ui.ctx());
        ui.painter().rect_filled(bar, 6.0, p.surface);
        let each = bar.width() / f32::from(STRIP);
        for n in 0..STRIP {
            let at = duration * (f64::from(n) + 0.5) / f64::from(STRIP);
            let Some(texture) = self.previews.frame(Slot::Strip(n), path, None, at) else { continue };
            let cell = Rect::from_min_size(bar.min + vec2(each * f32::from(n), 0.0), vec2(each, bar.height()));
            // The middle of it, as much as fits this shape.
            let size = texture.resolution_vec2();
            let part = (cell.size() * (size / cell.size()).min_elem() / size) / 2.0;
            let uv = Rect::from_center_size(pos2(0.5, 0.5), part * 2.0);
            ui.painter().image(texture.id(), cell, uv, Color32::WHITE);
        }
    }

    /// The sound from start to end, with the part to keep.
    fn sound_stage(&mut self, ui: &mut Ui, id: JobId, duration: f64) {
        let p = Palette::of(ui.ctx());
        let space = ui.available_rect_before_wrap();
        let area = Rect::from_min_max(space.min, space.max - vec2(0.0, 40.0));
        ui.painter().rect_filled(area, 10.0, p.surface);
        #[cfg(test)]
        (self.stage.area = Some(area));
        let Some(job) = self.job(id) else { return };
        let of = (job.path.clone(), self.settings.aud_track.index().unwrap_or(0).min(job.info.as_ref().map_or(0, |i| i.audio_tracks.saturating_sub(1))));
        if self.stage.wave.as_ref().is_none_or(|wave| wave.of != of) {
            work::draw_wave(self.mail.clone(), of.0.clone(), of.1);
            self.stage.wave = Some(Wave { of, texture: None });
        }
        let bar = area.shrink2(vec2(22.0, 14.0));
        let bar = Rect::from_center_size(bar.center(), vec2(bar.width(), bar.height().min(280.0)));
        let (start, end) = self.job(id).map_or((0.0, 0.0), |job| trim_range(self.cut_of(job), duration));
        match self.stage.wave.as_ref().and_then(|wave| wave.texture.as_ref()) {
            Some(texture) => {
                let x = |at: f64| bar.left() + bar.width() * (at / duration.max(0.01)) as f32;
                ui.painter().image(texture.id(), bar, WHOLE, p.ink_3.gamma_multiply(0.6));
                let kept = bar.intersect(Rect::everything_right_of(x(start))).intersect(Rect::everything_left_of(x(end)));
                ui.painter().with_clip_rect(kept).image(texture.id(), bar, WHOLE, p.accent_ink);
            }
            None => {
                ui.painter().text(bar.center(), Align2::CENTER_CENTER, "One moment…", sans(14.0), p.ink_2);
            }
        }
        if duration > 0.0 {
            self.trim_bar(ui, bar, id, duration);
        }
        let row = Rect::from_min_size(pos2(space.left(), area.bottom() + 6.0), vec2(space.width(), 32.0));
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)), |ui| {
            say(ui, &self.keeps(id, duration), p.ink_2);
        });
        ui.allocate_rect(space, Sense::hover());
    }

    /// "0:12.3  ·  keeps 8.0 of 90.0 s"
    fn keeps(&self, id: JobId, duration: f64) -> String {
        let at = exact_clock(self.stage.at);
        let parts = self.job(id).and_then(|job| self.cut_of(job).parts().ok()).unwrap_or_default();
        if parts.is_empty() {
            return format!("{at} of {}", exact_clock(duration));
        }
        let kept: f64 = parts.iter().map(|part| trimmed_duration(duration, Some(*part))).sum();
        format!("{at}  ·  keeps {kept:.1} of {duration:.1} s")
    }

    pub fn wave_ready(&mut self, ctx: &Context, of: (PathBuf, u32), image: Option<ColorImage>) {
        if let Some(wave) = self.stage.wave.as_mut().filter(|wave| wave.of == of) {
            wave.texture = image.map(|image| ctx.load_texture("wave", image, TextureOptions::LINEAR));
        }
    }

    /// The part to keep, on top of what is drawn there: drag its ends, or drag
    /// anywhere else to look around.
    fn trim_bar(&mut self, ui: &Ui, bar: Rect, id: JobId, duration: f64) {
        let p = Palette::of(ui.ctx());
        // The selected layer moves with the arrows.
        let free = !self.is_editing() || self.layer.is_none();
        let mut stage = std::mem::take(&mut self.stage);
        let Some(cut) = self.cut_mut(id) else { return };
        let (mut start, mut end) = trim_range(cut, duration);
        let before = (start, end);
        let x = |at: f64| bar.left() + bar.width() * (at / duration) as f32;
        let time = |at: Pos2| (f64::from((at.x - bar.left()) / bar.width()) * duration).clamp(0.0, duration);
        let response = ui.interact(bar.expand2(vec2(10.0, 4.0)), ui.scope_id().with("trim bar"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::slider(true, stage.at, "Time"));
        let grip_at = |at: Pos2, (start, end): (f64, f64)| {
            let (a, b) = ((at.x - x(start)).abs(), (at.x - x(end)).abs());
            match a.min(b) < 9.0 {
                true if a < b || a == b && at.x < x(start) => Grip::Start,
                true => Grip::End,
                false => Grip::Time,
            }
        };
        if let Some(at) = ui.input(|i| i.pointer.press_origin()).filter(|_| response.drag_started() || response.is_pointer_button_down_on()) {
            stage.grip.get_or_insert(grip_at(at, before));
        }
        if let Some((grip, at)) = stage.grip.zip(response.interact_pointer_pos()) {
            let least = 0.1_f64.min(duration);
            stage.at = match grip {
                Grip::Time => time(at),
                Grip::Start => {
                    start = time(at).min(end - least).max(0.0);
                    start
                }
                Grip::End => {
                    end = time(at).max(start + least).min(duration);
                    // The very last frame often can't be read.
                    (end - 0.1).max(start)
                }
            };
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            stage.grip = None;
        }
        // Keys only count when no field, slider or layer wants them.
        if free && !Popup::is_any_open(ui.ctx()) && ui.memory(|m| m.focused()).is_none_or(|focus| focus == response.id) {
            let (left, right, set_start, set_end, far) = ui.input(|i| (
                i.num_presses(Key::ArrowLeft), i.num_presses(Key::ArrowRight),
                i.key_pressed(Key::I), i.key_pressed(Key::O), i.modifiers.shift,
            ));
            let step = if far { 1.0 } else { 0.1 };
            stage.at = (stage.at + (right as f64 - left as f64) * step).clamp(0.0, duration);
            if set_start && stage.at < end - 0.05 {
                start = stage.at;
            }
            if set_end && stage.at > start + 0.05 {
                end = stage.at;
            }
        }
        let others: Vec<_> = cut.keep.iter().map(|(from, to)| {
            (parse_time(from).unwrap_or(0.0), parse_time(to).unwrap_or(duration).min(duration))
        }).collect();
        if (start, end) != before {
            set_trim(cut, start, end, duration);
        }

        let painter = ui.painter();
        let span = |from: f64, to: f64| Rect::from_x_y_ranges(x(from)..=x(to), bar.y_range());
        let shade = Color32::from_black_alpha(150);
        painter.rect_filled(span(0.0, start), 0.0, shade);
        painter.rect_filled(span(end, duration), 0.0, shade);
        for (from, to) in others {
            painter.rect(span(from, to), 0.0, p.accent.gamma_multiply(0.45), Stroke::new(1.0, p.accent_ink), StrokeKind::Inside);
        }
        let mark = Stroke::new(2.0, p.ink);
        painter.vline(x(stage.at), bar.expand(4.0).y_range(), mark);
        painter.circle_filled(pos2(x(stage.at), bar.top() - 4.0), 4.0, p.ink);
        painter.rect_stroke(span(start, end), 3.0, Stroke::new(2.0, p.accent_ink), StrokeKind::Middle);
        for at in [start, end] {
            let handle = Rect::from_center_size(pos2(x(at), bar.center().y), vec2(9.0, bar.height().min(64.0) * 0.7));
            painter.rect_filled(handle, 3.0, p.accent_ink);
            painter.vline(handle.center().x, handle.shrink(8.0).y_range(), Stroke::new(1.5, p.ground));
        }
        focus_ring(ui, &response, 6.0);
        let grip = stage.grip.or(response.hover_pos().map(|at| grip_at(at, (start, end))));
        if let Some(grip) = grip {
            ui.ctx().set_cursor_icon(if grip == Grip::Time { CursorIcon::PointingHand } else { CursorIcon::ResizeHorizontal });
        }
        self.stage = stage;
        response.on_hover_text(
            "Drag the ends to trim, or anywhere else to look around. I and O put the start and the end here, \
             the arrow keys go a little further.",
        );
    }
}

/// One line of facts, cut short when there is no room.
pub fn say(ui: &mut Ui, text: &str, color: Color32) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(8.0);
        ui.add(Label::new(RichText::new(text).font(mono(12.5)).color(color)).truncate());
    });
}

impl Stage {
    /// Both pictures on the same spot, with a line to drag between them.
    /// `source` is what the original weighs, or 0 when that says nothing.
    fn show_pair(&mut self, ui: &Ui, area: Rect, source: u64) {
        const REACH: f32 = 14.0;
        let Some(pair) = &self.pair else { return };
        let p = Palette::of(ui.ctx());
        let size = pair.before.resolution_vec2();
        let real = size / ui.pixels_per_point();
        let picture = match self.zoom {
            None => fitted(area.shrink(14.0), size),
            Some(look) => {
                // A side that fits stays in the middle, another fills the stage.
                let shift = (vec2(0.5, 0.5) - look) * real;
                let most = ((real - area.size()) / 2.0).max(Vec2::ZERO);
                Rect::from_center_size(area.center() + shift.clamp(-most, most), real)
            }
        };
        let shown = picture.intersect(area);
        let line = shown.center().x + shown.width() * self.split;

        let response = ui.interact(area, ui.scope_id().with("compare"), Sense::click_and_drag());
        let origin = ui.input(|i| i.pointer.press_origin());
        let on_line = |at: Pos2| (at.x - line).abs() < REACH;
        if response.dragged() && let Some(at) = response.interact_pointer_pos() {
            let grabbed = ui.data(|d| d.get_temp::<bool>(response.id)).unwrap_or(false);
            let grabbed = if response.drag_started() { origin.is_some_and(on_line) } else { grabbed };
            ui.data_mut(|d| d.insert_temp(response.id, grabbed));
            match &mut self.zoom {
                Some(look) if !grabbed => {
                    let half = (area.size() / 2.0 / real).min(vec2(0.5, 0.5));
                    *look = (*look - response.drag_delta() / real).clamp(half, vec2(1.0, 1.0) - half);
                }
                _ => self.split = ((at.x - shown.center().x) / shown.width()).clamp(-0.5, 0.5),
            }
        }
        if response.double_clicked() && let Some(at) = response.interact_pointer_pos() {
            self.zoom = match self.zoom {
                Some(_) => None,
                None => Some(((at - picture.min) / picture.size()).clamp(Vec2::ZERO, vec2(1.0, 1.0))),
            };
        }
        if let Some(at) = response.hover_pos() {
            ui.ctx().set_cursor_icon(match self.zoom {
                Some(_) if !on_line(at) => CursorIcon::Grab,
                _ => CursorIcon::ResizeHorizontal,
            });
        }

        let sides = [(&pair.before, shown.left()..=line), (&pair.after, line..=shown.right())];
        for (texture, across) in sides {
            let painter = ui.painter().with_clip_rect(Rect::from_x_y_ranges(across, shown.y_range()));
            if pair.clear {
                checkers(&painter, picture);
            }
            painter.image(texture.id(), picture, WHOLE, Color32::WHITE);
        }
        ui.painter().vline(line, shown.y_range(), Stroke::new(2.0, p.ink));
        let knob = pos2(line, shown.center().y);
        ui.painter().circle(knob, 11.0, p.ground, Stroke::new(2.0, p.ink));
        for (side, tip) in [(-1.0, -6.0), (1.0, 6.0)] {
            let points = [vec2(side * 2.5, -3.5), vec2(tip, 0.0), vec2(side * 2.5, 3.5)];
            ui.painter().line(points.map(|by| knob + by).to_vec(), Stroke::new(1.5, p.ink));
        }
        let (mut left, mut right) = ("original".to_owned(), "result".to_owned());
        if source > 0 {
            left = format!("{left}  {}", human_size(source));
            right = format!("{right}  {}", human_size(pair.bytes));
        }
        // Each on its own side, gone when that is too small for it.
        for (text, at, align, from, to) in [
            (left, shown.left_top() + vec2(8.0, 8.0), Align2::LEFT_TOP, shown.left(), line),
            (right, shown.right_top() + vec2(-8.0, 8.0), Align2::RIGHT_TOP, line, shown.right()),
        ] {
            let painter = ui.painter().with_clip_rect(Rect::from_x_y_ranges(from..=to, shown.y_range()));
            widgets::tag(&painter, at, align, text);
        }
    }
}
