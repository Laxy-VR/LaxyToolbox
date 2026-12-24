//! The window: tools on the left, the queue in the middle, settings on the
//! right, and what happens next along the bottom.

use crate::app::{Answer, App, Ask, CropEdit, Job, Status, View, crop_box, dragged, on_picture, row_id};
use crate::loops::{Placed, turned_image};
use crate::theme::{Icon, Palette, medium, mono, sans};
use crate::tools::{self, Cx, fit_image, fitted};
use crate::widgets::{self, Weight, button, heading, icon_button, icon_button_at};
use crate::work::{self, Mail, Pick, Slot};
use eframe::egui::*;
use laxy_core::config::builtin_presets;
use laxy_core::media::Kind;
use laxy_core::notes::note;
use laxy_core::options::*;
use laxy_core::text::{clock, human_size};

const ROW: f32 = 76.0;
const NAV: f32 = 38.0;
/// Below this the tools on the left are icons only.
const ROOMY: f32 = 1100.0;
/// The narrowest the settings on the right get.
const MIN_SETTINGS: f32 = 356.0;

/// What was asked for in a row's menu or by its buttons.
#[derive(Clone, Copy)]
enum RowAct {
    Remove,
    Open,
    Reveal,
    Copy,
    CopyPicture,
    Unpark,
    Crop,
}

impl Job {
    /// "1920×1080 · 30 fps · 0:10 · h264 / aac"
    fn facts(&self) -> String {
        let Some(info) = &self.info else { return String::new() };
        let mut facts = Vec::new();
        if info.width > 0 && self.kind != Kind::Audio {
            facts.push(format!("{}×{}", info.width, info.height));
        }
        if matches!(self.kind, Kind::Video | Kind::Gif) && info.fps > 0.0 {
            facts.push(format!("{} fps", (info.fps * 10.0).round() / 10.0));
        }
        if self.kind != Kind::Image && info.duration > 0.0 {
            facts.push(clock(info.duration));
        }
        let video = info.video_codec.as_deref().filter(|_| self.kind != Kind::Audio);
        let codecs: Vec<_> = video.into_iter().chain(info.audio_codec.as_deref()).collect();
        facts.push(codecs.join(" / "));
        facts.join("  ·  ")
    }
}

impl App {
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.input(ui);
        let p = Palette::of(&ctx);
        let flat = |fill| Frame::new().fill(fill);
        let roomy = ui.available_width() >= ROOMY;
        if !self.is_mixing() || self.view == View::Settings {
            self.mixer.pause();
        }

        let (width, margin) = if roomy { (206.0, 12) } else { (60.0, 9) };
        Panel::left("tools").exact_size(width).resizable(false).show_separator_line(false)
            .frame(flat(p.surface).inner_margin(Margin::symmetric(margin, 16)))
            .show(ui, |ui| self.sidebar(ui, roomy));
        // Also behind the settings, so a running batch never disappears.
        Panel::bottom("run").exact_size(72.0).resizable(false).show_separator_line(false)
            .frame(flat(p.surface).inner_margin(Margin::symmetric(20, 0)))
            .show(ui, |ui| self.footer(ui));
        if self.view == View::Settings {
            CentralPanel::no_frame().frame(flat(p.ground).inner_margin(28)).show(ui, |ui| {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.preferences(ui));
            });
        } else {
            self.follow_joining();
            // Drag its edge to change it. The queue always keeps enough room.
            let most = (ui.available_width() - 480.0).clamp(MIN_SETTINGS, 640.0);
            let panel = Panel::right("settings")
                .default_size(self.config.prefs.panel.unwrap_or(430.0).min(most))
                .size_range(MIN_SETTINGS..=most)
                .resizable(true)
                .show_separator_line(false)
                .frame(flat(p.surface).inner_margin(Margin { left: 18, right: 6, top: 14, bottom: 0 }))
                .show(ui, |ui| if self.is_mixing() { self.mixer_panel(ui) } else { self.inspector(ui) });
            let width = panel.response.rect.width();
            // A small window makes it narrower for now, which isn't a choice.
            if width < most {
                self.config.prefs.panel = Some(width);
            }
            CentralPanel::no_frame().frame(flat(p.ground)).show(ui, |ui| {
                if self.crop.is_some() {
                    Frame::new().inner_margin(20).show(ui, |ui| self.crop_editor(ui));
                    return;
                }
                if self.is_mixing() {
                    self.mixer_header(ui);
                    self.mixer_editor(ui);
                    return;
                }
                self.header(ui);
                if self.is_staged() {
                    // The queue keeps a few rows, the rest is for the picture.
                    let most = match ui.available_height() {
                        ..480.0 => 1,
                        ..840.0 => 2,
                        _ => 3,
                    };
                    let rows = self.jobs.len().min(most) as f32;
                    Panel::bottom("queue").exact_size(rows * (ROW + 6.0)).resizable(false)
                        .show_separator_line(false).frame(Frame::new())
                        .show(ui, |ui| self.queue(ui));
                    let margin = Margin { left: 14, right: 14, top: 0, bottom: 8 };
                    Frame::new().inner_margin(margin).show(ui, |ui| self.show_stage(ui));
                } else {
                    self.queue(ui);
                }
            });
        }
        if !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            let size = ctx.content_rect().size() * ctx.zoom_factor();
            self.config.prefs.window = Some((size.x, size.y));
        }
        self.question(&ctx);
        self.drop_hint(&ctx);
    }

    fn sidebar(&mut self, ui: &mut Ui, roomy: bool) {
        let p = Palette::of(ui.ctx());
        ui.spacing_mut().item_spacing.y = 4.0;
        if roomy {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let brand = FontId::new(15.0, FontFamily::Name("brand".into()));
                ui.label(RichText::new("Laxy's Toolbox").font(brand).color(p.accent_ink));
            });
            ui.add_space(14.0);
        }

        let active = match self.view {
            View::Tool => Tool::ALL.iter().position(|t| *t == self.settings.tool),
            View::Settings => None,
        };
        let top = ui.cursor().top();
        let mark = ui.painter().add(Shape::Noop);
        for &tool in Tool::ALL {
            let page = tools::page(tool);
            let count = self.jobs.iter().filter(|j| !j.is_parked() && (page.accepts)(j)).count();
            let here = self.view == View::Tool && self.settings.tool == tool;
            if nav_entry(ui, page.icon, page.name, count, here, roomy).clicked() {
                self.open_tool(tool);
            }
        }
        // The highlight slides to the tool you picked.
        if let Some(active) = active {
            let at = ui.ctx().animate_value_with_time(Id::NULL.with("nav"), active as f32, 0.16);
            let y = top + at * (NAV + ui.spacing().item_spacing.y);
            let rect = Rect::from_min_size(pos2(ui.min_rect().left(), y), vec2(ui.available_width(), NAV));
            let fill = p.raised.lerp_to_gamma(p.accent, 0.35);
            let edge = Stroke::new(1.0, p.accent);
            ui.painter().set(mark, epaint::RectShape::new(rect, 8.0, fill, edge, StrokeKind::Inside));
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            self.version(ui, roomy);
            let here = self.view == View::Settings;
            if nav_entry(ui, Icon::Gear, "settings", 0, here, roomy).clicked() {
                self.view = if here { View::Tool } else { View::Settings };
            }
        });
    }

    fn version(&mut self, ui: &mut Ui, roomy: bool) {
        let p = Palette::of(ui.ctx());
        if let Some(at) = self.updating {
            ui.label(RichText::new(format!("{:.0}%", at * 100.0)).font(mono(11.5)).color(p.accent_ink))
                .on_hover_text("Downloading the update");
        } else if let Some(update) = &self.update {
            let text = if roomy { format!("Update to {}", update.tag) } else { "New".into() };
            if ui.add(Button::new(RichText::new(text).size(12.5))).clicked() {
                self.ask = Some(Ask::Update);
            }
        } else if roomy {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let version = format!("v{}", env!("CARGO_PKG_VERSION"));
                ui.label(RichText::new(version).font(mono(11.5)).color(p.ink_3));
            });
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let page = self.page();
        Frame::new().inner_margin(Margin { left: 20, right: 14, top: 14, bottom: 10 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                widgets::path_title(ui, "~/", page.name);
                let (cursor, _) = ui.allocate_exact_size(vec2(15.0, 18.0), Sense::hover());
                let block = Rect::from_min_size(cursor.min + vec2(5.0, 0.0), vec2(8.0, 18.0));
                ui.painter().rect_filled(block, 1.0, p.accent);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.queue_menu(ui);
                    // Links are what a download starts from.
                    if self.settings.tool == Tool::Download {
                        return;
                    }
                    let shown = self.config.prefs.preview;
                    let tip = if shown { "Hide the preview" } else { "Show the preview" };
                    if icon_button(ui, Icon::Stage, tip).clicked() {
                        self.config.prefs.preview = !shown;
                    }
                    if self.settings.tool == Tool::Audio && button(ui, Some(Icon::Wave), "Editor", Weight::Normal).clicked() {
                        self.open_mixer();
                    }
                    if button(ui, Some(Icon::Folder), "Add folder", Weight::Normal).clicked() {
                        self.pick(Pick::Folder);
                    }
                    if button(ui, Some(Icon::Plus), "Add files", Weight::Normal).clicked() {
                        self.pick(Pick::Files);
                    }
                });
            });
        });
    }

    fn queue_menu(&mut self, ui: &mut Ui) {
        let more = icon_button(ui, Icon::More, "Queue actions");
        Popup::menu(&more).show(|ui| {
            let is_done = |j: &Job| matches!(j.status, Status::Done { .. } | Status::Joined);
            let mut remove: Vec<_> = Vec::new();
            if ui.add_enabled(self.jobs.iter().any(is_done), Button::new("Clear finished")).clicked() {
                remove = self.jobs.iter().filter(|j| is_done(j)).map(|j| j.id).collect();
            }
            if ui.add_enabled(!self.jobs.is_empty(), Button::new("Clear everything")).clicked() {
                remove = self.jobs.iter().map(|j| j.id).collect();
            }
            for id in remove {
                self.remove(id);
            }
        });
    }

    fn queue(&mut self, ui: &mut Ui) {
        if self.jobs.is_empty() {
            self.empty(ui);
            return;
        }
        let (mut act, mut swap) = (None, None);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Under the preview it is exactly as high as a few rows.
            let bottom = if self.is_staged() { 4 } else { 14 };
            Frame::new().inner_margin(Margin { left: 14, right: 14, top: 2, bottom }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for at in 0..self.jobs.len() {
                    let id = self.jobs[at].id;
                    let (response, asked) = self.queue_row(ui, at);
                    act = act.or(asked.map(|asked| (id, asked)));
                    // Selected with a key, or by the app itself.
                    if self.selected == Some(id) && self.seen != self.selected {
                        self.seen = self.selected;
                        response.scroll_to_me(None);
                    }
                    if response.clicked() || response.drag_started() || response.secondary_clicked() {
                        self.selected = Some(id);
                    }
                    if response.double_clicked() && !self.jobs[at].results().is_empty() {
                        act = Some((id, RowAct::Open));
                    }
                    if response.dragged()
                        && let Some(pointer) = response.interact_pointer_pos()
                    {
                        if pointer.y < response.rect.top() - 6.0 && at > 0 {
                            swap = Some((at, at - 1));
                        } else if pointer.y > response.rect.bottom() + 6.0 && at + 1 < self.jobs.len() {
                            swap = Some((at, at + 1));
                        }
                    }
                }
            });
        });
        if let Some((a, b)) = swap {
            self.jobs.swap(a, b);
        }
        let Some((id, act)) = act else { return };
        let files = self.job(id).map(|j| j.results().to_vec()).unwrap_or_default();
        match act {
            RowAct::Remove => self.remove(id),
            RowAct::Open | RowAct::Reveal => {
                if let Some(file) = files.first() {
                    work::open(&self.mail, file, matches!(act, RowAct::Reveal));
                }
            }
            RowAct::Copy => self.copy(ui.ctx(), &files),
            RowAct::CopyPicture => {
                if let Some(file) = files.first() {
                    work::copy_picture(self.mail.clone(), file.clone());
                }
            }
            RowAct::Unpark => {
                if let Some(link) = self.jobs.iter_mut().find(|j| j.id == id).and_then(|j| j.link.as_mut()) {
                    link.parked = false;
                }
            }
            RowAct::Crop => self.edit_crop(id),
        }
    }

    /// One file. Returns its response and what was asked of it.
    fn queue_row(&self, ui: &mut Ui, at: usize) -> (Response, Option<RowAct>) {
        let p = Palette::of(ui.ctx());
        let job = &self.jobs[at];
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW));
        let id = row_id(job.id);
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let selected = self.selected == Some(job.id);
        response.widget_info(|| {
            let state = match &job.status {
                Status::Reading => "reading".to_owned(),
                Status::Ready => job.facts(),
                Status::Failed(problem) => problem.clone(),
                Status::Waiting => "waiting".into(),
                Status::Running(done) => format!("{:.0}%", done * 100.0),
                Status::Done { size, .. } => format!("done, {}", human_size(*size)),
                Status::Joined => "joined into the first file".into(),
            };
            WidgetInfo::selected(Role::ListBoxOption, true, selected, format!("{}, {state}", job.name))
        });
        if !ui.is_rect_visible(rect) {
            return (response, None);
        }
        // Downloading doesn't touch the queue, so nothing in it is skipped.
        let download = self.settings.tool == Tool::Download;
        let used = download || (!job.is_parked() && (self.page().accepts)(job));
        let hover = ui.ctx().animate_bool(id.with("hover"), response.contains_pointer());
        let fill = if selected {
            p.surface.lerp_to_gamma(p.accent, 0.2)
        } else {
            p.surface.lerp_to_gamma(p.raised, hover)
        };
        let edge = if selected { p.accent } else { p.line.gamma_multiply(0.7) };
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect(rect, 10.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);

        let strength = if used { 1.0 } else { 0.6 };
        let faint = |c: Color32| c.gamma_multiply(strength);

        let thumb = Rect::from_min_size(rect.min + vec2(11.0, 12.0), vec2(92.0, 52.0));
        painter.rect_filled(thumb, 6.0, p.ground);
        match &job.thumb {
            Some(texture) => {
                let mut dimmed = painter.clone();
                dimmed.multiply_opacity(strength);
                fit_image(&dimmed, thumb, texture, 4.0);
            }
            None => {
                let icon = match job.kind {
                    Kind::Video => Icon::Film,
                    Kind::Gif => Icon::Loop,
                    Kind::Image => Icon::Image,
                    Kind::Audio => Icon::Wave,
                };
                icon.paint(&painter, thumb.center(), 20.0, faint(p.ink_3));
            }
        }

        let mut act = None;
        let place = |n: f32| Rect::from_center_size(rect.right_center() - vec2(24.0 + 32.0 * n, 0.0), Vec2::splat(30.0));
        // A file in the middle of a batch can't be taken out of it.
        let fixed = job.is_busy() && job.info.is_some();
        if !fixed && icon_button_at(ui, place(0.0), id.with("close"), Icon::Close, "Remove").clicked() {
            act = Some(RowAct::Remove);
        }
        let mut buttons = 1.0;
        let finished = matches!(job.status, Status::Done { .. } | Status::Joined) || job.is_parked() && job.info.is_some();
        if finished {
            if icon_button_at(ui, place(1.0), id.with("copy"), Icon::Copy, "Copy the file").clicked() {
                act = Some(RowAct::Copy);
            }
            if icon_button_at(ui, place(2.0), id.with("folder"), Icon::Folder, "Show in its folder").clicked() {
                act = Some(RowAct::Reveal);
            }
            buttons = 3.0;
            if job.kind == Kind::Image && matches!(job.results(), [one] if Kind::of(one) == Some(Kind::Image)) {
                let tip = "Copy the picture itself, to paste it in a chat or a document";
                if icon_button_at(ui, place(3.0), id.with("copy picture"), Icon::Image, tip).clicked() {
                    act = Some(RowAct::CopyPicture);
                }
                buttons = 4.0;
            }
        }

        // Right side: what it weighs and what it will weigh.
        let right = place(buttons - 1.0).left() - 10.0;
        let say = |y: f32, text: &str, font: FontId, color: Color32| {
            painter.text(pos2(right, rect.top() + y), Align2::RIGHT_CENTER, text, font, color)
        };
        let source = job.info.as_ref().and_then(|i| i.size).unwrap_or(0);
        let change = |from: u64, to: u64| {
            if from == 0 {
                return None;
            }
            let pct = (1.0 - to as f64 / from as f64) * 100.0;
            Some(if pct.abs() < 0.5 {
                ("same size".to_owned(), p.ink_3)
            } else if pct >= 0.0 {
                (format!("{pct:.0}% smaller"), p.ok)
            } else {
                (format!("{:.0}% larger", -pct), p.warn)
            })
        };
        let sizes = |from: u64, to: u64, about: &str| {
            let text = format!("{} → {about}{}", human_size(from), human_size(to));
            let top = say(28.0, &text, mono(12.5), p.ink);
            if let Some((text, color)) = change(from, to) {
                say(48.0, &text, sans(12.5), color);
            }
            top
        };
        let left_of_sizes = match &job.status {
            Status::Reading => say(38.0, "reading…", mono(12.5), p.ink_3),
            Status::Failed(_) if job.info.is_none() && job.link.is_none() => {
                say(38.0, "can't read", mono(12.5), p.crit)
            }
            Status::Failed(_) => say(38.0, "failed", mono(12.5), p.crit),
            Status::Waiting => say(38.0, "waiting", mono(12.5), p.ink_3),
            Status::Running(done) => {
                say(38.0, &format!("{:.0}%", done * 100.0), mono(15.0), p.accent_ink)
            }
            Status::Joined => say(38.0, "joined", mono(12.5), p.ok),
            Status::Done { size, over_limit: true, .. } => {
                say(48.0, "over the limit", sans(12.5), p.warn);
                say(28.0, &human_size(*size), mono(12.5), p.ink)
            }
            Status::Done { size, from, .. } => sizes(*from, *size, ""),
            Status::Ready if job.is_parked() => {
                say(48.0, "downloaded", sans(12.5), p.ok);
                say(28.0, &human_size(source), mono(12.5), p.ink)
            }
            Status::Ready if !used => say(38.0, "skipped by this tool", sans(12.5), p.ink_3),
            Status::Ready => match self.estimate(job).filter(|_| self.uses(job)) {
                Some(to) => sizes(source, to, "~"),
                None => say(38.0, &human_size(source), mono(12.5), p.ink_2),
            },
        }
        .left();

        let left = thumb.right() + 14.0;
        // True when it had to be cut short.
        let line = |y: f32, text: String, font: FontId, color: Color32| {
            let mut job = epaint::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = epaint::text::TextWrapping::truncate_at_width((left_of_sizes - left - 16.0).max(40.0));
            let galley = painter.layout_job(job);
            let cut = galley.elided;
            painter.galley(pos2(left, rect.top() + y - galley.size().y / 2.0), galley, color);
            cut
        };
        let mut cut = line(28.0, job.name.clone(), medium(14.5), faint(p.ink));
        let mut whole = job.name.clone();
        if let Status::Failed(problem) = &job.status {
            cut |= line(49.0, problem.clone(), sans(12.5), p.crit);
            whole = format!("{whole}\n{problem}");
        } else {
            let mut facts = job.facts();
            let own = self.cut_of(job).parts().unwrap_or_default();
            let trims = matches!(self.settings.tool, Tool::Compress | Tool::Audio);
            match own.as_slice() {
                _ if !trims || !used => {}
                [] => {}
                [(start, end)] => {
                    let end = end.map_or("end".into(), clock);
                    facts = format!("{} to {end}  ·  {facts}", clock(*start));
                }
                parts => facts = format!("{} parts  ·  {facts}", parts.len()),
            }
            if job.crop.is_some() && self.settings.tool != Tool::Audio {
                facts = format!("cropped  ·  {facts}");
            }
            line(49.0, facts, mono(11.5), faint(p.ink_3));
        }
        let response = if cut { response.on_hover_text(whole) } else { response };

        if let Status::Running(done) = job.status {
            let track = Rect::from_min_max(pos2(left, rect.bottom() - 9.0), pos2(right, rect.bottom() - 6.0));
            painter.rect_filled(track, 2.0, p.ground);
            let filled = Rect::from_min_size(track.min, vec2(track.width() * done as f32, track.height()));
            painter.rect_filled(filled, 2.0, p.accent_ink);
        }
        widgets::focus_ring(ui, &response, 10.0);
        response.context_menu(|ui| {
            let mut item = |ui: &mut Ui, enabled: bool, text: &str, what: RowAct| {
                if ui.add_enabled(enabled, Button::new(text)).clicked() {
                    act = Some(what);
                }
            };
            let results = job.results();
            item(ui, !results.is_empty(), "Open", RowAct::Open);
            item(ui, !results.is_empty(), "Show in its folder", RowAct::Reveal);
            item(ui, !results.is_empty(), if results.len() > 1 { "Copy files" } else { "Copy file" }, RowAct::Copy);
            ui.separator();
            if job.is_parked() {
                item(ui, job.info.is_some(), "Use in the other tools", RowAct::Unpark);
            }
            let picture = job.info.as_ref().is_some_and(|i| i.width > 0) && job.kind != Kind::Audio;
            item(ui, picture && !fixed, "Crop…", RowAct::Crop);
            item(ui, !fixed, "Remove", RowAct::Remove);
        });
        (response, act)
    }

    fn empty(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let area = ui.available_rect_before_wrap().shrink2(vec2(20.0, 0.0));
        let area = Rect::from_min_max(area.min, area.max - vec2(0.0, 20.0));
        let painter = ui.painter().with_clip_rect(area);
        widgets::grid(&painter, area, p.line.gamma_multiply(0.45));
        widgets::dashed_frame(ui.painter(), area, p.line.lerp_to_gamma(p.accent, 0.5));
        let c = area.center();
        let download = self.settings.tool == Tool::Download;
        let (icon, title, hint) = if download {
            (Icon::Download, "Paste a link on the right", "Finished downloads show up here.")
        } else {
            (Icon::Plus, "Drop files or a folder here", "Videos, GIFs, images and audio, all in one queue.")
        };
        let plate = Rect::from_center_size(c, vec2(400.0, 160.0)).intersect(area.shrink(10.0));
        painter.rect_filled(plate, 12.0, p.ground);
        icon.paint(&painter, c - vec2(0.0, 40.0), 30.0, p.accent_ink);
        painter.text(c + vec2(0.0, 6.0), Align2::CENTER_CENTER, title, medium(18.0), p.ink);
        painter.text(c + vec2(0.0, 33.0), Align2::CENTER_CENTER, hint, sans(13.5), p.ink_3);
        if !download {
            let response = ui.interact(area, ui.scope_id().with("drop area"), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Choose files"));
            widgets::focus_ring(ui, &response, 0.0);
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.pick(Pick::Files);
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let page = self.page();
        let selected = self.selected_job().filter(|j| self.uses(j));
        // During a batch it is only gone for a while.
        let (playing, staged) = (self.is_staged(), self.config.prefs.preview);
        let advice = selected.and_then(|job| {
            Some(note(&job.name, job.kind, job.info.as_ref()?, job.crop, &self.settings, self.cut_of(job)))
        });
        // The editor shows the real thing, so there it has nothing to add.
        let film = self.settings.tool == Tool::Compress;
        if let Some(advice) = advice.filter(|a| !a.is_empty() && (film || !self.is_editing())) {
            Panel::bottom("advice").resizable(false).show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin { left: 0, right: 18, top: 10, bottom: 14 }))
                .show(ui, |ui| {
                    Frame::new().fill(p.ground).corner_radius(8).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(RichText::new(advice).size(13.0).color(p.ink_2));
                    });
                });
        }
        if self.settings.tool != Tool::Download {
            Frame::new().inner_margin(Margin { left: 0, right: 18, top: 0, bottom: 2 })
                .show(ui, |ui| self.presets(ui));
        }
        // Which file these settings are for, worked on as a copy.
        let at = self.jobs.iter().position(|j| Some(j.id) == self.selected && self.uses(j));
        let mut cut = match at {
            Some(at) => self.cut_of(&self.jobs[at]).clone(),
            None => self.settings.cut.clone(),
        };
        // Joined files share what is on them, whatever each of them keeps.
        let mut canvas = self.canvas().unwrap_or(cut.on(self.settings.tool)).clone();
        let one_loop = self.is_one_loop();
        let was_shared = self.same_cut;
        let before = (self.settings.crf, self.settings.audio);
        let mut action = None;
        let edge = ui.max_rect().right();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // As wide with a scroll bar as without one.
            let right = 18 - (edge - ui.max_rect().right()) as i8;
            Frame::new().inner_margin(Margin { left: 0, right, top: 0, bottom: 12 }).show(ui, |ui| {
                // Of the selected file, or else of the one with the most.
                let named = |j: &Job| Some(j.info.as_ref()?.audio_names.clone()).filter(|n| n.len() > 1);
                let tracks = at.and_then(|at| named(&self.jobs[at]));
                let tracks = tracks.or_else(|| self.jobs.iter().filter_map(named).max_by_key(Vec::len));
                let tracks = tracks.unwrap_or_default();
                let usable = self.jobs.iter().filter(|j| self.can_use(j)).count();
                let (photos, joined) = (self.has_photos(), self.joins());
                let mut cx = Cx {
                    s: &mut self.settings,
                    cut: &mut cut,
                    same_cut: &mut self.same_cut,
                    job: at.map(|at| &self.jobs[at]),
                    several: self.jobs.len() > 1,
                    tracks: &tracks,
                    usable,
                    photos,
                    joined,
                    canvas: &mut canvas,
                    layer: &mut self.layer,
                    fonts: &self.fonts,
                    gpus: &self.gpus,
                    gpus_pending: self.gpus_pending,
                    sampling: self.sample.is_some(),
                    staged,
                    editor: self.looping.as_mut().filter(|_| playing),
                    previews: &mut self.previews,
                    url: &mut self.url,
                    action: &mut action,
                };
                (page.settings)(ui, &mut cx);
            });
        });
        if one_loop && !self.same_cut {
            self.settings.cut.canvas = canvas;
        } else {
            *cut.on_mut(self.settings.tool) = canvas;
        }
        if self.same_cut {
            self.settings.cut = cut;
        } else if was_shared {
            // Going back to one range each: they all start from the shared one.
            for job in &mut self.jobs {
                job.cut = cut.clone();
            }
        } else if let Some(at) = at {
            self.jobs[at].cut = cut;
        }
        // Picked by hand: the next video must not undo it.
        self.tuned |= before != (self.settings.crf, self.settings.audio);
        if let Some(action) = action {
            self.act(ui.ctx(), action);
        }
    }

    fn presets(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let opener = widgets::button_wide(ui, "Presets");
        let popup = Popup::menu(&opener)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(opener.rect.width() - 14.0);
        popup.show(|ui| {
            let mut load = None;
            for (name, preset) in builtin_presets() {
                if ui.button(name).clicked() {
                    load = Some((name.to_owned(), preset));
                }
            }
            let mut remove = None;
            if !self.config.presets.is_empty() {
                ui.separator();
            }
            for (name, preset) in &self.config.presets {
                ui.horizontal(|ui| {
                    if ui.button(name).clicked()
                        && let Some(preset) = preset.as_object()
                    {
                        load = Some((name.clone(), preset.clone()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, &format!("Delete {name}")).clicked() {
                            remove = Some(name.clone());
                        }
                    });
                });
            }
            ui.separator();
            let label = ui.label(RichText::new("Save these settings as").color(p.ink_2)).id;
            ui.horizontal(|ui| {
                let width = ui.available_width() - 84.0;
                let field = widgets::field(ui, &mut self.preset_name, "Name", width, label);
                let name = self.preset_name.trim();
                let free = !name.is_empty() && builtin_presets().iter().all(|(taken, _)| *taken != name);
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let save = ui.add_enabled_ui(free, |ui| button(ui, None, "Save", Weight::Normal)).inner;
                if free && (enter || save.clicked()) {
                    self.save_preset(ui.ctx());
                    ui.close();
                }
            });
            if let Some(name) = remove {
                self.config.presets.remove(&name);
                self.save();
            }
            if let Some((name, preset)) = load {
                self.load_preset(ui.ctx(), &name, &preset);
                ui.close();
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let page = self.page();
        let bounds = ui.max_rect().expand2(vec2(20.0, 0.0));
        ui.painter().hline(bounds.x_range(), bounds.top(), Stroke::new(1.0, p.line));
        let usable = self.used().count();
        let download = self.settings.tool == Tool::Download;
        if let Some(batch) = &self.batch {
            let bar = Rect::from_min_size(bounds.min, vec2(bounds.width() * batch.overall() as f32, 2.0));
            ui.painter().rect_filled(bar, 0.0, p.accent_ink);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Downloads run next to a batch, so that button stays.
            if self.batch.is_some() && !download {
                if button(ui, None, "Cancel", Weight::Normal).clicked() {
                    self.cancel();
                }
            } else if self.view == View::Tool && self.is_mixing() {
                let ready = self.mixer.project.seconds() > 0.0;
                if ui.add_enabled_ui(ready, |ui| button(ui, None, "Export the mix", Weight::Primary)).inner.clicked() {
                    self.export_mix(ui.ctx());
                }
            } else if self.view == View::Tool && self.crop.is_none() {
                let ready = if download { !self.url.trim().is_empty() } else { usable > 0 };
                if ui.add_enabled_ui(ready, |ui| button(ui, None, page.action, Weight::Primary)).inner.clicked() {
                    self.start(ui.ctx());
                }
            }
            ui.add_space(8.0);
            self.summary(ui, usable);
            if self.view == View::Tool {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.save_to(ui));
            }
        });
    }

    /// What pressing the button will do, or how far along it is.
    fn summary(&self, ui: &mut Ui, usable: usize) {
        let p = Palette::of(ui.ctx());
        let mut total: u64 = self.used().filter_map(|j| self.estimate(j)).sum();
        let mut files = if usable == 1 { "1 file".to_owned() } else { format!("{usable} files") };
        if self.joins() {
            files += " into one";
            let s = &self.settings;
            let limit = match s.tool {
                Tool::Compress if s.goal == Goal::Target => s.size_mb().map(|mb| (mb * 1048576.0) as u64),
                Tool::Gif => s.gif_max.kilobytes().map(|kb| kb * 1024),
                _ => None,
            };
            total = total.min(limit.unwrap_or(u64::MAX));
            total = self.made_size().unwrap_or(total);
        }
        let text = if let Some(message) = self.message(ui.ctx()) {
            message.to_owned()
        } else if let Some(batch) = &self.batch {
            batch.line()
        } else if self.is_mixing() {
            self.mixer_summary()
        } else if total > 0 {
            format!("{files}  ·  ~{} after", human_size(total))
        } else if usable > 0 {
            files
        } else {
            String::new()
        };
        // A long message may take two lines, never the room of the folder.
        let width = (ui.available_width() - 330.0).max(180.0);
        let galley = ui.painter().layout(text.clone(), mono(12.5), p.ink_2, width);
        let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
        ui.painter().galley(rect.min, galley, p.ink_2);
    }

    fn save_to(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let label = ui.label(RichText::new("Save to").color(p.ink_2)).id;
        let hint = if self.settings.tool == Tool::Download {
            "Your Downloads folder"
        } else if self.is_mixing() {
            "Next to the first file"
        } else {
            "Next to each original"
        };
        let width = (ui.available_width() - 60.0).clamp(80.0, 340.0);
        widgets::field(ui, &mut self.settings.outdir, hint, width, label);
        if icon_button(ui, Icon::Folder, "Choose a folder").clicked() {
            self.pick(Pick::SaveTo);
        }
    }

    /// Draw a box on a frame of the video.
    fn crop_editor(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let Some(mut edit) = self.crop.take() else { return };
        let Some((job, info)) = self.job(edit.job).and_then(|j| Some((j, j.info.as_ref()?))) else { return };
        let (path, name, tiles) = (job.path.clone(), job.name.clone(), info.tile_group);
        let size = vec2(info.width as f32, info.height as f32);
        let cut = self.cut_of(job);
        let start = if self.settings.tool == Tool::Gif {
            cut.clips().ok().map(|clips| clips[0].0)
        } else {
            cut.parts().ok().and_then(|parts| Some(parts.first()?.0))
        };
        let start = start.unwrap_or(info.duration * 0.25);
        let mut done = None;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, None, "Use this crop", Weight::Primary).clicked() {
                    done = Some(true);
                }
                if button(ui, None, "Cancel", Weight::Normal).clicked() {
                    done = Some(false);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| widgets::path_title(ui, "~/crop/", &name));
            });
        });
        ui.add_space(8.0);
        let space = ui.available_rect_before_wrap();
        let space = Rect::from_min_max(space.min, space.max - vec2(0.0, 100.0));
        let picture = fitted(space, size);
        ui.allocate_rect(space, Sense::hover());
        ui.painter().rect_filled(picture, 0.0, p.surface);
        if let Some(texture) = self.previews.frame(Slot::Crop, &path, tiles, start) {
            let turn = emath::Rot2::from_angle(edit.turn.to_radians() as f32);
            let turned = Placed { pin: picture.center(), area: picture, turn };
            turned_image(&ui.painter().with_clip_rect(picture), texture.id(), &turned, Color32::WHITE);
        }
        // Only straightening keeps as much as it can.
        let usual = if edit.turn == 0.0 { [0.1, 0.9] } else { [0.0, 1.0] };
        let usual = Rect::from_min_max(Pos2::ZERO + Vec2::splat(usual[0]), Pos2::ZERO + Vec2::splat(usual[1]));
        let before = on_picture(edit.drawn.unwrap_or(usual), size, edit.turn);
        edit.area = before;
        drag_box(ui, picture, &mut edit);
        if edit.area != before {
            edit.area = dragged(before, edit.area, size, edit.turn);
            edit.drawn = Some(edit.area);
        }

        let area = Rect::from_two_pos(edit.area.min, edit.area.max);
        let now = crop_box(area, size.x as u32, size.y as u32);
        let mut px = [now.w, now.h, now.x, now.y];
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            let limits = [size.x, size.y, size.x - 16.0, size.y - 16.0].map(|v| v as u32);
            for ((value, name), limit) in px.iter_mut().zip(["Width", "Height", "From left", "From top"]).zip(limits) {
                let label = ui.label(RichText::new(name).color(p.ink_2)).id;
                let low = if name.starts_with("From") { 0 } else { 16.min(limit) };
                ui.add(DragValue::new(value).range(low..=limit).speed(2.0)).labelled_by(label);
            }
        });
        if px != [now.w, now.h, now.x, now.y] {
            let [w, h, x, y] = px.map(|v| v as f32);
            edit.drawn = Some(Rect::from_min_size((vec2(x, y) / size).to_pos2(), vec2(w, h) / size));
        }
        let tip = "Turns the picture under the box, to get a horizon level.";
        let degrees = |turn: f64| format!("{turn:.1}°");
        let slider = widgets::amount(ui, "Straighten", &mut edit.turn, -45.0..=45.0, 0.0, degrees, true, tip);
        if slider.is_pointer_button_down_on() {
            let line = Stroke::new(1.0, p.ink.gamma_multiply(0.3));
            for part in 1..8 {
                let at = picture.min + picture.size() * (part as f32 / 8.0);
                ui.painter().hline(picture.x_range(), at.y, line);
                ui.painter().vline(at.x, picture.y_range(), line);
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            done = Some(false);
        }
        self.crop = Some(edit);
        if let Some(keep) = done {
            self.finish_crop(keep);
        }
    }

    fn question(&mut self, ctx: &Context) {
        let Some(ask) = self.ask.take() else { return };
        let p = Palette::of(ctx);
        let (title, text, yes) = match &ask {
            Ask::Replace(_, taken) => {
                let mut names = taken.iter().take(4).cloned().collect::<Vec<_>>().join("\n");
                if taken.len() > 4 {
                    names += &format!("\nand {} more", taken.len() - 4);
                }
                let title = if taken.len() == 1 { "This file already exists" } else { "These files already exist" };
                (title.to_owned(), names, "Replace")
            }
            Ask::Quit => {
                let lost = if self.mixer.is_empty() { "" } else { " All your progress in the audio editor will be lost." };
                if self.batch.is_some() {
                    let text = format!("Closing now stops it. Files that are finished stay.{lost}");
                    ("Still converting".into(), text, "Stop and close")
                } else {
                    ("Are you sure you want to close the app?".into(), lost.trim().into(), "Close")
                }
            }
            Ask::Reset => (
                "Reset everything?".into(),
                "Every setting goes back to how it was on the first day. Your presets stay.".into(),
                "Reset",
            ),
            Ask::Update => {
                let tag = self.update.as_ref().map(|u| u.tag.clone()).unwrap_or_default();
                (format!("Update to {tag}?"), "The app downloads it and starts again.".into(), "Update")
            }
        };
        let frame = Frame::new().fill(p.raised).stroke(Stroke::new(1.0, p.line)).corner_radius(12).inner_margin(22);
        let modal = Modal::new(Id::NULL.with("ask")).frame(frame).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(title).font(medium(17.0)).color(p.ink));
            ui.add_space(4.0);
            ui.label(RichText::new(text).color(p.ink_2));
            ui.add_space(14.0);
            let mut answer = None;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, None, yes, Weight::Primary).clicked() {
                    answer = Some(Answer::Yes);
                }
                if matches!(ask, Ask::Replace(..)) && button(ui, None, "Keep both", Weight::Normal).clicked() {
                    answer = Some(Answer::KeepBoth);
                }
                if button(ui, None, "Cancel", Weight::Normal).clicked() {
                    answer = Some(Answer::No);
                }
            });
            answer
        });
        let closed = modal.should_close().then_some(Answer::No);
        match modal.inner.or(closed) {
            Some(answer) => self.answered(ctx, ask, answer),
            None => self.ask = Some(ask),
        }
    }

    fn preferences(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let before = self.config.prefs.clone();
        ui.set_max_width(620.0);
        ui.label(RichText::new("~/settings").font(mono(17.0)).color(p.ink));
        ui.add_space(8.0);
        let prefs = &mut self.config.prefs;

        heading(ui, "look");
        widgets::row(ui, "Color", |ui, label| widgets::hue(ui, &mut prefs.hue, label));
        widgets::row(ui, "Text size", |ui, _| {
            ui.scope(|ui| widgets::segmented(ui, "text size", &mut prefs.text_size, true)).response
        });

        ui.add_space(8.0);
        heading(ui, "new files");
        widgets::row(ui, "Name taken", |ui, _| {
            ui.scope(|ui| widgets::segmented(ui, "name taken", &mut prefs.taken, true)).response
        })
        .on_hover_text("When there already is a file with the name of a new one.");
        let tip = "Off: quality and audio only change when you change them.";
        widgets::check(ui, &mut prefs.suit, "Set quality and audio to suit the first video", true, tip);

        ui.add_space(8.0);
        heading(ui, "when it is done");
        widgets::check(ui, &mut prefs.reveal, "Show the new files in their folder", true, "");
        widgets::check(ui, &mut prefs.sound, "Play a sound", true, "");
        let label = "Tell me when this window isn't in front";
        widgets::check(ui, &mut prefs.notify, label, true, "");

        ui.add_space(8.0);
        heading(ui, "preview");
        widgets::check(ui, &mut prefs.preview, "Show it above the queue", true, "Also with the button next to Add files.");
        let tip = "Makes a small piece with your settings every time that you change something. Off saves some \
                   power on a slow computer.";
        widgets::check(ui, &mut prefs.compare, "Show the result next to the original", prefs.preview, tip);

        ui.add_space(8.0);
        heading(ui, "computer");
        let menu = if cfg!(windows) { "Explorer" } else { "the file manager" };
        let label = format!("Show “Open in Laxy's Toolbox” in the right-click menu of {menu}");
        let tip = "For videos, GIFs, pictures and audio. Files go to the window that is already open.";
        widgets::check(ui, &mut prefs.right_click, &label, true, tip);
        widgets::check(ui, &mut prefs.updates, "Look for a new version at the start", true, "");
        ui.horizontal(|ui| {
            if button(ui, None, "Look now", Weight::Normal).clicked() {
                work::check_update(self.mail.clone(), true);
            }
            if button(ui, None, "Reset everything", Weight::Normal).clicked() {
                self.ask = Some(Ask::Reset);
            }
            if let Some(message) = self.message(ui.ctx()) {
                ui.label(RichText::new(message).size(12.5).color(p.ink_3));
            }
        });

        ui.add_space(8.0);
        heading(ui, "about");
        ui.label("Compress videos, make GIFs, convert images and audio, and download from links.");
        ui.hyperlink_to("Source code and releases", "https://github.com/Laxy-VR/LaxyToolbox");
        if widgets::folded(ui, "made with") {
            credits(ui, &self.mail);
        }

        let now = self.config.prefs.clone();
        if now == before {
            return;
        }
        self.dress(ui.ctx());
        if now.right_click != before.right_click {
            self.set_right_click(now.right_click);
        }
        // Dragging the color would write the file sixty times a second.
        if !ui.input(|i| i.pointer.primary_down()) || now.hue == before.hue {
            self.save();
        }
    }

    /// Files are over the window: say what letting go will do.
    fn drop_hint(&self, ctx: &Context) {
        let over = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let fade = ctx.animate_bool(Id::NULL.with("drop"), over);
        if fade <= 0.0 {
            return;
        }
        let p = Palette::of(ctx);
        let mut painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::NULL.with("drop")));
        painter.set_opacity(fade);
        let rect = ctx.content_rect();
        painter.rect_filled(rect, 0.0, p.ground.gamma_multiply(0.9));
        let inner = rect.shrink(18.0);
        widgets::grid(&painter.with_clip_rect(inner), inner, p.line.gamma_multiply(0.6));
        widgets::dashed_frame(&painter, inner, p.accent_ink);
        let files: Vec<_> = ctx.input(|i| i.raw.hovered_files.iter().filter_map(|file| file.path.clone()).collect());
        let on_top = !files.is_empty() && self.takes_pictures(&files);
        let text = if on_top { "Let go to put a picture on the GIF" } else { "Let go to add to the queue" };
        painter.text(rect.center(), Align2::CENTER_CENTER, text, medium(22.0), p.ink);
    }
}

/// What the app stands on, with the licenses that ask to be shown.
fn credits(ui: &mut Ui, mail: &Mail) {
    let ink = Palette::of(ui.ctx()).ink_2;
    for (name, link, what) in [
        ("FFmpeg", "https://ffmpeg.org", "does the converting, GPL 3"),
        ("yt-dlp", "https://github.com/yt-dlp/yt-dlp", "does the downloading, public domain"),
        ("QuickJS-ng", "https://github.com/quickjs-ng/quickjs", "runs scripts for the downloader, MIT"),
        ("egui", "https://github.com/emilk/egui", "draws this window, MIT"),
    ] {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            ui.hyperlink_to(name, link);
            ui.label(RichText::new(what).color(ink));
        });
    }
    if let Some(folder) = laxy_core::tools::licenses()
        && ui.link("Every license").clicked()
    {
        work::open(mail, &folder, false);
    }
    ui.label(RichText::new("The letters are DM Sans, IBM Plex Mono, JetBrains Mono and Anton:").color(ink));
    ScrollArea::vertical().id_salt("licenses").max_height(220.0).show(ui, |ui| {
        let text = include_str!("../../../assets/OFL.txt");
        ui.label(RichText::new(text).font(mono(11.5)).color(ink));
    });
}

/// Move the sides of the box that were grabbed, or draw a new one.
fn drag_box(ui: &mut Ui, picture: Rect, edit: &mut CropEdit) {
    const REACH: f32 = 12.0;
    let p = Palette::of(ui.ctx());
    let response = ui.interact(picture, ui.scope_id().with("crop box"), Sense::drag());
    let on_screen = |area: Rect| {
        let at = |p: Pos2| picture.min + p.to_vec2() * picture.size();
        Rect::from_two_pos(at(area.min), at(area.max))
    };
    let shown = on_screen(edit.area);
    let grip = |at: Pos2| {
        let near = |a: f32, b: f32| (a - b).abs() < REACH;
        if !shown.expand(REACH).contains(at) {
            return None;
        }
        let sides = [near(at.x, shown.left()), near(at.y, shown.top()), near(at.x, shown.right()), near(at.y, shown.bottom())];
        // In the middle: all four, which moves the box.
        Some(if sides == [false; 4] { [true; 4] } else { sides })
    };
    if let Some(at) = ui.input(|i| i.pointer.press_origin()).filter(|_| response.drag_started()) {
        edit.area = Rect::from_two_pos(edit.area.min, edit.area.max);
        edit.grip = grip(at).unwrap_or_else(|| {
            let from = ((at - picture.min) / picture.size()).to_pos2();
            edit.area = Rect::from_min_max(from, from);
            [false, false, true, true]
        });
    }
    if response.dragged() {
        let mut by = response.drag_delta() / picture.size();
        let area = &mut edit.area;
        if edit.grip == [true; 4] {
            by.x = by.x.clamp(-area.min.x, 1.0 - area.max.x);
            by.y = by.y.clamp(-area.min.y, 1.0 - area.max.y);
        }
        for (side, by, held) in [
            (&mut area.min.x, by.x, edit.grip[0]),
            (&mut area.min.y, by.y, edit.grip[1]),
            (&mut area.max.x, by.x, edit.grip[2]),
            (&mut area.max.y, by.y, edit.grip[3]),
        ] {
            if held {
                *side = (*side + by).clamp(0.0, 1.0);
            }
        }
    }
    if let Some(sides) = response.hover_pos().and_then(grip) {
        ui.ctx().set_cursor_icon(match sides {
            [true, true, true, true] => CursorIcon::Move,
            [true, true, ..] | [_, _, true, true] => CursorIcon::ResizeNwSe,
            [_, true, true, _] | [true, _, _, true] => CursorIcon::ResizeNeSw,
            [true, ..] | [_, _, true, _] => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::ResizeVertical,
        });
    }
    // Everything outside the box goes dark.
    let b = on_screen(edit.area);
    let shade = Color32::from_black_alpha(150);
    for rect in [
        Rect::from_min_max(picture.min, pos2(picture.right(), b.top())),
        Rect::from_min_max(pos2(picture.left(), b.bottom()), picture.max),
        Rect::from_min_max(pos2(picture.left(), b.top()), pos2(b.left(), b.bottom())),
        Rect::from_min_max(pos2(b.right(), b.top()), pos2(picture.right(), b.bottom())),
    ] {
        ui.painter().rect_filled(rect, 0.0, shade);
    }
    ui.painter().rect_stroke(b, 0.0, Stroke::new(1.5, p.accent_ink), StrokeKind::Middle);
    for corner in [b.left_top(), b.right_top(), b.left_bottom(), b.right_bottom()] {
        ui.painter().rect_filled(Rect::from_center_size(corner, Vec2::splat(9.0)), 2.0, p.accent_ink);
    }
}

fn nav_entry(ui: &mut Ui, icon: Icon, name: &str, count: usize, here: bool, roomy: bool) -> Response {
    let p = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), NAV), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, here, name));
    let hover = ui.ctx().animate_bool(response.id, response.hovered() || response.has_focus());
    if !here {
        ui.painter().rect_filled(rect, 8.0, p.raised.gamma_multiply(hover));
    } else if icon == Icon::Gear {
        // The sliding highlight only covers the tools.
        ui.painter().rect_filled(rect, 8.0, p.raised);
    }
    let ink = if here { p.ink } else { p.ink_2.lerp_to_gamma(p.ink, hover) };
    let tint = if here { p.accent_ink } else { ink };
    icon.paint(ui.painter(), rect.left_center() + vec2(21.0, 0.0), 16.0, tint);
    if !roomy {
        widgets::focus_ring(ui, &response, 8.0);
        return response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name);
    }
    ui.painter().text(rect.left_center() + vec2(40.0, 0.0), Align2::LEFT_CENTER, name, mono(13.5), ink);
    if count > 0 {
        let at = rect.right_center() - vec2(13.0, 0.0);
        ui.painter().text(at, Align2::RIGHT_CENTER, count.to_string(), mono(12.0), p.ink_3);
    }
    widgets::focus_ring(ui, &response, 8.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

