//! The editor of a loop, or of a picture or a video with something on it. It plays
//! the picture and draws what is on it live, so that can be dragged around. When
//! nothing changes for a moment it makes the real file, and then that is what
//! plays, with its real size. Of a video it shows one moment.

use crate::app::App;
use crate::theme::{Icon, Palette, mono, sans};
use crate::stage::say;
use crate::tools::{fit_image, fitted};
use crate::widgets::{WHOLE, Weight, button, focus_ring, icon_button};
use crate::work::{self, Art, Redo, Subject, Task};
use eframe::egui::{emath::Rot2, *};
use laxy_core::convert::Done;
use laxy_core::errors::explain;
use laxy_core::gif::Backdrop;
use laxy_core::layers::{Layer, What};
use laxy_core::media::Movie;
use laxy_core::options::{Cover, GifFormat, ImgFormat, Tool};
use laxy_core::run::Failure;
use laxy_core::settings::Settings;
use laxy_core::text::human_size;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// What a layer looks like, as soon as it has been drawn.
#[derive(Default)]
struct Look {
    subject: Option<Subject>,
    art: Option<(Art, TextureHandle, usize)>,
    busy: bool,
}

/// What the pointer does with the selected layer.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Move,
    Size,
    Turn,
}

struct Drag {
    grip: Grip,
    from: Pos2,
    /// The layer as it was.
    start: Layer,
}

#[derive(Default)]
pub struct LoopView {
    /// Everything that decides what the loop looks like.
    redo: Redo,
    /// The same without what is drawn live.
    under: Option<(Task, Settings)>,
    backdrop: Option<(Movie, Backdrop)>,
    /// The backdrop is of an older recipe.
    stale: bool,
    made: Option<(Movie, Done)>,
    /// What is on the texture: which of the two, and which frame.
    shown: Option<(bool, usize)>,
    texture: Option<TextureHandle>,
    problem: Option<String>,
    pub paused: bool,
    /// Seconds from the start, and when that was.
    at: f64,
    then: f64,
    drag: Option<Drag>,
    looks: HashMap<u32, Look>,
    /// A field or a menu had the keys on the last look.
    busy: bool,
    /// It is a picture, where everything on it always shows.
    still: bool,
    /// It is a video, and the bar under it says which moment.
    film: bool,
    /// The next click picks the color that becomes see-through.
    pub picking: bool,
    /// Give the field of a text the focus.
    pub write: bool,
    /// Where the picture is on the screen, and whether to keep drawing it live.
    #[cfg(test)]
    pub area: Option<Rect>,
    #[cfg(test)]
    pub live: bool,
}

impl LoopView {
    /// What stops the loop that is being made, if there is one.
    pub fn cancel(&self) -> Option<&Arc<AtomicBool>> {
        self.redo.cancel()
    }

    /// Seconds of loop, or of the whole video, once that is known.
    pub fn seconds(&self) -> Option<f64> {
        self.backdrop.as_ref().map(|(_, about)| about.seconds)
    }

    /// The moment that it shows of a video.
    pub fn moment(&self) -> Option<f64> {
        self.film.then_some(self.at)
    }

    /// How many frames the finished file has, once it is up to date.
    #[cfg(test)]
    pub fn frames(&self) -> usize {
        self.made.as_ref().filter(|_| self.is_current()).map_or(0, |(movie, _)| movie.frames())
    }

    pub fn is_current(&self) -> bool {
        self.redo.is_over() && self.drag.is_none() && self.problem.is_none()
    }

    /// The bytes of the finished file, once it is up to date. Loose frames are
    /// only shown as one, and of a video this is only a moment.
    pub fn size(&self) -> Option<u64> {
        let loose = self.redo.recipe.as_ref().is_some_and(|(_, s)| s.gif_format == GifFormat::Frames);
        self.made.as_ref().filter(|_| self.is_current() && !loose && !self.film).map(|(_, done)| done.size)
    }
}

/// Where a layer is on the screen.
pub struct Placed {
    /// The point that it is placed by, which it also turns around.
    pub pin: Pos2,
    /// The box around it, before turning.
    pub area: Rect,
    pub turn: Rot2,
}

impl Placed {
    fn at(&self, point: Pos2) -> Pos2 {
        self.pin + self.turn * (point - self.pin)
    }

    fn corners(&self) -> [Pos2; 4] {
        [self.area.left_top(), self.area.right_top(), self.area.right_bottom(), self.area.left_bottom()]
            .map(|corner| self.at(corner))
    }

    /// The handle to turn it with.
    fn knob(&self) -> Pos2 {
        self.at(self.area.center_top() - vec2(0.0, 24.0))
    }

    fn contains(&self, point: Pos2) -> bool {
        // Never too small to grab.
        let grow = (vec2(20.0, 20.0) - self.area.size()).max(Vec2::ZERO) / 2.0;
        self.area.expand2(grow).contains(self.pin + self.turn.inverse() * (point - self.pin))
    }
}

/// Where the whole loop goes.
fn area_of(about: &Backdrop, stage: Rect) -> Rect {
    let (w, h) = about.whole();
    fitted(stage.shrink(28.0), vec2(w as f32, h as f32))
}

/// What a layer covers on a picture of this size, around its own middle.
fn extent(layer: &Layer, look: Option<&Look>, picture: Vec2) -> Rect {
    let art = look.and_then(|look| look.art.as_ref()).map(|(art, _, _)| art);
    match &layer.what {
        What::Text(words) => match art {
            Some(art) => {
                // Drawn for another size, until the new one is in.
                let grown = (words.size / art.words_size) as f32 * picture.min_elem() / art.short_side;
                Rect::from_center_size((art.offset * grown).to_pos2(), art.size * grown)
            }
            None => Rect::from_center_size(Pos2::ZERO, vec2(0.3, words.size as f32) * picture.min_elem()),
        },
        What::Picture { width, .. } => {
            let across = *width as f32 * picture.x;
            let shape = art.map_or(1.0, |art| art.size.y / art.size.x);
            Rect::from_center_size(Pos2::ZERO, vec2(across, across * shape))
        }
        What::Cover { width, height, .. } => {
            Rect::from_center_size(Pos2::ZERO, vec2(*width as f32, *height as f32) * picture)
        }
    }
}

fn place(layer: &Layer, look: Option<&Look>, picture: Rect) -> Placed {
    let pin = picture.min + vec2(layer.x as f32, layer.y as f32) * picture.size();
    let area = extent(layer, look, picture.size()).translate(pin.to_vec2());
    let turn = if layer.blurs() { 0.0 } else { layer.turn.to_radians() as f32 };
    Placed { pin, area, turn: Rot2::from_angle(turn) }
}

/// The part of a frame under a cover, averaged into blocks.
///
/// `top` and `down` say which rows of the frame the picture is on.
fn blocks(movie: &Movie, frame: usize, [top, down]: [f32; 2], layer: &Layer) -> Option<ColorImage> {
    let What::Cover { how, width, height, strength, .. } = &layer.what else { return None };
    let (w, h) = (movie.width as f64, f64::from(down));
    let span = |middle: f64, part: f64, all: f64| {
        let from = ((middle - part / 2.0) * all).clamp(0.0, all - 2.0);
        (from, ((middle + part / 2.0) * all).clamp(from + 2.0, all))
    };
    let ((x0, x1), (y0, y1)) = (span(layer.x, *width, w), span(layer.y, *height, h));
    let (across, down) = (x1 - x0, y1 - y0);
    // About what the real filters do with this strength.
    let block = match how {
        Cover::Blur => across.min(down) * (0.06 + 0.4 * strength),
        _ => across.max(down) * (0.04 + 0.2 * strength),
    };
    let count = |side: f64| ((side / block.max(2.0)).ceil() as usize).max(1);
    let (columns, rows) = (count(across), count(down));
    let pixels = movie.frame(frame);
    let average = |column: usize, row: usize| {
        let mut sum = [0u32; 3];
        // A few points of each block are plenty for a stand-in.
        for i in 0..16 {
            let part = |cell: usize, cells: usize, step: usize| {
                (cell as f64 + (step as f64 + 0.5) / 4.0) / cells as f64
            };
            let x = (x0 + part(column, columns, i % 4) * across) as usize;
            let y = (y0 + f64::from(top) + part(row, rows, i / 4) * down) as usize;
            let at = (y.min(movie.height - 1) * movie.width + x.min(movie.width - 1)) * 4;
            for (sum, value) in sum.iter_mut().zip(&pixels[at..]) {
                *sum += u32::from(*value);
            }
        }
        Color32::from_rgb((sum[0] / 16) as u8, (sum[1] / 16) as u8, (sum[2] / 16) as u8)
    };
    let cells = (0..rows).flat_map(|row| (0..columns).map(move |column| (column, row)));
    Some(ColorImage::new([columns, rows], cells.map(|(column, row)| average(column, row)).collect()))
}

/// A picture on a box that may be turned.
pub fn turned_image(painter: &Painter, texture: TextureId, placed: &Placed, tint: Color32) {
    let mut mesh = Mesh::with_texture(texture);
    let uv = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    for (pos, uv) in placed.corners().into_iter().zip(uv) {
        mesh.vertices.push(epaint::Vertex { pos, uv, color: tint });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// What shows through where a picture is clear.
pub fn checkers(painter: &Painter, area: Rect) {
    let texture = painter.ctx().data(|d| d.get_temp::<TextureHandle>(Id::NULL.with("checkers")));
    let texture = texture.unwrap_or_else(|| {
        let (a, b) = (Color32::from_gray(58), Color32::from_gray(78));
        let image = ColorImage::new([2, 2], vec![a, b, b, a]);
        let texture = painter.ctx().load_texture("checkers", image, TextureOptions::NEAREST_REPEAT);
        painter.ctx().data_mut(|d| d.insert_temp(Id::NULL.with("checkers"), texture.clone()));
        texture
    });
    let uv = Rect::from_min_size(Pos2::ZERO, area.size() / 20.0);
    painter.image(texture.id(), area, uv, Color32::WHITE);
}

impl App {
    /// Whether the editor is what the window shows. For a picture or a video that
    /// is only when there is something on it to move.
    pub fn is_editing(&self) -> bool {
        let has_layers = || !self.stage.comparing && self.canvas().is_some_and(|canvas| !canvas.layers.is_empty());
        self.is_staged() && match self.settings.tool {
            Tool::Gif => true,
            Tool::Images => has_layers(),
            // A cut keeps the picture as it is.
            Tool::Compress => !self.settings.cut_only && has_layers(),
            _ => false,
        }
    }

    /// Make the loop again when something changed, or this moment of a video.
    fn refresh_loop(&mut self, ctx: &Context) {
        let settings = work::quiet(&self.settings);
        let (one, film) = (settings.tool == Tool::Images, settings.tool == Tool::Compress);
        let task = if film { self.moment_task() } else { self.loop_task() };
        let looks_around = film && self.stage.is_held();
        let view = self.looping.get_or_insert_default();
        (view.still, view.film) = (one, film);
        if film {
            view.at = self.stage.at;
        }
        let task = match task {
            Ok(task) => task,
            Err(problem) => {
                view.redo.forget();
                (view.problem, view.under) = (Some(problem), None);
                return;
            }
        };
        let recipe = (task, settings);
        if view.redo.recipe.as_ref() != Some(&recipe) {
            view.problem = None;
        }
        // A layer on its way somewhere else can be anywhere until it is let go.
        let Some(cancel) = view.redo.due(ctx, recipe, view.drag.is_some() || looks_around) else { return };
        if self.fonts.is_empty() {
            work::list_fonts(self.mail.clone());
        }
        let Some((mut task, mut settings)) = view.redo.recipe.clone() else { return };
        let run = view.redo.run;

        // Layers are drawn on top of it, and how it is stored doesn't show.
        let plain = Settings::default();
        let under = (task.bare(), Settings {
            img_quality: plain.img_quality,
            img_max: plain.img_max,
            img_strip: plain.img_strip,
            gif_format: if settings.gif_format == GifFormat::Mp4 { GifFormat::Mp4 } else { GifFormat::Gif },
            gif_max: plain.gif_max,
            gif_quality: plain.gif_quality,
            gif_colors: plain.gif_colors,
            gif_dither: plain.gif_dither,
            ..settings.clone()
        });
        view.stale |= view.under.as_ref() != Some(&under) || view.backdrop.is_none();
        let renew = view.stale;
        view.under = Some(under);

        let ext = match settings.gif_format {
            _ if one => match settings.img_format {
                ImgFormat::Webp => "webp",
                ImgFormat::Avif => "avif",
                ImgFormat::Jpeg => "jpg",
                ImgFormat::Png => "png",
            },
            GifFormat::Gif => "gif",
            GifFormat::Webp => "webp",
            GifFormat::Mp4 => "mp4",
            GifFormat::Apng => "png",
            GifFormat::Frames => {
                // Loose files can't play, and these look the same.
                (settings.gif_format, settings.gif_max) = (GifFormat::Apng, plain.gif_max);
                "png"
            }
        };
        let Some(file) = self.sample_file(ext) else { return };
        task.outputs = vec![file];
        let thread = work::run_loop(self.mail.clone(), run, task, settings, renew, cancel);
        self.keep(thread);
    }

    pub fn backdrop_ready(&mut self, run: u64, movie: Movie, about: Backdrop) {
        let Some(view) = self.looping.as_mut().filter(|view| view.redo.is_on(run)) else { return };
        (view.backdrop, view.stale, view.shown) = (Some((movie, about)), false, None);
    }

    pub fn loop_ready(&mut self, run: u64, result: Result<(Movie, Done), Failure>) {
        let Some(view) = self.looping.as_mut().filter(|view| view.redo.is_on(run)) else { return };
        match result {
            Ok(made) => {
                (view.made, view.shown, view.problem) = (Some(made), None, None);
                view.redo.over();
            }
            // Something changed, and the next one is on its way.
            Err(Failure::Cancelled) => {}
            Err(Failure::Failed(log)) => {
                view.problem = Some(explain(&log));
                view.redo.over();
            }
        }
    }

    pub fn art_ready(&mut self, ctx: &Context, layer: u32, art: Option<Art>) {
        let Some(view) = &mut self.looping else { return };
        let look = view.looks.entry(layer).or_default();
        look.busy = false;
        look.art = art.map(|art| {
            let texture = ctx.load_texture("layer", art.frames[0].clone(), TextureOptions::LINEAR);
            (art, texture, 0)
        });
    }

    /// Have every layer drawn that doesn't look like this yet.
    fn refresh_looks(&mut self) {
        let layers = self.canvas().map(|canvas| canvas.layers.clone()).unwrap_or_default();
        let folder = self.sample_folder();
        let Some(view) = &mut self.looping else { return };
        let Some((_, about)) = &view.backdrop else { return };
        view.looks.retain(|id, _| layers.iter().any(|layer| layer.id == *id));
        for layer in layers {
            let subject = match layer.what {
                What::Text(words) => Subject::Text(words, about.size),
                What::Picture { path, .. } => Subject::Picture(path),
                What::Cover { .. } => continue,
            };
            let look = view.looks.entry(layer.id).or_default();
            // One at a time: while typing, only the last one matters.
            if !look.busy && look.subject.as_ref() != Some(&subject) {
                (look.busy, look.subject) = (true, Some(subject.clone()));
                work::draw_layer(self.mail.clone(), layer.id, subject, folder.clone());
            }
        }
    }

    pub fn loop_editor(&mut self, ui: &mut Ui) {
        let space = ui.available_rect_before_wrap();
        let one = self.settings.tool == Tool::Images;
        let stage = Rect::from_min_max(space.min, space.max - vec2(0.0, if one { 40.0 } else { 70.0 }));
        ui.painter().rect_filled(stage, 10.0, Palette::of(ui.ctx()).surface);
        let span = self.edit_layers(ui, stage, None);
        let under = Rect::from_min_max(pos2(space.left(), stage.bottom() + 6.0), space.max);
        if one {
            let row = UiBuilder::new().max_rect(under).layout(Layout::right_to_left(Align::Center));
            ui.scope_builder(row, |ui| self.editor_row(ui, ""));
        } else if let Some(view) = &mut self.looping {
            view.timeline(ui, under, span);
        }
        ui.allocate_rect(space, Sense::hover());
    }

    /// Back to the original next to the result, and what comes out.
    pub fn editor_row(&mut self, ui: &mut Ui, before: &str) {
        let tip = "The original and the result next to each other.";
        if button(ui, None, "Compare", Weight::Normal).on_hover_text(tip).clicked() {
            (self.stage.comparing, self.layer) = (true, None);
        }
        let p = Palette::of(ui.ctx());
        if let Some((text, color)) = self.looping.as_ref().and_then(|view| view.facts(&p)) {
            say(ui, &format!("{before}{text}"), color);
        }
    }

    /// The picture with everything on it, to move that around. `raw` is a frame to
    /// show until the finished one is in. Gives when the selected layer shows.
    pub fn edit_layers(&mut self, ui: &mut Ui, stage: Rect, raw: Option<TextureHandle>) -> Option<(f64, Option<f64>)> {
        let ctx = ui.ctx().clone();
        self.refresh_loop(&ctx);
        self.refresh_looks();
        let mut span = None;
        let mut layers = self.canvas().map(|canvas| canvas.layers.clone()).unwrap_or_default();
        let before = layers.clone();
        let mut selected = self.layer.filter(|id| layers.iter().any(|layer| layer.id == *id));
        if let Some(view) = &mut self.looping {
            view.tick(&ctx);
            let picture = view.paint(ui, stage, &layers, raw);
            if view.picking {
                if let Some(color) = view.pick_color(ui, stage) {
                    self.settings.gif_style.clear_color = color;
                    self.settings.gif_style.clear = true;
                }
            } else if let Some(picture) = picture {
                view.handle(ui, stage, picture, &mut layers, &mut selected);
            }
            view.keys(ui, picture, &mut layers, &mut selected);
            span = layers.iter().find(|l| Some(l.id) == selected).map(|l| (l.from, l.to));
        }
        self.layer = selected;
        if layers != before
            && let Some(canvas) = self.canvas_mut()
        {
            canvas.layers = layers;
        }
        span
    }
}

impl LoopView {
    /// Move the time along.
    fn tick(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let Some((movie, _)) = self.backdrop.as_ref().filter(|_| !self.film) else { return };
        let all = movie.frames() as f64 / movie.fps;
        // Nobody sees it in a window that is put away.
        if !self.paused && !self.still && !ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            self.at = (self.at + now - self.then) % all;
            ctx.request_repaint_after_secs((1.0 / movie.fps - self.at % (1.0 / movie.fps)) as f32);
        }
        (self.at, self.then) = (self.at.min(all - 0.5 / movie.fps), now);
    }

    /// Draw the frame of this moment, and give the part that layers are placed on.
    fn paint(&mut self, ui: &Ui, stage: Rect, layers: &[Layer], raw: Option<TextureHandle>) -> Option<Rect> {
        let p = Palette::of(ui.ctx());
        let current = self.is_current() && !self.picking;
        #[cfg(test)]
        let current = current && !self.live;
        let Some((under, about)) = &self.backdrop else {
            if let Some(raw) = raw.filter(|_| self.problem.is_none()) {
                fit_image(ui.painter(), stage.shrink(28.0), &raw, 0.0);
                return None;
            }
            let text = self.problem.clone().unwrap_or_else(|| "One moment…".into());
            let galley = ui.painter().layout(text, sans(14.0), p.ink_2, stage.width() - 60.0);
            ui.painter().galley(stage.center() - galley.size() / 2.0, galley, p.ink_2);
            return None;
        };
        let made = self.made.as_ref().filter(|_| current).map(|(movie, _)| movie);
        let movie = made.unwrap_or(under);
        let frame = ((self.at * movie.fps) as usize).min(movie.frames() - 1);
        let pixels = |movie: &Movie| {
            ColorImage::from_rgba_unmultiplied([movie.width, movie.height], movie.frame(frame))
        };
        if self.shown != Some((made.is_some(), frame)) {
            self.shown = Some((made.is_some(), frame));
            match &mut self.texture {
                Some(texture) => texture.set(pixels(movie), TextureOptions::LINEAR),
                None => self.texture = Some(ui.ctx().load_texture("loop", pixels(movie), TextureOptions::LINEAR)),
            }
        }
        let texture = self.texture.as_ref()?;
        let area = area_of(about, stage);
        if movie.clear {
            checkers(ui.painter(), area);
        }
        // While looking around in a video, a frame of the file itself will do, as
        // long as it has the same shape.
        let alike = |raw: &TextureHandle| (raw.aspect_ratio() - area.aspect_ratio()).abs() < 0.02;
        match raw.filter(|raw| self.stale && alike(raw)) {
            Some(raw) => ui.painter().image(raw.id(), area, WHOLE, Color32::WHITE),
            None => {
                let tint = Color32::WHITE.gamma_multiply(if self.stale { 0.55 } else { 1.0 });
                ui.painter().image(texture.id(), area, WHOLE, tint)
            }
        };
        let [bar, below] = about.bars.map(|bar| bar as f32 / about.whole().1 as f32);
        let picture = Rect::from_min_max(
            area.min + vec2(0.0, bar * area.height()),
            area.max - vec2(0.0, below * area.height()),
        );
        #[cfg(test)]
        (self.area = Some(picture));
        if made.is_some() {
            return Some(picture);
        }

        // Not made yet, so the layers are still ours to draw.
        let painter = ui.painter().with_clip_rect(picture.intersect(ui.clip_rect()));
        let now = self.at.min(about.seconds - 0.001);
        for layer in layers.iter().filter(|layer| self.still || layer.shows_at(now)) {
            let placed = place(layer, self.looks.get(&layer.id), picture);
            let see = Color32::WHITE.gamma_multiply(layer.opacity as f32);
            match &layer.what {
                What::Cover { how: Cover::Solid, color: [r, g, b], .. } => {
                    let fill = Color32::from_rgb(*r, *g, *b).gamma_multiply(layer.opacity as f32);
                    painter.add(Shape::convex_polygon(placed.corners().to_vec(), fill, Stroke::NONE));
                }
                What::Cover { how, .. } => {
                    let rows = [bar, 1.0 - bar - below].map(|part| part * under.height as f32);
                    let Some(image) = blocks(under, frame.min(under.frames() - 1), rows, layer) else { continue };
                    let how = if *how == Cover::Blur { TextureOptions::LINEAR } else { TextureOptions::NEAREST };
                    let texture = ui.ctx().load_texture("cover", image, how);
                    painter.image(texture.id(), placed.area.intersect(picture), WHOLE, Color32::WHITE);
                }
                _ => {
                    let look = self.looks.get_mut(&layer.id).and_then(|look| look.art.as_mut());
                    let Some((art, texture, shown)) = look else { continue };
                    let since = if self.still { 0.0 } else { self.at - layer.from };
                    let frame = (since * art.fps) as usize % art.frames.len();
                    if frame != *shown {
                        *shown = frame;
                        texture.set(art.frames[frame].clone(), TextureOptions::LINEAR);
                    }
                    turned_image(&painter, texture.id(), &placed, see);
                }
            }
        }
        Some(picture)
    }

    /// Select, move, size and turn layers with the pointer.
    fn handle(&mut self, ui: &Ui, stage: Rect, picture: Rect, layers: &mut [Layer], selected: &mut Option<u32>) {
        const REACH: f32 = 9.0;
        let p = Palette::of(ui.ctx());
        // The list next to it is there for the keyboard, so it never takes the focus.
        let response = ui.interact(stage, ui.scope_id().with("stage"), Sense::CLICK | Sense::DRAG);
        let seconds = self.backdrop.as_ref().map_or(0.0, |(_, about)| about.seconds);
        let (now, still) = (self.at.min(seconds - 0.001), self.still);
        let shows = |layer: &Layer| still || layer.shows_at(now);
        let looks = &self.looks;
        let placed = |layer: &Layer| place(layer, looks.get(&layer.id), picture);
        let turns = |layer: &Layer| !layer.blurs();
        // The handles of the selected one come first, then what is in front.
        let under = |layers: &[Layer], at: Pos2| {
            let mine = layers.iter().find(|l| Some(l.id) == *selected);
            if let Some(layer) = mine {
                let spot = placed(layer);
                if turns(layer) && spot.knob().distance(at) < REACH + 3.0 {
                    return Some((layer.id, Grip::Turn));
                }
                if spot.corners().iter().any(|corner| corner.distance(at) < REACH) {
                    return Some((layer.id, Grip::Size));
                }
            }
            let seen = |l: &&Layer| (shows(l) || Some(l.id) == *selected) && placed(l).contains(at);
            layers.iter().rev().find(seen).map(|layer| (layer.id, Grip::Move))
        };
        let hit = response.hover_pos().and_then(|at| under(layers, at));
        let pressed = ui.input(|i| i.pointer.press_origin());
        let grabbed = pressed.filter(|_| response.drag_started()).and_then(|at| Some((at, under(layers, at)?)));
        if let Some((from, (id, grip))) = grabbed
            && let Some(start) = layers.iter().find(|l| l.id == id).cloned()
        {
            *selected = Some(id);
            self.drag = Some(Drag { grip, from, start });
        }
        if response.clicked() || response.drag_started() && self.drag.is_none() {
            *selected = hit.map(|(id, _)| id);
        }
        if response.double_clicked() && selected.is_some() {
            self.write = true;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.drag = None;
        }

        let guide = Stroke::new(1.0, p.accent_ink);
        if let Some((drag, to)) = self.drag.as_ref().zip(response.interact_pointer_pos())
            && let Some(layer) = layers.iter_mut().find(|l| l.id == drag.start.id)
        {
            let spot = place(&drag.start, looks.get(&layer.id), picture);
            match drag.grip {
                Grip::Move => {
                    // It sticks to the middle a little.
                    let snap = |at: f64, side: f32| if ((at - 0.5) * f64::from(side)).abs() < 6.0 { 0.5 } else { at };
                    let by = (to - drag.from) / picture.size();
                    layer.x = snap((drag.start.x + f64::from(by.x)).clamp(-0.2, 1.2), picture.width());
                    layer.y = snap((drag.start.y + f64::from(by.y)).clamp(-0.2, 1.2), picture.height());
                    if layer.x == 0.5 {
                        ui.painter().vline(picture.center().x, picture.y_range(), guide);
                    }
                    if layer.y == 0.5 {
                        ui.painter().hline(picture.x_range(), picture.center().y, guide);
                    }
                }
                Grip::Size => {
                    let grown = f64::from(to.distance(spot.pin) / drag.from.distance(spot.pin).max(1.0));
                    let away = (spot.turn.inverse() * (to - spot.pin)).abs() * 2.0 / picture.size();
                    match (&drag.start.what, &mut layer.what) {
                        (What::Text(start), What::Text(words)) => words.size = (start.size * grown).clamp(0.02, 2.0),
                        (What::Picture { width: start, .. }, What::Picture { width, .. }) => {
                            *width = (start * grown).clamp(0.01, 4.0);
                        }
                        (_, What::Cover { width, height, .. }) => {
                            *width = f64::from(away.x).clamp(0.01, 2.0);
                            *height = f64::from(away.y).clamp(0.01, 2.0);
                        }
                        _ => {}
                    }
                }
                Grip::Turn => {
                    let angle = |at: Pos2| f64::from((at - spot.pin).angle()).to_degrees();
                    let turn = drag.start.turn + angle(to) - angle(drag.from);
                    let turn = (turn + 180.0).rem_euclid(360.0) - 180.0;
                    // With Shift in steps, and else it sticks to straight.
                    let step = if ui.input(|i| i.modifiers.shift) { 15.0 } else { 90.0 };
                    let near = (turn / step).round() * step;
                    layer.turn = if step < 90.0 || (turn - near).abs() < 4.0 { near } else { turn };
                }
            }
        }
        let grip = self.drag.as_ref().map(|drag| drag.grip).or(hit.map(|(_, grip)| grip));
        if let Some(grip) = grip.filter(|_| response.hovered() || self.drag.is_some()) {
            ui.ctx().set_cursor_icon(match grip {
                Grip::Move => CursorIcon::Move,
                Grip::Size => CursorIcon::ResizeNwSe,
                Grip::Turn if self.drag.is_some() => CursorIcon::Grabbing,
                Grip::Turn => CursorIcon::Grab,
            });
        }

        // A thin line around what the pointer is on, handles on the selected one.
        for layer in layers.iter() {
            let mine = Some(layer.id) == *selected;
            if !mine && hit.is_none_or(|(id, _)| id != layer.id) {
                continue;
            }
            let spot = place(layer, looks.get(&layer.id), picture);
            let [a, b, c, d] = spot.corners();
            let line = Stroke::new(1.5, p.accent_ink);
            if shows(layer) {
                ui.painter().line(vec![a, b, c, d, a], line);
            } else {
                ui.painter().extend(Shape::dashed_line(&[a, b, c, d, a], line, 5.0, 4.0));
            }
            if !mine {
                continue;
            }
            for corner in [a, b, c, d] {
                let dot = Rect::from_center_size(corner, Vec2::splat(9.0));
                ui.painter().rect(dot, 2.0, p.ground, line, StrokeKind::Middle);
            }
            if turns(layer) {
                ui.painter().line_segment([spot.at(spot.area.center_top()), spot.knob()], line);
                ui.painter().circle(spot.knob(), 5.0, p.ground, line);
            }
        }
    }

    /// Keys only count when no field or slider wants them.
    fn keys(
        &mut self,
        ui: &Ui,
        picture: Option<Rect>,
        layers: &mut Vec<Layer>,
        selected: &mut Option<u32>,
    ) {
        // Escape has already left the field when it gets here.
        let busy = ui.memory(|m| m.focused()).is_some() || Popup::is_any_open(ui.ctx());
        if std::mem::replace(&mut self.busy, busy) || busy {
            return;
        }
        let pressed = |key: Key| ui.input(|i| i.key_pressed(key));
        if pressed(Key::Space) && !self.still && !self.film {
            self.paused = !self.paused;
        }
        if pressed(Key::Escape) {
            (self.picking, *selected) = (false, None);
        }
        let Some(at) = layers.iter().position(|layer| Some(layer.id) == *selected) else { return };
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            layers.remove(at);
            *selected = None;
            return;
        }
        let Some(size) = picture.map(|picture| picture.size()) else { return };
        let step = if ui.input(|i| i.modifiers.shift) { 10.0 } else { 1.0 };
        for (key, x, y) in [
            (Key::ArrowLeft, -1.0, 0.0),
            (Key::ArrowRight, 1.0, 0.0),
            (Key::ArrowUp, 0.0, -1.0),
            (Key::ArrowDown, 0.0, 1.0),
        ] {
            if pressed(key) {
                layers[at].x += step * x / f64::from(size.x);
                layers[at].y += step * y / f64::from(size.y);
            }
        }
    }

    /// The color of the backdrop where was clicked.
    fn pick_color(&mut self, ui: &Ui, stage: Rect) -> Option<[u8; 3]> {
        let response = ui.interact(stage, ui.scope_id().with("pick"), Sense::click());
        let response = response.on_hover_cursor(CursorIcon::Crosshair);
        let (movie, about) = self.backdrop.as_ref()?;
        let area = area_of(about, stage);
        let at = response.interact_pointer_pos().filter(|_| response.clicked())?;
        self.picking = false;
        let part = (at - area.min) / area.size();
        if !Rect::from_min_max(pos2(0.0, 0.0), pos2(0.999, 0.999)).contains(part.to_pos2()) {
            return None;
        }
        let (x, y) = ((part.x * movie.width as f32) as usize, (part.y * movie.height as f32) as usize);
        let frame = ((self.at * movie.fps) as usize).min(movie.frames() - 1);
        movie.frame(frame)[(y * movie.width + x) * 4..].first_chunk::<3>().copied()
    }

    /// Play and pause, where it is, and what comes out.
    fn timeline(&mut self, ui: &mut Ui, area: Rect, span: Option<(f64, Option<f64>)>) {
        let p = Palette::of(ui.ctx());
        let Some((movie, _)) = &self.backdrop else { return };
        let all = movie.frames() as f64 / movie.fps;
        let line = Rect::from_min_size(area.min, vec2(area.width(), 32.0));
        ui.scope_builder(UiBuilder::new().max_rect(line).layout(Layout::left_to_right(Align::Center)), |ui| {
            let (icon, name) = if self.paused { (Icon::Play, "Play (Space)") } else { (Icon::Pause, "Pause (Space)") };
            if icon_button(ui, icon, name).clicked() {
                self.paused = !self.paused;
            }
            // As wide at the start as at the end, so the line keeps its length.
            let wide = format!("{all:.1}").len();
            let clock = format!("{:>wide$.1} / {all:.1} s", self.at);
            let clock = ui.painter().layout_no_wrap(clock, mono(12.5), p.ink_2);
            let width = ui.available_width() - clock.size().x - 12.0;
            let (rect, response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
            response.widget_info(|| WidgetInfo::slider(true, self.at, "Time"));
            let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 16.0, 5.0));
            let x = |seconds: f64| track.left() + track.width() * (seconds / all).clamp(0.0, 1.0) as f32;
            if let Some(at) = response.interact_pointer_pos() {
                self.paused = true;
                self.at = (f64::from((at.x - track.left()) / track.width()) * all).clamp(0.0, all - 0.5 / movie.fps);
            }
            if response.has_focus() {
                let step = |key: Key| ui.input(|i| f64::from(i.num_presses(key) as u32));
                self.at += (step(Key::ArrowRight) - step(Key::ArrowLeft)) / movie.fps;
                self.at = self.at.clamp(0.0, all - 0.5 / movie.fps);
            }
            focus_ring(ui, &response, 6.0);
            ui.painter().rect_filled(track, 2.5, p.line);
            if let Some((from, to)) = span {
                let shown = Rect::from_x_y_ranges(x(from)..=x(to.unwrap_or(all)), track.y_range());
                ui.painter().rect_filled(shown, 2.5, p.accent);
            }
            ui.painter().circle(pos2(x(self.at), track.center().y), 6.5, p.ground, Stroke::new(3.0, p.accent_ink));
            response.on_hover_cursor(CursorIcon::PointingHand);
            ui.label(clock);
        });

        let at = pos2(area.left() + 8.0, line.bottom() + 14.0);
        let Some((text, color)) = self.facts(&p) else { return };
        let galley = ui.painter().layout(text, mono(12.5), color, area.width() - 16.0);
        ui.painter().galley(at - vec2(0.0, 8.0), galley, color);
    }

    /// One line about what comes out.
    fn facts(&self, p: &Palette) -> Option<(String, Color32)> {
        let (movie, about) = self.backdrop.as_ref()?;
        let shape = |(w, h): (u32, u32), frames: usize| {
            if self.still || self.film { format!("{w}×{h}") } else { format!("{w}×{h}  ·  {frames} frames") }
        };
        let (mut text, mut color) = (shape(about.whole(), movie.frames()), p.ink_2);
        if let Some(problem) = &self.problem {
            (text, color) = (problem.clone(), p.crit);
        } else if self.picking {
            text = "Click the color that has to become see-through.".into();
        } else if !self.is_current() {
            text = format!("{text}  ·  making it…");
        } else if let Some((movie, done)) = &self.made {
            // A tight limit can have made it smaller than was asked.
            text = shape(movie.size, movie.frames());
            if let Some(size) = self.size() {
                text = format!("{}  ·  {text}", human_size(size));
            }
            if done.over_limit {
                (text, color) = (format!("{text}  ·  still over the limit"), p.warn);
            }
        }
        Some((text, color))
    }
}
