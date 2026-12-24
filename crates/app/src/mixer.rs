//! The audio editor: tracks with clips on them, and what the selected one goes
//! through. `laxy_core::mix` knows what they are and turns them into a sound.

use crate::app::App;
use crate::player::{Player, Sound};
use crate::rack::rack;
use crate::theme::{Icon, Palette, medium, mono, sans};
use crate::widgets::{self, Weight, amount, button, field, heading, icon_button, menu, menu_of, row, slider_style};
use crate::work::{self, Mail, Pick as Files};
use eframe::egui::*;
use laxy_core::effects::Effect;
use laxy_core::mix::{Clip, Project, Recipe, Recording, Track};
use laxy_core::options::{AudFormat, Choice, Tool};
use laxy_core::text::{clock, exact_clock};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

const LANE: f32 = 82.0;
const HEAD: f32 = 176.0;
const RULER: f32 = 26.0;
/// How close to an edge still grabs it.
const EDGE: f32 = 8.0;
/// The most pixels for a second.
const CLOSEST: f64 = 400.0;

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Track(u32),
    Clip(u32),
    Mix,
}

/// What the pointer has hold of.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    /// This many seconds into the clip.
    Move(f64),
    Start,
    End,
    FadeIn,
    FadeOut,
}

pub struct Mixer {
    pub open: bool,
    pub project: Project,
    /// What it was after the last finished change.
    saved: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    pick: Pick,
    grip: Option<(u32, Grip)>,
    pub at: f64,
    /// The moment at the left side, and pixels for each second. At least as many
    /// as fill the window.
    left: f64,
    zoom: f64,
    /// Everything fits, and keeps doing so.
    fitted: bool,
    snap: bool,
    /// Where something snapped to, to show it.
    snapped: Option<f64>,
    /// Effects that are folded in.
    closed: Vec<u32>,
    next_id: u32,
    busy: bool,
    /// What `recipe` was made of, to see that something changed.
    made: Option<Project>,
    recipe: Option<Recipe>,
    /// The mix, and the one that takes over as soon as enough of it is there.
    pub sound: Option<Arc<Sound>>,
    next: Option<Arc<Sound>>,
    cancel: Arc<AtomicBool>,
    player: Option<Player>,
    /// Something to say in the footer.
    news: Option<String>,
}

impl Default for Mixer {
    fn default() -> Self {
        // So nothing distorts when everything is loud at once.
        let project = Project { effects: vec![Effect::new(1, "Limiter", &[])], ..Default::default() };
        Self {
            open: false,
            saved: project.clone(),
            project,
            undo: vec![],
            redo: vec![],
            pick: Pick::Mix,
            grip: None,
            at: 0.0,
            left: 0.0,
            zoom: 0.0,
            fitted: true,
            snap: true,
            snapped: None,
            closed: vec![],
            next_id: 1,
            busy: false,
            made: None,
            recipe: None,
            sound: None,
            next: None,
            cancel: Arc::default(),
            player: None,
            news: None,
        }
    }
}

/// M and S: a letter that is on or off.
fn letter(ui: &Ui, rect: Rect, id: Id, text: &str, name: &str, on: &mut bool, fill: Color32) {
    let p = Palette::of(ui.ctx());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, *on, name));
    if response.clicked() {
        *on = !*on;
    }
    let (fill, ink) = if *on { (fill, p.ground) } else { (p.raised, p.ink_2) };
    let edge = if response.hovered() { p.accent_ink } else { p.line };
    ui.painter().rect(rect, 5.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, medium(11.5), ink);
    widgets::focus_ring(ui, &response, 5.0);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name);
}

fn db(value: f64) -> String {
    format!("{value:.0} dB")
}

fn tenths(value: f64) -> String {
    format!("{value:.1} s")
}

impl Mixer {
    fn undo(&mut self) {
        if let Some(before) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.project, before));
            self.saved = self.project.clone();
        }
    }

    fn redo(&mut self) {
        if let Some(after) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.project, after));
            self.saved = self.project.clone();
        }
    }

    /// One step to undo for each thing that was done, not for each frame of it.
    fn remember(&mut self, ctx: &Context) {
        if self.project != self.saved && !ctx.input(|i| i.pointer.any_down()) && !ctx.text_edit_focused() {
            self.undo.push(std::mem::replace(&mut self.saved, self.project.clone()));
            self.redo.clear();
        }
    }

    /// Put these at the line, each on a track of its own.
    pub fn add(&mut self, recordings: Vec<Arc<Recording>>) {
        for recording in recordings {
            let empty = |track: &&Track| self.pick == Pick::Track(track.id) && track.clips.is_empty();
            if !self.project.tracks.iter().any(|track| empty(&track)) {
                self.add_track();
                let name = recording.name.rsplit_once('.').map_or(&*recording.name, |(name, _)| name);
                self.project.tracks.last_mut().expect("just added").name = name.to_owned();
            }
            self.next_id += 1;
            let clip = Clip::new(self.next_id, recording, self.at);
            let Pick::Track(home) = self.pick else { return };
            let home = self.project.tracks.iter_mut().find(|track| track.id == home);
            home.expect("it is selected").clips.push(clip);
            self.pick = Pick::Clip(self.next_id);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.project.tracks.is_empty()
    }

    pub fn pause(&mut self) {
        self.player = None;
    }

    fn add_track(&mut self) {
        self.next_id += 1;
        self.project.tracks.push(Track::new(self.next_id, &format!("track {}", self.project.tracks.len() + 1)));
        self.pick = Pick::Track(self.next_id);
    }

    /// The clips that a split would cut: the selected one, or else those of the
    /// selected track.
    fn splits(&self) -> Vec<u32> {
        let clips = self.project.tracks.iter().flat_map(|track| track.clips.iter().map(move |clip| (track.id, clip)));
        clips
            .filter(|(track, clip)| match self.pick {
                Pick::Clip(id) => id == clip.id,
                Pick::Track(id) => id == *track,
                Pick::Mix => false,
            })
            .filter(|(_, clip)| clip.has(self.at))
            .map(|(_, clip)| clip.id)
            .collect()
    }

    fn split(&mut self) {
        for id in self.splits() {
            self.next_id += 1;
            if self.project.split(id, self.at, self.next_id) && self.pick == Pick::Clip(id) {
                self.pick = Pick::Clip(self.next_id);
            }
        }
    }

    fn delete(&mut self) {
        if let Pick::Clip(id) = self.pick {
            let home = self.project.home(id).map(|home| self.project.tracks[home].id);
            self.project.remove(id);
            self.pick = home.map_or(Pick::Mix, Pick::Track);
        }
    }

    fn duplicate(&mut self, id: u32) {
        let Some(home) = self.project.home(id) else { return };
        let Some(copy) = self.project.clip(id).cloned() else { return };
        self.next_id += 1;
        self.project.tracks[home].clips.push(Clip { id: self.next_id, start: copy.end(), ..copy });
        self.pick = Pick::Clip(self.next_id);
    }

    /// The nearest thing within reach, or the same moment.
    fn snap(&mut self, at: f64, except: u32) -> f64 {
        self.snapped = None;
        if !self.snap {
            return at;
        }
        let clips = self.project.tracks.iter().flat_map(|track| &track.clips).filter(|clip| clip.id != except);
        let spots = clips.flat_map(|clip| [clip.start, clip.end()]).chain([0.0, self.at]);
        let near = spots.min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()));
        self.snapped = near.filter(|spot| (spot - at).abs() * self.zoom < f64::from(EDGE));
        self.snapped.unwrap_or(at)
    }

    /// Keys only count when no field or slider wants them.
    fn keys(&mut self, ui: &Ui) {
        let busy = ui.memory(|m| m.focused()).is_some() || Popup::is_any_open(ui.ctx());
        if std::mem::replace(&mut self.busy, busy) || busy {
            return;
        }
        let command = |key: Key, shift: bool| {
            let modifiers = if shift { Modifiers::COMMAND | Modifiers::SHIFT } else { Modifiers::COMMAND };
            ui.input_mut(|i| i.consume_key(modifiers, key))
        };
        // The one with shift first, because the other takes it as well.
        if command(Key::Z, true) || command(Key::Y, false) {
            self.redo();
        } else if command(Key::Z, false) {
            self.undo();
        } else if command(Key::D, false) && let Pick::Clip(id) = self.pick {
            self.duplicate(id);
        }
        let pressed = |key: Key| ui.input(|i| i.key_pressed(key) && i.modifiers.is_none());
        if pressed(Key::Space) {
            self.play();
        }
        if pressed(Key::S) {
            self.split();
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            self.delete();
        }
        if pressed(Key::Home) {
            self.at = 0.0;
        }
        let step = |key: Key| ui.input(|i| i.num_presses(key) as f64 * if i.modifiers.shift { 1.0 } else { 0.1 });
        self.at = (self.at + step(Key::ArrowRight) - step(Key::ArrowLeft)).max(0.0);
    }

    fn play(&mut self) {
        if self.player.take().is_some() {
            return;
        }
        // The newest there is, even if it still has to come in.
        let Some(sound) = self.next.take().or(self.sound.take()) else { return };
        if self.at >= sound.seconds() {
            self.at = 0.0;
        }
        match Player::start(sound.clone(), self.at) {
            Ok(player) => self.player = Some(player),
            Err(problem) => self.news = Some(problem),
        }
        self.sound = Some(sound);
    }

    /// Make the mix again when something that is heard has changed, once the
    /// pointer lets go of it.
    pub fn refresh(&mut self, mail: &Mail) -> Option<JoinHandle<()>> {
        if self.made.as_ref() == Some(&self.project) || mail.ctx.input(|i| i.pointer.any_down()) {
            return None;
        }
        self.made = Some(self.project.clone());
        let recipe = self.project.recipe();
        if recipe == self.recipe {
            return None;
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.recipe = recipe;
        let Some(recipe) = self.recipe.clone() else {
            (self.sound, self.next, self.player) = (None, None, None);
            return None;
        };
        let sound = Arc::new(Sound::new(recipe.seconds));
        self.next = Some(sound.clone());
        Some(work::render(mail.clone(), recipe, sound, self.cancel.clone()))
    }

    /// Follow what is heard.
    fn follow(&mut self, ctx: &Context) {
        // The device is a bit ahead of what is heard, so with room for that.
        let from = if self.player.is_some() { self.at + 0.5 } else { f64::MAX };
        if let Some(next) = self.next.take_if(|next| self.sound.is_none() || next.has(from)) {
            if let Some(player) = &self.player {
                player.change(next.clone());
            }
            self.sound = Some(next);
        }
        let (Some(player), Some(sound)) = (&self.player, &self.sound) else { return };
        self.at = player.heard(f64::from(ctx.input(|i| i.stable_dt)));
        if player.is_lost() {
            self.news = Some("The sound device is gone. Press play to go on.".into());
        }
        if player.is_lost() || self.at >= sound.seconds() || sound.broken.load(Ordering::Relaxed) {
            self.at = self.at.min(sound.seconds());
            self.player = None;
        }
        ctx.request_repaint();
    }

    fn transport(&mut self, ui: &mut Ui, fit: f64) {
        let p = Palette::of(ui.ctx());
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_button(ui, Icon::Start, "To the start (Home)").clicked() {
                self.at = 0.0;
            }
            let (icon, name) = if self.player.is_some() { (Icon::Pause, "Pause (Space)") } else { (Icon::Play, "Play (Space)") };
            if ui.add_enabled_ui(!self.is_silent(), |ui| icon_button(ui, icon, name)).inner.clicked() {
                self.play();
            }
            let time = |seconds: f64| format!("{}.{:.0}", clock(seconds), (seconds.fract() * 10.0).floor());
            ui.label(RichText::new(time(self.at)).font(mono(14.0)).color(p.ink));
            ui.label(RichText::new(format!("/ {}", time(self.project.seconds()))).font(mono(12.5)).color(p.ink_3));
            ui.add_space(8.0);
            let tool = |ui: &mut Ui, on: bool, icon, name| {
                ui.add_enabled_ui(on, |ui| icon_button(ui, icon, name)).inner.clicked()
            };
            if tool(ui, !self.splits().is_empty(), Icon::Split, "Split at the line (S)") {
                self.split();
            }
            if tool(ui, !self.undo.is_empty(), Icon::Undo, "Undo (Ctrl+Z)") {
                self.undo();
            }
            if tool(ui, !self.redo.is_empty(), Icon::Redo, "Redo (Ctrl+Shift+Z)") {
                self.redo();
            }
            ui.add_space(6.0);
            widgets::check(ui, &mut self.snap, "Snap", true, "Clips stick to each other and to the line.");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let before = self.zoom;
                let slider = Slider::new(&mut self.zoom, fit..=CLOSEST.max(fit)).logarithmic(true).show_value(false);
                let width = ui.available_width().clamp(40.0, 110.0);
                let response = slider_style(ui, width, slider).accessible_name("Zoom");
                response.on_hover_text("Zoom. Ctrl and the scroll wheel does it too.");
                self.zoom_around(self.at, before);
                self.fitted = self.zoom <= fit * 1.001;
            });
        });
    }

    /// Nothing to play yet.
    fn is_silent(&self) -> bool {
        self.sound.is_none() && self.next.is_none()
    }

    /// Keep this moment where it is after the zoom changed.
    fn zoom_around(&mut self, at: f64, before: f64) {
        if before > 0.0 && self.zoom != before {
            self.left = (at - (at - self.left) * before / self.zoom).max(0.0);
        }
    }

    fn ruler(&mut self, ui: &Ui, rect: Rect) {
        let p = Palette::of(ui.ctx());
        let response = ui.interact(rect, Id::NULL.with("ruler"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::slider(true, self.at, "Time"));
        if let Some(at) = response.interact_pointer_pos() {
            self.at = (self.left + f64::from(at.x - rect.left()) / self.zoom).max(0.0);
        }
        let painter = ui.painter().with_clip_rect(rect);
        let steps = [0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0];
        let step = steps.into_iter().find(|step| step * self.zoom >= 64.0).unwrap_or(1800.0);
        let last = self.left + f64::from(rect.width()) / self.zoom;
        let mut n = (self.left / step).floor();
        while n * step <= last {
            let x = rect.left() + ((n * step - self.left) * self.zoom) as f32;
            painter.vline(x, rect.bottom() - 7.0..=rect.bottom(), Stroke::new(1.0, p.ink_3));
            painter.text(pos2(x + 4.0, rect.center().y - 1.0), Align2::LEFT_CENTER, exact_clock(n * step), mono(11.0), p.ink_3);
            for part in 1..5 {
                let x = x + (step * self.zoom) as f32 * part as f32 / 5.0;
                painter.vline(x, rect.bottom() - 3.0..=rect.bottom(), Stroke::new(1.0, p.line));
            }
            n += 1.0;
        }
        response.on_hover_cursor(CursorIcon::PointingHand);
    }

    /// The left side of a lane. `n` is the place of its track, or None for the mix.
    fn head(&mut self, ui: &mut Ui, rect: Rect, n: Option<usize>) {
        let p = Palette::of(ui.ctx());
        let (key, name) = match n {
            Some(n) => (self.project.tracks[n].id, self.project.tracks[n].name.clone()),
            None => (0, "mix".into()),
        };
        let pick = n.map_or(Pick::Mix, |_| Pick::Track(key));
        let id = Id::NULL.with(("track", key));
        let response = ui.interact(rect, id, Sense::click());
        let here = self.pick == pick
            || matches!(self.pick, Pick::Clip(clip) if n.is_some() && self.project.home(clip) == n);
        response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, here, format!("Track {name}")));
        if response.clicked() {
            self.pick = pick;
        }
        let fill = if here { p.surface.lerp_to_gamma(p.accent, 0.28) } else { p.surface };
        ui.painter().rect_filled(rect, 0.0, fill);
        if here {
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, p.accent_ink);
        }
        widgets::focus_ring(ui, &response, 0.0);
        let inside = rect.shrink2(vec2(14.0, 12.0));
        let at = inside.left_top() + vec2(0.0, 11.0);
        widgets::short_text(ui.painter(), at, name.clone(), medium(14.0), p.ink, inside.width() - 65.0);
        response.on_hover_text(&name);
        let heard = n.is_none_or(|n| self.project.is_heard(&self.project.tracks[n]));
        let level = match n {
            _ if self.player.is_none() || !heard => 0.0,
            Some(n) => self.project.tracks[n].level(self.at),
            None => self.sound.as_ref().map_or(0.0, |sound| sound.peak(self.at, self.at + 0.03)),
        };
        if let Some(n) = n {
            let track = &mut self.project.tracks[n];
            let place = |n: f32| Rect::from_min_size(inside.right_top() + vec2(-34.0 - 28.0 * n, 0.0), vec2(24.0, 22.0));
            letter(ui, place(1.0), id.with("mute"), "M", &format!("Mute {name}"), &mut track.mute, p.warn);
            letter(ui, place(0.0), id.with("solo"), "S", &format!("Only {name}"), &mut track.solo, p.ok);
        }
        let volume = match n {
            Some(n) => &mut self.project.tracks[n].volume,
            None => &mut self.project.volume,
        };
        let line = Rect::from_min_max(pos2(inside.left(), inside.bottom() - 24.0), inside.max - vec2(10.0, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(line).layout(Layout::left_to_right(Align::Center)).id_salt(key), |ui| {
            let slider = Slider::new(volume, -40.0..=12.0).show_value(false);
            let response = slider_style(ui, line.width() - 52.0, slider).accessible_name(format!("Volume of {name}"));
            if response.double_clicked() {
                *volume = 0.0;
            }
            response.on_hover_text("Volume. Double click to put it back.");
            ui.label(RichText::new(db(*volume)).font(mono(11.0)).color(p.ink_2));
        });
        // How loud it is right now.
        let meter = Rect::from_min_max(pos2(inside.right() - 4.0, inside.top()), inside.max);
        ui.painter().rect_filled(meter, 2.0, p.ground);
        let color = if level > 0.999 { p.crit } else if level > 0.8 { p.warn } else { p.ok };
        let top = meter.bottom() - meter.height() * level.min(1.0) as f32;
        ui.painter().rect_filled(Rect::from_min_max(pos2(meter.left(), top), meter.max), 2.0, color);
    }

    /// What the pointer does with the clips.
    fn handle(&mut self, ui: &Ui, lanes: Rect, x: impl Fn(f64) -> f32) {
        let time = |at: Pos2, left: f64, zoom: f64| left + f64::from(at.x - lanes.left()) / zoom;
        let mut asked = None;
        for (n, track) in self.project.tracks.iter().enumerate() {
            let lane = Rect::from_min_size(lanes.min + vec2(0.0, n as f32 * LANE), vec2(lanes.width(), LANE));
            let empty = ui.interact(lane, Id::NULL.with(("lane", track.id)), Sense::click());
            if empty.clicked() && let Some(at) = empty.interact_pointer_pos() {
                self.pick = Pick::Track(track.id);
                self.at = time(at, self.left, self.zoom).max(0.0);
            }
            for clip in &track.clips {
                let rect = Rect::from_x_y_ranges(x(clip.start)..=x(clip.end()), lane.shrink(5.0).y_range());
                // Its edges can be grabbed from just outside as well.
                let response = ui.interact(rect.expand2(vec2(3.0, 0.0)).intersect(lane), Id::NULL.with(("clip", clip.id)), Sense::click_and_drag());
                let name = &clip.recording.name;
                let picked = self.pick == Pick::Clip(clip.id);
                response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, picked, format!("{name} at {}", exact_clock(clip.start))));
                let grip_at = |at: Pos2| {
                    let near = |to: f64, reach: f32| (at.x - x(to)).abs() < reach;
                    if at.y < rect.top() + 16.0 && near(clip.start + clip.fade_in, EDGE) {
                        Grip::FadeIn
                    } else if at.y < rect.top() + 16.0 && near(clip.end() - clip.fade_out, EDGE) {
                        Grip::FadeOut
                    } else if near(clip.start, EDGE.min(rect.width() / 3.0)) {
                        Grip::Start
                    } else if near(clip.end(), EDGE.min(rect.width() / 3.0)) {
                        Grip::End
                    } else {
                        Grip::Move(time(at, self.left, self.zoom) - clip.start)
                    }
                };
                if response.is_pointer_button_down_on() || response.secondary_clicked() || response.gained_focus() {
                    self.pick = Pick::Clip(clip.id);
                }
                if response.drag_started() {
                    self.grip = ui.input(|i| i.pointer.press_origin()).map(|at| (clip.id, grip_at(at)));
                }
                let held = self.grip.filter(|(id, _)| *id == clip.id).map(|(_, grip)| grip);
                if let Some(grip) = held.or(response.hover_pos().map(grip_at)) {
                    ui.ctx().set_cursor_icon(match grip {
                        Grip::Start | Grip::End => CursorIcon::ResizeHorizontal,
                        Grip::FadeIn | Grip::FadeOut => CursorIcon::PointingHand,
                        Grip::Move(_) if held.is_some() => CursorIcon::Grabbing,
                        Grip::Move(_) => CursorIcon::Grab,
                    });
                }
                response.context_menu(|ui| {
                    if ui.add_enabled(clip.has(self.at), Button::new("Split at the line")).clicked() {
                        asked = Some((clip.id, 's'));
                    }
                    if ui.button("Duplicate").clicked() {
                        asked = Some((clip.id, 'd'));
                    }
                    if ui.button("Delete").clicked() {
                        asked = Some((clip.id, 'x'));
                    }
                });
            }
        }
        match asked {
            Some((_, 's')) => self.split(),
            Some((id, 'd')) => self.duplicate(id),
            Some(_) => self.delete(),
            None => {}
        }

        if !ui.input(|i| i.pointer.primary_down()) {
            (self.grip, self.snapped) = (None, None);
        }
        let Some(((id, grip), at)) = self.grip.zip(ui.input(|i| i.pointer.interact_pos())) else { return };
        let now = time(at, self.left, self.zoom);
        let Some(home) = self.project.home(id) else { return };
        match grip {
            Grip::Move(held) => {
                let length = self.project.clip(id).map_or(0.0, |clip| clip.seconds());
                let start = (now - held).max(0.0);
                // Either end can stick, and the start goes first.
                let mut to = self.snap(start, id);
                if self.snapped.is_none() {
                    to = self.snap(start + length, id) - length;
                }
                let lane = ((at.y - lanes.top()) / LANE).floor().max(0.0) as usize;
                let lane = lane.min(self.project.tracks.len().saturating_sub(1));
                if let Some(clip) = self.project.clip(id) {
                    clip.start = to.max(0.0);
                }
                if lane != home && let Some(clip) = self.project.clip(id).cloned() {
                    self.project.remove(id);
                    self.project.tracks[lane].clips.push(clip);
                }
            }
            Grip::Start | Grip::End => {
                let to = self.snap(now, id);
                if let Some(clip) = self.project.clip(id) {
                    clip.trim(grip == Grip::End, to);
                }
            }
            Grip::FadeIn | Grip::FadeOut => {
                if let Some(clip) = self.project.clip(id) {
                    if grip == Grip::FadeIn {
                        clip.fade_in = (now - clip.start).clamp(0.0, clip.seconds() - clip.fade_out);
                    } else {
                        clip.fade_out = (clip.end() - now).clamp(0.0, clip.seconds() - clip.fade_in);
                    }
                }
            }
        }
    }

    fn paint_clip(&self, painter: &Painter, lane: Rect, track: &Track, clip: &Clip, x: impl Fn(f64) -> f32) {
        let p = Palette::of(painter.ctx());
        let heard = self.project.is_heard(track);
        let picked = self.pick == Pick::Clip(clip.id);
        let rect = Rect::from_x_y_ranges(x(clip.start)..=x(clip.end()), lane.shrink(5.0).y_range());
        let painter = painter.with_clip_rect(rect.expand(1.0).intersect(painter.clip_rect()));
        let strength = if heard { 1.0 } else { 0.4 };
        // See through, so two that overlap both show.
        painter.rect_filled(rect, 6.0, p.accent.gamma_multiply(if picked { 0.62 } else { 0.4 } * strength));
        let wave = Rect::from_min_max(rect.min + vec2(0.0, 18.0), rect.max - vec2(0.0, 3.0));
        let ink = Stroke::new(1.2, p.accent_ink.lerp_to_gamma(p.ink, 0.35).gamma_multiply(strength * 0.85));
        let fades = track.fades(clip);
        let shown = rect.x_range().intersection(painter.clip_rect().x_range());
        // Counted from its own start, so it doesn't shimmer when it moves.
        let first = ((shown.min - rect.left()) / 2.0).floor().max(0.0) as u32;
        for n in first..=((shown.max - rect.left()) / 2.0).max(0.0) as u32 {
            let across = n as f32 * 2.0;
            let at = clip.start + f64::from(across) / self.zoom;
            let loud = clip.level(fades, at, at + 2.0 / self.zoom).min(1.0) as f32;
            let half = (wave.height() / 2.0 * loud).max(0.5);
            painter.vline(rect.left() + across, wave.center().y - half..=wave.center().y + half, ink);
        }
        let line = Stroke::new(1.5, p.ink.gamma_multiply(strength));
        let (fade_in, fade_out) = (x(clip.start + fades.0), x(clip.end() - fades.1));
        if fades.0 > 0.0 {
            painter.line_segment([rect.left_bottom(), pos2(fade_in, rect.top())], line);
        }
        if fades.1 > 0.0 {
            painter.line_segment([pos2(fade_out, rect.top()), rect.right_bottom()], line);
        }
        // Next to the dots of the fades.
        let left = shown.min.max(rect.left()) + 15.0;
        let room = rect.right() - 15.0 - left;
        let mut name = clip.recording.name.clone();
        if clip.speed != 1.0 {
            name += &format!("  {:.2}x", clip.speed);
        }
        let ink = p.ink.gamma_multiply(strength);
        if room > 12.0 {
            widgets::short_text(&painter, pos2(left, rect.top() + 10.0), name, sans(12.0), ink, room);
        }
        let edge = if picked { Stroke::new(2.0, p.accent_ink) } else { Stroke::new(1.0, p.accent_hover.gamma_multiply(strength)) };
        painter.rect_stroke(rect, 6.0, edge, StrokeKind::Inside);
        let hovered = painter.ctx().pointer_hover_pos().is_some_and(|at| rect.contains(at));
        if picked || hovered {
            for at in [x(clip.start + clip.fade_in).max(rect.left() + 6.0), x(clip.end() - clip.fade_out).min(rect.right() - 6.0)] {
                painter.circle(pos2(at, rect.top() + 6.0), 4.5, p.ground, Stroke::new(2.0, p.ink));
            }
        }
    }

    /// Everything from left to right, with the part that shows on top of it.
    fn overview(&mut self, ui: &Ui, rect: Rect, whole: f64) {
        let p = Palette::of(ui.ctx());
        let shows = f64::from(rect.width()) / self.zoom;
        let part = |seconds: f64| rect.left() + rect.width() * (seconds / whole).clamp(0.0, 1.0) as f32;
        let response = ui.interact(rect, Id::NULL.with("overview"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::slider(true, self.left, "Scroll"));
        if let Some(at) = response.interact_pointer_pos() {
            let middle = f64::from((at.x - rect.left()) / rect.width()) * whole;
            self.left = middle - shows / 2.0;
        }
        self.left = self.left.clamp(0.0, (whole - shows).max(0.0));
        ui.painter().rect_filled(rect, 4.0, p.surface);
        let each = (rect.height() - 6.0) / self.project.tracks.len().max(1) as f32;
        for (n, track) in self.project.tracks.iter().enumerate() {
            for clip in &track.clips {
                let y = rect.top() + 3.0 + each * (n as f32 + 0.5);
                ui.painter().hline(part(clip.start)..=part(clip.end()), y, Stroke::new((each - 1.0).max(1.0), p.accent));
            }
        }
        let window = Rect::from_x_y_ranges(part(self.left)..=part(self.left + shows), rect.y_range());
        let edge = if response.hovered() || response.dragged() { p.ink } else { p.ink_3 };
        ui.painter().rect_stroke(window, 4.0, Stroke::new(1.5, edge), StrokeKind::Inside);
        response.on_hover_cursor(CursorIcon::Grab);
    }

    fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let p = Palette::of(&ctx);
        self.follow(&ctx);
        let heard = self.at;
        self.keys(ui);
        let end = self.project.seconds();
        // A little empty room after the end, to put something there.
        let whole = (end * 1.08).max(10.0).max(self.at);
        let fit = f64::from(ui.available_width() - HEAD) / whole;
        self.zoom = if self.fitted { fit } else { self.zoom.max(fit) };
        self.transport(ui, fit);

        let space = ui.available_rect_before_wrap();
        ui.painter().rect_filled(space, 10.0, p.surface.lerp_to_gamma(p.ground, 0.5));
        let left = space.left() + HEAD;
        let width = space.right() - left;
        // The next page when the line gets to the side.
        let shows = f64::from(width) / self.zoom;
        if self.player.is_some() && !(self.left..=self.left + shows).contains(&self.at) {
            self.left = self.at;
        }
        if let Some(at) = ctx.pointer_hover_pos().filter(|at| space.contains(*at)) {
            let (scroll, zoom, shift) = ctx.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers.shift));
            let before = self.zoom;
            self.zoom = (self.zoom * f64::from(zoom)).clamp(fit, CLOSEST.max(fit));
            self.zoom_around(self.left + f64::from((at.x - left).max(0.0)) / before, before);
            if zoom != 1.0 {
                self.fitted = self.zoom <= fit * 1.001;
            }
            let aside = if shift && scroll.x == 0.0 { scroll.y } else { scroll.x };
            self.left -= f64::from(aside) / self.zoom;
        }
        let bar = Rect::from_min_max(pos2(left, space.bottom() - 26.0), space.max - vec2(0.0, 4.0));
        self.overview(ui, bar.shrink2(vec2(4.0, 0.0)), whole);
        let ruler = Rect::from_min_size(pos2(left, space.top()), vec2(width, RULER));
        self.ruler(ui, ruler);

        let body = Rect::from_min_max(pos2(space.left(), ruler.bottom()), pos2(space.right(), bar.top() - 6.0));
        let bottom = ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.lanes(ui, left, body)).inner
        });
        let bottom = bottom.inner.min(body.bottom());
        let x = ruler.left() + ((self.at - self.left) * self.zoom) as f32;
        let over = ui.painter().with_clip_rect(Rect::from_min_max(ruler.min - vec2(6.0, 0.0), body.max));
        if x >= ruler.left() - 1.0 {
            over.vline(x, ruler.center().y..=bottom, Stroke::new(1.5, p.ink));
            over.circle_filled(pos2(x, ruler.center().y), 4.5, p.ink);
        }
        if let Some(at) = self.snapped {
            let x = ruler.left() + ((at - self.left) * self.zoom) as f32;
            over.vline(x, body.top()..=bottom, Stroke::new(1.0, p.warn));
        }
        ui.allocate_rect(space, Sense::hover());
        // Somebody went to another moment.
        if self.at != heard && let Some(player) = &mut self.player {
            player.seek(self.at);
        }
        self.remember(&ctx);
    }

    /// The tracks below each other, and the mix under them. Returns where they end.
    fn lanes(&mut self, ui: &mut Ui, left: f32, body: Rect) -> f32 {
        let p = Palette::of(ui.ctx());
        let tracks = self.project.tracks.len();
        let high = (tracks + 1) as f32 * LANE;
        let (area, _) = ui.allocate_exact_size(vec2(body.width(), high.max(body.height())), Sense::hover());
        let row = |n: usize| Rect::from_min_size(area.min + vec2(0.0, n as f32 * LANE), vec2(area.width(), LANE));
        let lanes = Rect::from_min_max(pos2(left, area.top()), pos2(area.right(), row(tracks).top()));
        if tracks == 0 {
            widgets::dashed_frame(ui.painter(), area.shrink(14.0), p.line.lerp_to_gamma(p.accent, 0.5));
            let text = "Drop audio or videos here, or add files";
            ui.painter().text(area.center(), Align2::CENTER_CENTER, text, sans(14.0), p.ink_2);
            return area.top();
        }
        for n in 0..=tracks {
            let head = Rect::from_min_max(row(n).min, pos2(left, row(n).bottom()));
            self.head(ui, head, (n < tracks).then_some(n));
        }
        let (from, zoom) = (self.left, self.zoom);
        let x = move |seconds: f64| left + ((seconds - from) * zoom) as f32;
        self.handle(ui, lanes, x);

        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(Rect::everything_right_of(left)));
        for (n, track) in self.project.tracks.iter().enumerate() {
            let mut clips: Vec<_> = track.clips.iter().collect();
            clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            for clip in clips {
                self.paint_clip(&painter, row(n), track, clip, x);
            }
        }
        // All of it together, red where it is too loud.
        let mix = Rect::from_min_max(pos2(left, row(tracks).top()), row(tracks).max).shrink2(vec2(0.0, 12.0));
        for n in 0..(mix.width() / 2.0) as u32 {
            let across = f64::from(n) * 2.0;
            let at = self.left + across / self.zoom;
            let loud = self.sound.as_ref().map_or(0.0, |sound| sound.peak(at, at + 2.0 / self.zoom));
            if loud == 0.0 {
                continue;
            }
            let half = (mix.height() / 2.0 * loud.min(1.0) as f32).max(0.5);
            let ink = Stroke::new(1.2, if loud > 0.999 { p.crit } else { p.ink_3 });
            painter.vline(mix.left() + across as f32, mix.center().y - half..=mix.center().y + half, ink);
        }
        for n in 0..=tracks {
            let strong = if n == tracks { 2.0 } else { 1.0 };
            ui.painter().hline(area.x_range(), row(n).top(), Stroke::new(strong, p.line));
        }
        ui.painter().hline(area.x_range(), row(tracks).bottom(), Stroke::new(1.0, p.line));
        let rest = Rect::from_min_max(pos2(area.left(), row(tracks).bottom()), area.max).shrink(14.0);
        if rest.height() > 44.0 {
            widgets::dashed_frame(ui.painter(), rest, p.line.lerp_to_gamma(p.accent, 0.5));
            let text = "Drop audio or a video here for a new track";
            ui.painter().text(rest.center(), Align2::CENTER_CENTER, text, sans(13.5), p.ink_3);
        }
        row(tracks).bottom()
    }
}

impl App {
    /// Whether the audio editor is what the window shows.
    pub fn is_mixing(&self) -> bool {
        self.mixer.open && self.settings.tool == Tool::Audio
    }

    pub fn mixer_header(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin { left: 20, right: 14, top: 14, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                widgets::path_title(ui, "~/audio/", "editor");
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // In a small window the title needs the room.
                    let back = if ui.available_width() < 400.0 { "Back" } else { "Back to the queue" };
                    if button(ui, None, back, Weight::Normal).clicked() {
                        self.mixer.open = false;
                    }
                    if button(ui, Some(Icon::Plus), "Add track", Weight::Normal).clicked() {
                        self.mixer.add_track();
                    }
                    if button(ui, Some(Icon::Plus), "Add files", Weight::Normal).clicked() {
                        self.pick(Files::Files);
                    }
                });
            });
        });
    }

    pub fn mixer_editor(&mut self, ui: &mut Ui) {
        let margin = Margin { left: 14, right: 14, top: 0, bottom: 14 };
        Frame::new().inner_margin(margin).show(ui, |ui| self.mixer.show(ui));
        if let Some(thread) = self.mixer.refresh(&self.mail) {
            self.keep(thread);
        }
        if let Some(news) = self.mixer.news.take() {
            self.say(ui.ctx(), news);
        }
    }

    /// Open the editor. The queue comes along the first time.
    pub fn open_mixer(&mut self) {
        self.mixer.open = true;
        if self.mixer.is_empty() {
            let files: Vec<_> = self.used().map(|job| job.path.clone()).collect();
            self.mix_files(files);
        }
    }

    pub fn mix_files(&mut self, files: Vec<PathBuf>) {
        if !files.is_empty() {
            work::read_recordings(self.mail.clone(), files);
        }
    }

    /// What to make of the project, and which file.
    pub fn mix_to_export(&self) -> Option<(Recipe, PathBuf)> {
        let folder = Some(self.settings.outdir.trim()).filter(|folder| !folder.is_empty()).map(PathBuf::from);
        let project = &self.mixer.project;
        Some((project.recipe()?, project.output(&self.settings, folder.as_deref())?))
    }

    /// "3 tracks  ·  0:48"
    pub fn mixer_summary(&self) -> String {
        let project = &self.mixer.project;
        let tracks = project.tracks.len();
        if tracks == 0 {
            return String::new();
        }
        format!("{tracks} {}  ·  {}", if tracks == 1 { "track" } else { "tracks" }, clock(project.seconds()))
    }

    /// On the right: the selected clip, its track, and what that goes through.
    pub fn mixer_panel(&mut self, ui: &mut Ui) {
        let Self { mixer, settings, .. } = self;
        let edge = ui.max_rect().right();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let right = 18 - (edge - ui.max_rect().right()) as i8;
            Frame::new().inner_margin(Margin { left: 0, right, top: 0, bottom: 12 }).show(ui, |ui| {
                let Mixer { project, pick, closed, next_id, .. } = mixer;
                if let Pick::Clip(id) = *pick
                    && let Some(clip) = project.clip(id)
                {
                    heading(ui, &format!("clip: {}", clip.recording.name));
                    amount(ui, "Volume", &mut clip.gain, -40.0..=12.0, 0.0, db, true, "Only this clip.");
                    let (most_in, most_out) = (clip.seconds() - clip.fade_out, clip.seconds() - clip.fade_in);
                    amount(ui, "Fade in", &mut clip.fade_in, 0.0..=most_in.max(0.0), 0.0, tenths, true, "Or drag the dot in the corner of the clip.");
                    amount(ui, "Fade out", &mut clip.fade_out, 0.0..=most_out.max(0.0), 0.0, tenths, true, "Or drag the dot in the corner of the clip.");
                    let speed = |speed: f64| format!("{speed:.2}x");
                    let before = clip.speed;
                    amount(ui, "Speed", &mut clip.speed, 0.5..=2.0, 1.0, speed, true, "Makes the clip shorter or longer.");
                    if clip.speed != before {
                        clip.keep_fades();
                    }
                    let tip = "Like a record that turns faster or slower. Turn it on for nightcore, or for slowed with a reverb.";
                    widgets::check(ui, &mut clip.record, "Pitch follows the speed", true, tip);
                }
                let home = match *pick {
                    Pick::Clip(id) => project.home(id),
                    Pick::Track(id) => project.tracks.iter().position(|track| track.id == id),
                    Pick::Mix => None,
                };
                let mut remove = false;
                if let Some(home) = home {
                    let track = &mut project.tracks[home];
                    heading(ui, &format!("track: {}", track.name));
                    row(ui, "Name", |ui, label| {
                        let width = ui.available_width();
                        field(ui, &mut track.name, "name", width, label)
                    });
                    amount(ui, "Volume", &mut track.volume, -40.0..=12.0, 0.0, db, true, "");
                    let side = |value: f64| match value {
                        ..-0.5 => format!("L {:.0}", -value),
                        0.5.. => format!("R {value:.0}"),
                        _ => "middle".into(),
                    };
                    amount(ui, "Balance", &mut track.balance, -100.0..=100.0, 0.0, side, true, "To the left or to the right ear.");
                    heading(ui, &format!("effects on {}", track.name));
                    rack(ui, &mut track.effects, closed, next_id);
                    ui.add_space(12.0);
                    remove = button(ui, None, "Remove this track", Weight::Normal).clicked();
                } else {
                    // Also when what was selected is gone.
                    *pick = Pick::Mix;
                    heading(ui, "save as");
                    let formats: Vec<_> = AudFormat::ALL.iter().copied().filter(|format| *format != AudFormat::Copy).collect();
                    if settings.aud_format == AudFormat::Copy {
                        settings.aud_format = AudFormat::Mp3;
                    }
                    menu_of(ui, "Format", &mut settings.aud_format, &formats, true, "");
                    let lossy = settings.aud_format.is_lossy();
                    menu(ui, "Quality", &mut settings.aud_quality, lossy, "");
                    heading(ui, "mix");
                    amount(ui, "Volume", &mut project.volume, -40.0..=12.0, 0.0, db, true, "Everything together, before the effects on it.");
                    heading(ui, "effects on the whole mix");
                    rack(ui, &mut project.effects, closed, next_id);
                }
                if remove && let Some(home) = home {
                    project.tracks.remove(home);
                    *pick = Pick::Mix;
                }
            });
        });
    }
}
