//! Background threads. They never touch the interface: they send a message and
//! ask for a repaint, and the app picks it up on its next frame.

use crate::app::JobId;
use crate::player::Sound;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions, Vec2, vec2};
use laxy_core::convert::{Done, backdrop, convert, export};
use laxy_core::download::{self, Event, Request};
use laxy_core::errors::explain;
use laxy_core::estimate::loop_fps;
use laxy_core::gif::Backdrop;
use laxy_core::handoff;
use laxy_core::layers::{Canvas, Words, draw_text};
use laxy_core::media::{self, Info, Kind, Movie};
use laxy_core::mix::{Recipe, Recording};
use laxy_core::options::{Goal, Hardware, Tool};
use laxy_core::plan::{CropBox, Source, outputs};
use laxy_core::run::Failure;
use laxy_core::settings::{Cut, Settings, Trim};
use laxy_core::tools::{self, Gpu, Scratch};
use laxy_core::update::{self, Update};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

pub enum Msg {
    Probed(JobId, Result<Info, String>),
    Thumb(JobId, ColorImage),
    /// How far along a file is, and ffmpeg's speed.
    Progress(JobId, f64, Option<f64>),
    Finished(JobId, Result<Done, Failure>),
    BatchOver,
    /// Which video of a playlist is coming in.
    Item(JobId, u32, u32),
    Downloaded(JobId, Result<Vec<PathBuf>, Failure>),
    Sample(Result<PathBuf, Failure>),
    /// The pictures under the layers of a loop, and which run they are from.
    Backdrop(u64, Movie, Backdrop),
    /// The selected file before and after.
    Compared(u64, Result<Compared, Failure>),
    /// The sound of a file as a picture, and of which track.
    Wave(PathBuf, u32, Option<ColorImage>),
    /// A finished loop to play in the window.
    Loop(u64, Result<(Movie, Done), Failure>),
    /// Somebody opened these with the app while it was already open.
    Handed(Vec<PathBuf>),
    /// What a layer looks like.
    Art(u32, Option<Art>),
    /// The names of every font on this computer.
    Fonts(Vec<String>),
    /// For the audio editor.
    Recordings(Vec<Arc<Recording>>),
    /// The mix is a file now.
    Exported(PathBuf, Result<Done, Failure>),
    Picked(Pick, Vec<PathBuf>),
    Gpu(Gpu),
    Update(Update),
    Updating(f64),
    Updated(Result<(), String>),
    Say(String),
}

/// How a thread reaches the app.
#[derive(Clone)]
pub struct Mail {
    pub send: Sender<Msg>,
    pub ctx: Context,
}

impl Mail {
    pub fn tell(&self, msg: Msg) {
        let _ = self.send.send(msg);
        self.ctx.request_repaint();
    }
}

fn decode(png: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(png).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Put the picture in this file on the clipboard, for programs that don't take
/// files. On its own thread: a large photo takes a moment.
pub fn copy_picture(mail: Mail, file: PathBuf) {
    thread::spawn(move || {
        let copy = || {
            if !media::probe(&file).ok()?.still {
                return Some("This one moves, so it can only be copied as a file.");
            }
            // No picture is larger than that.
            let png = media::frame_png(&file, None, 0.0, Some(16383))?;
            let image = image::load_from_memory(&png).ok()?.into_rgba8();
            let (width, height) = (image.width() as usize, image.height() as usize);
            let image = arboard::ImageData { width, height, bytes: image.into_raw().into() };
            arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_image(image)).ok()?;
            Some("Copied the picture. Paste it anywhere.")
        };
        mail.tell(Msg::Say(copy().unwrap_or("Could not copy this picture.").into()));
    });
}

/// Reads files a few at a time, so one slow drive doesn't hold up the rest.
pub struct Prober(Sender<(JobId, PathBuf)>);

impl Prober {
    pub fn new(mail: &Mail) -> Self {
        let (queue, jobs) = channel::<(JobId, PathBuf)>();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..3 {
            let (jobs, mail) = (jobs.clone(), mail.clone());
            thread::spawn(move || {
                loop {
                    let next = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((id, path)) = next else { return };
                    let info = media::probe(&path);
                    mail.tell(Msg::Probed(id, info.clone()));
                    let Some(info) = info.ok().filter(|i| i.width > 0) else { continue };
                    // A little way in: many videos open on a black frame.
                    let at = (info.duration * 0.1).min(3.0);
                    let png = media::frame_png(&path, info.tile_group, at, Some(240));
                    if let Some(image) = png.as_deref().and_then(decode) {
                        mail.tell(Msg::Thumb(id, image));
                    }
                }
            });
        }
        Self(queue)
    }

    pub fn add(&self, id: JobId, path: PathBuf) {
        let _ = self.0.send((id, path));
    }
}

/// One file of a batch, with everything the thread needs to know about it.
#[derive(Clone, PartialEq)]
pub struct Task {
    pub id: JobId,
    pub path: PathBuf,
    pub info: Info,
    pub trim: Option<Trim>,
    pub clip: (f64, f64),
    pub crop: Option<CropBox>,
    pub canvas: Canvas,
    /// What follows it in the same output. These have no outputs of their own.
    pub joined: Vec<Task>,
    pub outputs: Vec<PathBuf>,
}

impl Task {
    /// The same without what is drawn on the picture.
    pub fn bare(&self) -> Self {
        let canvas = Canvas { layers: Vec::new(), ..self.canvas.clone() };
        Self { canvas, ..self.clone() }
    }

    pub fn source(&self) -> Source<'_> {
        let Self { trim, clip, crop, .. } = *self;
        let joined = self.joined.iter().map(Self::source).collect();
        Source {
            path: &self.path, info: &self.info, trim, clip, crop, canvas: &self.canvas, joined,
        }
    }

    fn run(&self, s: &Settings, cancel: &AtomicBool, mail: &Mail) -> Result<Done, Failure> {
        guarded(|| {
            convert(&self.source(), s, &self.outputs, cancel, |at, speed| {
                mail.tell(Msg::Progress(self.id, at, speed));
            })
        })
    }
}

/// A bug that one odd file brings out must not take the others with it, or leave
/// the window waiting for an answer.
fn guarded<T>(work: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
    let broken = |_| Err("The app tripped over this file. errors.log has the details.".to_owned().into());
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(broken)
}

pub fn run_batch(mail: Mail, tasks: Vec<Task>, s: Settings, cancel: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        // Without this a laptop goes to sleep halfway.
        let _awake = keepawake::Builder::default()
            .idle(true)
            .reason("Converting files")
            .app_name("Laxy's Toolbox")
            .app_reverse_domain("nl.laxy.toolbox")
            .create();
        // One picture or song leaves most of the processor alone, so a few go at
        // the same time. Not more, a large photo takes hundreds of MB.
        let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
        let hands = if matches!(s.tool, Tool::Images | Tool::Audio) { (cores / 2).clamp(1, 4) } else { 1 };
        let todo = Mutex::new(tasks.into_iter());
        let next = || todo.lock().unwrap_or_else(PoisonError::into_inner).next().filter(|_| !cancel.load(Ordering::Relaxed));
        thread::scope(|scope| {
            for _ in 0..hands {
                scope.spawn(|| {
                    while let Some(task) = next() {
                        mail.tell(Msg::Progress(task.id, 0.0, None));
                        mail.tell(Msg::Finished(task.id, task.run(&s, &cancel, &mail)));
                    }
                });
            }
        });
        mail.tell(Msg::BatchOver);
    })
}

/// Five seconds from the middle, to judge the quality before a long run.
pub fn run_sample(mail: Mail, mut task: Task, s: &Settings, cancel: Arc<AtomicBool>) -> JoinHandle<()> {
    let s = Settings { tool: Tool::Compress, goal: Goal::Quality, cut_only: false, ..s.clone() };
    let start = ((task.info.duration - 5.0) / 2.0).max(0.0);
    task.trim = Some((start, Some(start + 5.0)));
    task.joined.clear();
    thread::spawn(move || {
        let done = guarded(|| convert(&task.source(), &s, &task.outputs, &cancel, |_, _| {}));
        mail.tell(Msg::Sample(done.map(|_| task.outputs.remove(0))));
    })
}

/// Make the loop for real and read it back, so what plays in the window is what
/// the file will be, down to its size. With `renew`, first what is under its
/// layers. A video is only drawn, not encoded.
pub fn run_loop(mail: Mail, run: u64, task: Task, s: Settings, renew: bool, cancel: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let make = || {
            let frames = if renew {
                let (movie, about) = backdrop(&task.bare().source(), &s, &cancel)?;
                let frames = movie.frames();
                mail.tell(Msg::Backdrop(run, movie, about));
                Some(frames)
            } else {
                None
            };
            if s.tool == Tool::Compress {
                let (movie, _) = backdrop(&task.source(), &s, &cancel)?;
                return Ok((movie, Done { size: 0, over_limit: false }));
            }
            let done = convert(&task.source(), &s, &task.outputs, &cancel, |_, _| {})?;
            let fps = f64::from(loop_fps(&task.info, &s));
            let all = if s.tool == Tool::Images { 1.0 } else { 10.0 };
            let seconds = frames.map_or(all, |frames| frames as f64 / fps);
            let movie = media::movie(&task.outputs[0], fps, seconds);
            Ok((movie.ok_or_else(|| "This loop could not be played.".to_owned())?, done))
        };
        let made = guarded(make);
        let _ = std::fs::remove_file(&task.outputs[0]);
        mail.tell(Msg::Loop(run, made));
    })
}

/// Work that starts over when what it is about changes, once that has been
/// still for a moment: a slider that is being dragged changes sixty times a
/// second.
#[derive(Default)]
pub struct Redo {
    pub recipe: Option<(Task, Settings)>,
    /// When it last changed, until it has been started.
    changed: Option<f64>,
    pub run: u64,
    cancel: Option<Arc<AtomicBool>>,
}

impl Redo {
    /// What stops the new run, if it is time to start one. Not while `hold`.
    pub fn due(&mut self, ctx: &Context, recipe: (Task, Settings), hold: bool) -> Option<Arc<AtomicBool>> {
        const PAUSE: f64 = 0.35;
        // Never the same number twice, also not in another preview: the result
        // of an older run can still be on its way.
        static RUNS: AtomicU64 = AtomicU64::new(1);
        let now = ctx.input(|i| i.time);
        if self.recipe.as_ref() != Some(&recipe) {
            self.stop();
            // The first one doesn't have to wait for anything.
            self.changed = Some(if self.run == 0 { f64::MIN } else { now });
            self.recipe = Some(recipe);
        }
        let changed = self.changed?;
        if now - changed < PAUSE || hold {
            ctx.request_repaint_after_secs((PAUSE - (now - changed)).max(0.05) as f32);
            return None;
        }
        self.changed = None;
        self.run = RUNS.fetch_add(1, Ordering::Relaxed);
        Some(self.cancel.insert(Arc::default()).clone())
    }

    pub fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Stop, and start over the next time.
    pub fn forget(&mut self) {
        self.stop();
        (self.recipe, self.changed) = (None, None);
    }

    /// Whether this is the run that is wanted now. One that was stopped can still
    /// say something, about how things were before.
    pub fn is_on(&self, run: u64) -> bool {
        self.run == run && self.cancel.is_some()
    }

    /// The run is finished.
    pub fn over(&mut self) {
        self.cancel = None;
    }

    /// Nothing is running or about to.
    pub fn is_over(&self) -> bool {
        self.cancel.is_none() && self.changed.is_none()
    }

    pub fn cancel(&self) -> Option<&Arc<AtomicBool>> {
        self.cancel.as_ref()
    }
}

impl Drop for Redo {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The settings that say something about the picture of one file.
pub fn quiet(s: &Settings) -> Settings {
    Settings { outdir: String::new(), join: false, advanced: false, cut: Cut::default(), ..s.clone() }
}

/// A picture out of a file that was made to look at.
pub struct Made {
    pub image: ColorImage,
    /// Of the file, as `image` can be smaller.
    pub shape: (u32, u32),
    pub bytes: u64,
}

/// One picture of a file, before and after.
pub struct Compared {
    /// None when that is still the same.
    pub before: Option<Made>,
    pub after: Made,
}

/// Make it for real, and look at it `moment` seconds in. `plain` are settings
/// that leave the picture as it was, only cut and turned the same way.
pub fn run_compare(
    mail: Mail,
    run: u64,
    task: Task,
    s: Settings,
    plain: Option<Settings>,
    moment: f64,
    cancel: Arc<AtomicBool>,
) -> JoinHandle<()> {
    // What this graphics card takes.
    let side = mail.ctx.input(|i| i.max_texture_side).min(4096) as u32;
    thread::spawn(move || {
        let make = |task: &Task, s: &Settings| -> Result<Made, Failure> {
            let scratch = Scratch::new(&std::env::temp_dir()).map_err(|e| e.to_string())?;
            let files = outputs(&task.source(), s, Some(&scratch.0));
            let done = convert(&task.source(), s, &files, &cancel, |_, _| {})?;
            let png = media::frame_png(&files[0], None, moment, Some(side));
            let image = png.as_deref().and_then(decode);
            let image = image.ok_or_else(|| "The result could not be shown.".to_owned())?;
            let info = media::probe(&files[0])?;
            Ok(Made { image, shape: (info.width, info.height), bytes: done.size })
        };
        let both = || thread::scope(|scope| {
            let before = scope.spawn(|| plain.as_ref().map(|plain| make(&task.bare(), plain)).transpose());
            let after = make(&task, &s)?;
            Ok(Compared { before: before.join().unwrap_or_else(|panic| resume_unwind(panic))?, after })
        });
        mail.tell(Msg::Compared(run, guarded(both)));
    })
}

/// See what these files have for the audio editor, and then how loud it is.
pub fn read_recordings(mail: Mail, files: Vec<PathBuf>) {
    thread::spawn(move || {
        let mut all = Vec::new();
        for file in files {
            match Recording::all(&file) {
                Ok(found) => {
                    all.extend(found.clone());
                    mail.tell(Msg::Recordings(found));
                }
                Err(problem) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    mail.tell(Msg::Say(format!("{name}: {problem}")));
                }
            }
        }
        for recording in all {
            // Without it there is only no wave to see.
            let _ = recording.listen();
            mail.ctx.request_repaint();
        }
    });
}

/// Make a mix to play. It can already be used while it comes in.
pub fn render(mail: Mail, recipe: Recipe, sound: Arc<Sound>, cancel: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let (ctx, into) = (mail.ctx.clone(), sound.clone());
        let done = recipe.render(&cancel, move |out| into.fill(out, || ctx.request_repaint()));
        if let Err(Failure::Failed(log)) = done {
            sound.broken.store(true, Ordering::Relaxed);
            mail.tell(Msg::Say(format!("This can't be played: {}", explain(&log))));
        }
    })
}

pub fn run_export(
    mail: Mail,
    id: JobId,
    recipe: Recipe,
    s: Settings,
    file: PathBuf,
    cancel: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let done = guarded(|| export(&recipe, &s, &file, &cancel, |at, speed| mail.tell(Msg::Progress(id, at, speed))));
        mail.tell(Msg::Exported(file, done));
    })
}

/// Draw the loudness of a track from start to end.
pub fn draw_wave(mail: Mail, path: PathBuf, track: u32) {
    thread::spawn(move || {
        let mut cmd = tools::command(tools::path("ffmpeg"));
        cmd.args(["-v", "error", "-i"]).arg(&path);
        let draw = format!("[0:a:{track}]aformat=channel_layouts=mono,showwavespic=s=1600x320:colors=white:scale=sqrt");
        cmd.args(["-filter_complex", &draw, "-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"]);
        let png = tools::output(&mut cmd, std::time::Duration::from_secs(120)).ok();
        mail.tell(Msg::Wave(path, track, png.and_then(|out| decode(&out.stdout))));
    });
}

/// What a layer shows, and so what has to be drawn again when it changes.
#[derive(Clone, PartialEq)]
pub enum Subject {
    /// Words, for a picture of this size.
    Text(Words, (u32, u32)),
    Picture(PathBuf),
}

pub struct Art {
    pub frames: Vec<ColorImage>,
    pub fps: f64,
    /// In pixels of the picture it is for. For a picture only the shape counts.
    pub size: Vec2,
    /// From the point that a text is placed by to its middle.
    pub offset: Vec2,
    /// What a text was drawn for, to scale it until it is drawn again.
    pub words_size: f64,
    pub short_side: f32,
}

pub fn draw_layer(mail: Mail, layer: u32, subject: Subject, folder: Option<PathBuf>) {
    thread::spawn(move || {
        let art = match subject {
            Subject::Text(words, size) => folder.and_then(|folder| {
                // More than one can be drawn at a time.
                let folder = folder.join(format!("text{layer}"));
                std::fs::create_dir_all(&folder).ok()?;
                let text = draw_text(&words, size, &folder)?;
                let scale = text.scale as f32;
                Some(Art {
                    frames: vec![ColorImage::from_rgba_premultiplied([text.width, text.height], &text.rgba)],
                    fps: 1.0,
                    size: vec2(text.width as f32, text.height as f32) / scale,
                    offset: vec2(text.offset.0 as f32, text.offset.1 as f32),
                    words_size: words.size,
                    short_side: size.0.min(size.1) as f32,
                })
            }),
            Subject::Picture(path) => media::probe(&path).ok().and_then(|info| {
                let fps = 15.0;
                let frames = if info.still {
                    vec![decode(&media::frame_png(&path, info.tile_group, 0.0, Some(800))?)?]
                } else {
                    let movie = media::movie(&path, fps, info.duration.min(20.0))?;
                    let size = [movie.width, movie.height];
                    (0..movie.frames()).map(|n| ColorImage::from_rgba_unmultiplied(size, movie.frame(n))).collect()
                };
                let size = vec2(info.width as f32, info.height as f32);
                Some(Art { frames, fps, size, offset: Vec2::ZERO, words_size: 1.0, short_side: 1.0 })
            }),
        };
        mail.tell(Msg::Art(layer, art));
    });
}

pub fn list_fonts(mail: Mail) {
    thread::spawn(move || {
        let mut fonts = fontique::Collection::new(fontique::CollectionOptions { shared: false, system_fonts: true });
        // Names with a dot are the system's own, for its menus.
        let mut names: Vec<String> =
            fonts.family_names().filter(|name| !name.starts_with('.')).map(str::to_owned).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        mail.tell(Msg::Fonts(names));
    });
}

/// Take in files from later starts of the app. `claim` is what makes this the
/// window that gets them.
pub fn receive_files(mail: Mail, mut claim: Option<std::fs::File>) {
    thread::spawn(move || {
        loop {
            // The window that had it may have closed: take over.
            claim = claim.or_else(handoff::claim);
            if claim.is_none() {
                thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }
            let files = handoff::collect();
            if !files.is_empty() {
                mail.tell(Msg::Handed(files));
            }
            // shortcut: looks four times a second, a real pipe if that ever shows up in the battery.
            thread::sleep(std::time::Duration::from_millis(250));
        }
    });
}

pub fn run_download(mail: Mail, id: JobId, request: Request, cancel: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let files = download::download(&request, &cancel, |event| match event {
            Event::Preparing => mail.tell(Msg::Say("Getting the downloader ready…".into())),
            Event::Progress(at) => mail.tell(Msg::Progress(id, at, None)),
            Event::Item(item, total) => mail.tell(Msg::Item(id, item, total)),
        });
        mail.tell(Msg::Downloaded(id, files));
    })
}

pub fn check_gpus(mail: Mail) {
    thread::spawn(move || {
        for hardware in [Hardware::Nvenc, Hardware::Amf, Hardware::Qsv] {
            mail.tell(Msg::Gpu(tools::try_gpu(hardware)));
        }
    });
}

/// Look for a newer version. `asked` is by hand, and then it always answers.
pub fn check_update(mail: Mail, asked: bool) {
    thread::spawn(move || match update::check(env!("CARGO_PKG_VERSION")) {
        Some(update) => mail.tell(Msg::Update(update)),
        None if asked => mail.tell(Msg::Say("There is no newer version.".into())),
        None => {}
    });
}

pub fn install_update(mail: Mail, update: Update, cancel: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let result = update::install(&update, &cancel, |at| mail.tell(Msg::Updating(at)));
        mail.tell(Msg::Updated(result));
    })
}

/// What a file dialog is open for.
#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Files,
    Folder,
    SaveTo,
    Subtitles,
    Lut,
    /// Something to put on a loop.
    Picture,
    /// Where to save the frame of a file at a time.
    Frame(JobId, f64),
}

/// Open a file dialog. It gets a thread because it blocks until it is closed.
pub fn pick(mail: Mail, what: Pick, name: String) {
    thread::spawn(move || {
        let dialog = rfd::FileDialog::new();
        let one = |path: Option<PathBuf>| path.into_iter().collect();
        let picked = match what {
            Pick::Files => dialog.pick_files().unwrap_or_default(),
            Pick::Folder | Pick::SaveTo => one(dialog.pick_folder()),
            Pick::Subtitles => {
                one(dialog.add_filter("Subtitles", &["srt", "ass", "vtt"]).pick_file())
            }
            Pick::Lut => one(dialog.add_filter("LUT", &["cube", "3dl", "dat", "m3d", "csp"]).pick_file()),
            Pick::Picture => {
                let kinds = [Kind::Image, Kind::Gif, Kind::Video];
                let known = media::EXTENSIONS.iter().filter(|(kind, _)| kinds.contains(kind));
                let known: Vec<_> = known.flat_map(|(_, extensions)| *extensions).collect();
                dialog.add_filter("Pictures and videos", &known).pick_files().unwrap_or_default()
            }
            Pick::Frame(..) => {
                one(dialog.add_filter("PNG image", &["png"]).set_file_name(name).save_file())
            }
        };
        mail.tell(Msg::Picked(what, picked));
    });
}

/// Write one frame at full size.
pub fn save_frame(mail: Mail, video: PathBuf, tiles: Option<u32>, seconds: f64, to: PathBuf) {
    thread::spawn(move || {
        let png = media::frame_png(&video, tiles, seconds, None);
        let saved = png.is_some_and(|png| std::fs::write(&to, png).is_ok());
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        mail.tell(Msg::Say(if saved { format!("Saved {name}.") } else { "Could not save that frame.".into() }));
    });
}

/// Open a file in its own program, or show it in its folder.
pub fn open(mail: &Mail, path: &Path, in_folder: bool) {
    let (mail, path) = (mail.clone(), path.to_owned());
    thread::spawn(move || {
        let result = if in_folder { opener::reveal(&path) } else { opener::open(&path) };
        if result.is_err() {
            mail.tell(Msg::Say(format!("Could not open {}.", path.display())));
        }
    });
}

/// Which preview frame a request is for. A newer request for the same slot
/// replaces one that hasn't started, so dragging a slider stays smooth.
///
/// The first of these goes first.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    /// Large, above the queue.
    Stage,
    /// Large, to draw a crop on.
    Crop,
    Start,
    End,
    /// A place in the row of small ones under a video.
    Strip(u8),
}

/// A file, its tile group, and a time in tenths of a second.
type Frame = (PathBuf, Option<u32>, u64);

struct Shown {
    frame: Frame,
    texture: Option<TextureHandle>,
}

pub struct Previews {
    ctx: Context,
    wanted: Arc<(Mutex<HashMap<Slot, Frame>>, Condvar)>,
    requested: HashMap<Slot, Frame>,
    ready: Receiver<(Slot, Frame, Option<ColorImage>)>,
    shown: HashMap<Slot, Shown>,
}

impl Previews {
    pub fn new(ctx: &Context) -> Self {
        let wanted = Arc::new((Mutex::new(HashMap::<Slot, Frame>::new()), Condvar::new()));
        let (send, ready) = channel();
        let (queue, repaint) = (wanted.clone(), ctx.clone());
        thread::spawn(move || {
            loop {
                let (lock, bell) = &*queue;
                let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
                let mut guard = bell
                    .wait_while(guard, |wanted| wanted.is_empty())
                    .unwrap_or_else(PoisonError::into_inner);
                let Some(slot) = guard.keys().min().copied() else { continue };
                let Some(frame) = guard.remove(&slot) else { continue };
                drop(guard);
                let side = match slot {
                    Slot::Stage | Slot::Crop => 1280,
                    Slot::Start | Slot::End => 320,
                    Slot::Strip(_) => 160,
                };
                let png = media::frame_png(&frame.0, frame.1, frame.2 as f64 / 10.0, Some(side));
                let image = png.as_deref().and_then(decode);
                if send.send((slot, frame, image)).is_err() {
                    return;
                }
                repaint.request_repaint();
            }
        });
        Self {
            ctx: ctx.clone(),
            wanted,
            requested: HashMap::new(),
            ready,
            shown: HashMap::new(),
        }
    }

    /// The frame at `seconds`, or the last one of the same file until it is in.
    pub fn frame(
        &mut self,
        slot: Slot,
        path: &Path,
        tiles: Option<u32>,
        seconds: f64,
    ) -> Option<TextureHandle> {
        while let Ok((slot, frame, image)) = self.ready.try_recv() {
            let texture = image.map(|i| self.ctx.load_texture("preview", i, TextureOptions::LINEAR));
            self.shown.insert(slot, Shown { frame, texture });
        }
        let frame = (path.to_owned(), tiles, (seconds.max(0.0) * 10.0) as u64);
        if self.requested.get(&slot) != Some(&frame) {
            self.requested.insert(slot, frame.clone());
            let (lock, bell) = &*self.wanted;
            lock.lock().unwrap_or_else(PoisonError::into_inner).insert(slot, frame);
            bell.notify_one();
        }
        self.shown.get(&slot).filter(|s| s.frame.0 == path)?.texture.clone()
    }
}
