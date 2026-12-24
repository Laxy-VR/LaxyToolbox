//! What the app knows and does. `screen.rs` draws it.

use crate::desktop::{self, Tell};
use crate::loops::LoopView;
use crate::mixer::Mixer;
use crate::stage::Stage;
use crate::theme;
use crate::tools::{self, Page};
use crate::work::{self, Mail, Msg, Pick, Previews, Prober, Task};
use eframe::egui::*;
use laxy_core::config::Config;
use laxy_core::convert::Done;
use laxy_core::download::{Request, is_link};
use laxy_core::errors::explain;
use laxy_core::estimate::{output_bytes, recommend};
use laxy_core::layers::{Canvas, Layer, What, Words};
use laxy_core::media::{Info, Kind, expand};
use laxy_core::options::*;
use laxy_core::plan::{CropBox, free_path, outputs, path_key};
use laxy_core::run::{Failure, stop_everything};
use laxy_core::settings::{Cut, Settings};
use laxy_core::text::human_size;
use laxy_core::tools::{Gpu, Scratch, downloads_dir};
use laxy_core::update::{self, Update};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub type JobId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Reading,
    Ready,
    Failed(String),
    Waiting,
    Running(f64),
    /// `from` is what went into it: one file, or all that were joined.
    Done { size: u64, over_limit: bool, from: u64 },
    /// Finished as a part of the file that the first row is about.
    Joined,
}

pub struct Job {
    pub id: JobId,
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub status: Status,
    pub info: Option<Info>,
    pub thumb: Option<TextureHandle>,
    /// The part of this file to use, unless every file shares one.
    pub cut: Cut,
    pub crop: Option<CropBox>,
    pub outputs: Vec<PathBuf>,
    pub link: Option<Link>,
}

/// A file that came from the internet.
pub struct Link {
    pub cancel: Arc<AtomicBool>,
    /// The height that was asked for; None is the best there is.
    pub height: Option<u32>,
    /// Sites already compress their videos, so a download sits out until
    /// somebody wants to do more with it.
    pub parked: bool,
}

impl Job {
    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Waiting | Status::Running(_))
    }

    /// One picture, without any time in it.
    fn is_still(&self) -> bool {
        self.info.as_ref().is_some_and(|info| info.still)
    }

    pub fn is_parked(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.parked)
    }

    /// What opening or copying this row is about.
    pub fn results(&self) -> &[PathBuf] {
        match self.status {
            Status::Done { .. } | Status::Joined => &self.outputs,
            _ if self.info.is_some() => std::slice::from_ref(&self.path),
            _ => &[],
        }
    }
}

#[derive(PartialEq)]
pub enum View {
    Tool,
    Settings,
}

pub struct Batch {
    cancel: Arc<AtomicBool>,
    started: Instant,
    ids: Vec<JobId>,
    /// They all become one file.
    joined: bool,
    finished: usize,
    /// How far the files are that it is on.
    at: HashMap<JobId, f64>,
    speed: Option<f64>,
}

impl Batch {
    /// How many files come out.
    fn files(&self) -> usize {
        if self.joined { 1 } else { self.ids.len() }
    }

    pub fn overall(&self) -> f64 {
        (self.finished as f64 + self.at.values().sum::<f64>()) / self.files().max(1) as f64
    }

    /// "2/5  ·  41%  ·  3.2x  ·  ~2m 10s left"
    pub fn line(&self) -> String {
        let (all, done) = (self.files(), self.overall());
        let mut parts = Vec::new();
        if all > 1 {
            parts.push(format!("{}/{all}", (self.finished + 1).min(all)));
        }
        parts.push(format!("{:.0}%", done * 100.0));
        parts.extend(self.speed.map(|speed| format!("{speed:.1}x")));
        if done > 0.02 {
            let left = (self.started.elapsed().as_secs_f64() * (1.0 - done) / done) as u64;
            parts.push(match left {
                0..60 => format!("~{left}s left"),
                60..3600 => format!("~{}m {}s left", left / 60, left % 60),
                _ => format!("~{}h {}m left", left / 3600, left % 3600 / 60),
            });
        }
        parts.join("  ·  ")
    }
}

/// A question over the window.
pub enum Ask {
    /// These names are taken.
    Replace(Vec<Task>, Vec<String>),
    Quit,
    Update,
    Reset,
}

pub enum Answer {
    Yes,
    /// Give the new files a free name instead.
    KeepBoth,
    No,
}

/// A crop being drawn. The box is in fractions of the picture.
pub struct CropEdit {
    pub job: JobId,
    /// None until something was drawn.
    pub drawn: Option<Rect>,
    /// Degrees that the picture is turned under it, clockwise.
    pub turn: f64,
    /// The box as far as it is on the turned picture.
    pub area: Rect,
    /// The sides that follow the pointer: left, top, right, bottom.
    pub grip: [bool; 4],
}

/// What a tool's settings ask the app to do.
pub enum Action {
    Start,
    Sample,
    AddText,
    AddPicture,
    AddCover,
    /// Click on the color that has to become see-through.
    PickColor,
    Crop,
    ClearCrop,
    PickSubtitles,
    /// A LUT file, for the colors of the open tool.
    PickLut,
    SaveFrame(f64),
}

pub struct App {
    pub settings: Settings,
    pub view: View,
    pub jobs: Vec<Job>,
    pub selected: Option<JobId>,
    /// The row that was last scrolled to.
    pub seen: Option<JobId>,
    next_id: JobId,
    pub url: String,
    /// One trim and clip for every file, instead of each its own.
    pub same_cut: bool,
    /// Quality and audio were set, from the first video or by hand.
    pub tuned: bool,
    /// What just happened, and until when to say so.
    message: Option<(String, f64)>,
    pub gpus: Vec<Gpu>,
    /// Still finding out what the graphics card can do.
    pub gpus_pending: bool,
    pub batch: Option<Batch>,
    pub sample: Option<Arc<AtomicBool>>,
    /// Where samples go, until the app closes.
    samples: Option<Scratch>,
    pub picking: bool,
    pub ask: Option<Ask>,
    pub crop: Option<CropEdit>,
    /// What is above the queue, and for the GIF tool the loop being edited with
    /// the selected layer on it.
    pub stage: Stage,
    pub looping: Option<LoopView>,
    pub layer: Option<u32>,
    pub mixer: Mixer,
    /// Whether everything became one file on the last look.
    joined: bool,
    pub fonts: Vec<String>,
    pub config: Config,
    /// None in tests: nothing is read or kept, and nothing goes online.
    config_file: Option<PathBuf>,
    pub preset_name: String,
    pub update: Option<Update>,
    pub updating: Option<f64>,
    /// Closing anyway, so don't ask.
    quitting: bool,
    pub mail: Mail,
    /// None in tests.
    desktop: Option<Sender<Tell>>,
    inbox: Receiver<Msg>,
    prober: Prober,
    pub previews: Previews,
    clipboard: Option<arboard::Clipboard>,
    paste: bool,
    threads: Vec<JoinHandle<()>>,
}

impl App {
    pub fn new(ctx: &Context, files: Vec<PathBuf>, config_file: Option<PathBuf>) -> Self {
        let config = config_file.as_deref().map(Config::load).unwrap_or_default();
        theme::install_fonts(ctx);
        let (send, inbox) = channel();
        let mail = Mail { send, ctx: ctx.clone() };
        let online = config_file.is_some();
        if online {
            work::check_gpus(mail.clone());
            if config.prefs.updates {
                work::check_update(mail.clone(), false);
            }
        }
        let mut app = Self {
            settings: Settings::default(),
            view: View::Tool,
            jobs: Vec::new(),
            selected: None,
            seen: None,
            next_id: 0,
            url: String::new(),
            same_cut: false,
            tuned: !config.prefs.suit,
            message: None,
            gpus: Vec::new(),
            gpus_pending: online,
            batch: None,
            sample: None,
            samples: None,
            picking: false,
            ask: None,
            crop: None,
            stage: Stage::default(),
            looping: None,
            layer: None,
            mixer: Mixer::default(),
            joined: false,
            fonts: Vec::new(),
            desktop: None,
            config,
            config_file,
            preset_name: String::new(),
            update: None,
            updating: None,
            quitting: false,
            prober: Prober::new(&mail),
            previews: Previews::new(ctx),
            clipboard: arboard::Clipboard::new().ok(),
            paste: false,
            threads: Vec::new(),
            mail,
            inbox,
        };
        app.dress(ctx);
        if online && app.config.prefs.right_click {
            // The app may have been moved since.
            app.set_right_click(true);
        }
        app.add(ctx, files);
        app
    }

    /// Connect to the taskbar and the rest. `window` is its handle on Windows.
    pub fn with_desktop(mut self, window: isize) -> Self {
        self.desktop = Some(desktop::start(window));
        self
    }

    fn tell_desktop(&self, tell: Tell) {
        if let Some(desktop) = &self.desktop {
            let _ = desktop.send(tell);
        }
    }

    pub fn set_right_click(&self, on: bool) {
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            if let Err(e) = desktop::set_right_click(on) {
                mail.tell(Msg::Say(format!("Could not change the right-click menu: {e}")));
            }
        });
    }

    /// Something is finished. Only worth a word when nobody is looking.
    fn finished(&self, ctx: &Context, text: &str) {
        if ctx.input(|i| i.focused) {
            return;
        }
        let nudge = ViewportCommand::RequestUserAttention(UserAttentionType::Informational);
        ctx.send_viewport_cmd(nudge);
        if self.config.prefs.notify {
            self.tell_desktop(Tell::Done(text.into()));
        }
    }

    pub fn page(&self) -> &'static Page {
        tools::page(self.settings.tool)
    }

    pub fn job(&self, id: JobId) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }

    fn job_mut(&mut self, id: JobId) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|j| j.id == id)
    }

    pub fn say(&mut self, ctx: &Context, message: impl Into<String>) {
        self.message = Some((message.into(), ctx.input(|i| i.time) + 6.0));
        ctx.request_repaint_after_secs(6.1);
    }

    pub fn message(&self, ctx: &Context) -> Option<&str> {
        let now = ctx.input(|i| i.time);
        self.message.as_ref().filter(|m| m.1 > now).map(|m| m.0.as_str())
    }

    // ---- The queue ----

    fn new_job(&mut self, path: PathBuf, name: String, kind: Kind, status: Status) -> &mut Job {
        let id = self.next_id;
        self.next_id += 1;
        self.jobs.push(Job {
            id,
            path,
            name,
            kind,
            status,
            info: None,
            thumb: None,
            cut: Cut::default(),
            crop: None,
            outputs: Vec::new(),
            link: None,
        });
        self.jobs.last_mut().expect("just added")
    }

    pub fn add(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.is_mixing() {
            let mut found = expand(paths);
            found.retain(|path| Kind::of(path).is_some_and(|kind| matches!(kind, Kind::Audio | Kind::Video)));
            if found.is_empty() {
                self.say(ctx, "There is no sound in that.");
            }
            self.mix_files(found);
            return;
        }
        let found = expand(paths);
        if found.is_empty() {
            self.say(ctx, "Nothing there that this app can open.");
            return;
        }
        let before = self.jobs.len();
        let mut known: HashSet<_> = self.jobs.iter().map(|job| job.path.clone()).collect();
        for path in found {
            let Some(kind) = Kind::of(&path) else { continue };
            if !known.insert(path.clone()) {
                continue;
            }
            let id = self.new_job(path.clone(), file_name(&path), kind, Status::Reading).id;
            self.prober.add(id, path);
        }
        if self.jobs.len() == before {
            self.say(ctx, "Already in the queue.");
        }
    }

    /// Whether the open tool can work on this file.
    pub fn can_use(&self, job: &Job) -> bool {
        job.info.is_some() && !job.is_parked() && (self.page().accepts)(job)
    }

    /// Whether photos sit out: between videos they are only part of a loop when
    /// it is all joined.
    fn skips_photos(&self) -> bool {
        let gif = self.settings.tool == Tool::Gif && !self.settings.join;
        gif && self.jobs.iter().any(|job| self.can_use(job) && !job.is_still())
    }

    /// The files that the open tool will work on.
    pub fn used(&self) -> impl Iterator<Item = &Job> {
        let skips = self.skips_photos();
        self.jobs.iter().filter(move |job| self.can_use(job) && !(skips && job.is_still()))
    }

    /// Whether this is one of those.
    pub fn uses(&self, job: &Job) -> bool {
        self.can_use(job) && !(job.is_still() && self.skips_photos())
    }

    pub fn selected_job(&self) -> Option<&Job> {
        self.selected.and_then(|id| self.job(id))
    }

    /// Keep a file selected that the open tool can work on, if there is one.
    pub fn select_usable(&mut self) {
        if !self.selected_job().is_some_and(|j| self.uses(j)) {
            let first = self.used().next().map(|j| j.id);
            self.selected = first.or(self.selected);
        }
    }

    /// Take a file out. One that is being converted stays until that is over.
    pub fn remove(&mut self, id: JobId) {
        let Some(at) = self.jobs.iter().position(|j| j.id == id) else { return };
        if self.jobs[at].is_busy() && self.jobs[at].info.is_some() {
            return;
        }
        if let Some(link) = &self.jobs[at].link {
            link.cancel.store(true, Ordering::Relaxed);
        }
        self.jobs.remove(at);
        if self.selected == Some(id) {
            self.selected = self.jobs.get(at).or(self.jobs.last()).map(|j| j.id);
        }
    }

    /// The part of a file that counts: its own, or the one they all share.
    pub fn cut_of<'a>(&'a self, job: &'a Job) -> &'a Cut {
        if self.same_cut { &self.settings.cut } else { &job.cut }
    }

    pub fn cut_mut(&mut self, id: JobId) -> Option<&mut Cut> {
        if self.same_cut { Some(&mut self.settings.cut) } else { self.job_mut(id).map(|job| &mut job.cut) }
    }

    /// Whether the queue is about to become one file.
    pub fn joins(&self) -> bool {
        let s = &self.settings;
        let split = s.tool == Tool::Compress && s.goal == Goal::Split && !s.cut_only;
        let can = matches!(s.tool, Tool::Compress | Tool::Gif | Tool::Audio);
        (s.join || self.has_photos()) && can && !split && self.used().nth(1).is_some()
    }

    /// Whether the GIF tool has nothing but photos, which always go together.
    pub fn has_photos(&self) -> bool {
        let mut used = self.jobs.iter().filter(|job| self.can_use(job)).filter_map(|job| job.info.as_ref());
        self.settings.tool == Tool::Gif && used.next().is_some_and(|i| i.still) && used.all(|i| i.still)
    }

    /// Whether files become one loop, which has one thing on it. Joined videos
    /// each keep their own.
    pub fn is_one_loop(&self) -> bool {
        self.settings.tool == Tool::Gif && self.joins()
    }

    /// What is on the selected file, or on all of them.
    pub fn canvas(&self) -> Option<&Canvas> {
        let tool = self.settings.tool;
        if self.same_cut || self.is_one_loop() {
            return Some(self.settings.cut.on(tool));
        }
        self.selected_job().filter(|job| self.uses(job)).map(|job| job.cut.on(tool))
    }

    pub fn canvas_mut(&mut self) -> Option<&mut Canvas> {
        let tool = self.settings.tool;
        if self.same_cut || self.is_one_loop() {
            return Some(self.settings.cut.on_mut(tool));
        }
        let id = self.selected.filter(|id| self.job(*id).is_some_and(|job| self.uses(job)))?;
        self.job_mut(id).map(|job| job.cut.on_mut(tool))
    }

    /// When files become one, what was on the selected one comes along.
    pub fn follow_joining(&mut self) {
        let joined = self.joins();
        if joined
            && !self.joined
            && self.settings.cut.canvas == Canvas::default()
            && let Some(job) = self.selected_job()
        {
            self.settings.cut.canvas = job.cut.canvas.clone();
        }
        self.joined = joined;
    }

    /// Put something on the loop, in front of the rest, and open the editor.
    pub fn add_layer(&mut self, what: What) {
        let Some(canvas) = self.canvas_mut() else { return };
        // The first two texts go where captions go.
        let texts = canvas.layers.iter().filter(|l| matches!(l.what, What::Text(_))).count();
        let y = match (&what, texts) {
            (What::Text(_), 0) => 0.12,
            (What::Text(_), 1) => 0.88,
            _ => 0.5,
        };
        let id = canvas.layers.iter().map(|layer| layer.id).max().map_or(1, |id| id + 1);
        let write = matches!(what, What::Text(_));
        canvas.layers.push(Layer::new(id, what, 0.5, y));
        self.layer = Some(id);
        self.config.prefs.preview = true;
        self.looping.get_or_insert_default().write = write;
    }

    fn add_pictures(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            self.add_layer(What::Picture { path, width: 0.3 });
        }
    }

    /// About how large the file will be that comes out of this one.
    pub fn estimate(&self, job: &Job) -> Option<u64> {
        let shown = self.selected == Some(job.id) && !self.joins();
        let about = || output_bytes(job.info.as_ref()?, job.crop, &self.settings, self.cut_of(job)).map(|b| b as u64);
        shown.then(|| self.made_size()).flatten().or_else(about)
    }

    /// The bytes of the file above the queue, when that is the whole file and
    /// made with these settings.
    pub fn made_size(&self) -> Option<u64> {
        match self.settings.tool {
            _ if !self.is_staged() => None,
            Tool::Gif => self.looping.as_ref().and_then(LoopView::size),
            Tool::Images if self.is_editing() => self.looping.as_ref().and_then(LoopView::size),
            Tool::Images => self.stage.size(),
            _ => None,
        }
    }

    // ---- Running ----

    /// What the open tool does with a file. More than one part of it becomes
    /// one output, so they travel together.
    pub fn task(&self, job: &Job) -> Result<Task, String> {
        let cut = self.cut_of(job);
        let named = |problem: &str| format!("{}: {problem}", job.name);
        let whole = Task {
            id: job.id,
            path: job.path.clone(),
            info: job.info.clone().ok_or_else(|| named("not read yet"))?,
            trim: None,
            clip: (0.0, 0.0),
            crop: job.crop,
            canvas: cut.on(self.settings.tool).clone(),
            joined: Vec::new(),
            outputs: Vec::new(),
        };
        let mut parts: Vec<Task> = match self.settings.tool {
            // All of a photo is one moment.
            Tool::Gif if whole.info.still => Vec::new(),
            Tool::Gif => {
                let clips = cut.clips().map_err(named)?;
                clips.into_iter().map(|clip| Task { clip, ..whole.clone() }).collect()
            }
            Tool::Compress | Tool::Audio => {
                let parts = cut.parts().map_err(named)?;
                parts.into_iter().map(|part| Task { trim: Some(part), ..whole.clone() }).collect()
            }
            Tool::Images | Tool::Download => Vec::new(),
        };
        if parts.is_empty() {
            return Ok(whole);
        }
        let mut first = parts.remove(0);
        first.joined = parts;
        Ok(first)
    }

    /// What the open tool does with every file: one task, when they are joined.
    fn work(&self) -> Result<Vec<Task>, String> {
        let mut tasks = self.used().map(|job| self.task(job)).collect::<Result<Vec<_>, _>>()?;
        if self.joins() {
            if self.is_one_loop() {
                tasks[0].canvas = self.settings.cut.canvas.clone();
            }
            let mut rest = tasks.split_off(1);
            for task in &mut rest {
                let parts = std::mem::take(&mut task.joined);
                tasks[0].joined.push(task.clone());
                tasks[0].joined.extend(parts);
            }
        }
        Ok(tasks)
    }

    /// The loop that the editor is about.
    pub fn loop_task(&self) -> Result<Task, String> {
        if self.joins() {
            return Ok(self.work()?.remove(0));
        }
        let job = self.selected_job().filter(|job| self.uses(job));
        self.task(job.ok_or("Select a file that this tool can use.")?)
    }

    /// Everything the open tool is about to do, or what is wrong with it.
    fn tasks(&self) -> Result<Vec<Task>, String> {
        let s = &self.settings;
        let compress = s.tool == Tool::Compress;
        if compress && s.goal != Goal::Quality && !s.cut_only && s.size_mb().is_none() {
            return Err("Enter a valid size in MB.".into());
        }
        let folder = Some(s.outdir.trim()).filter(|f| !f.is_empty()).map(Path::new);
        if let Some(folder) = folder {
            std::fs::create_dir_all(folder).map_err(|e| format!("Can't use that folder: {e}"))?;
        }
        // No output may land on a file that is still to be read, nor on
        // another output of the same run.
        let sources = self.jobs.iter().filter(|j| j.info.is_some());
        let mut claimed: HashSet<_> = sources.map(|j| path_key(&j.path)).collect();
        let mut tasks = self.work()?;
        if !self.joins() && compress && s.cut_only && tasks.iter().all(|t| t.trim.is_none()) {
            return Err("Set a trim range to cut (start and/or end).".into());
        }
        for task in &mut tasks {
            for output in outputs(&task.source(), s, folder) {
                // A folder is never replaced: there can be other things in it.
                let folder = s.tool == Tool::Gif && s.gif_format == GifFormat::Frames;
                let output = free_path(&output, |p| claimed.contains(&path_key(p)) || folder && p.exists());
                claimed.insert(path_key(&output));
                task.outputs.push(output);
            }
        }
        Ok(tasks)
    }

    /// The main button of the open tool.
    pub fn start(&mut self, ctx: &Context) {
        if self.settings.tool == Tool::Download {
            self.download(ctx);
            return;
        }
        if self.batch.is_some() {
            return;
        }
        match self.tasks() {
            Err(problem) => self.say(ctx, problem),
            Ok(tasks) if tasks.is_empty() => {}
            Ok(tasks) => {
                let taken = tasks.iter().flat_map(|t| &t.outputs).filter(|o| o.exists());
                let taken: Vec<_> = taken.map(|o| file_name(o)).collect();
                let free = taken.is_empty();
                let ask = Ask::Replace(tasks, taken);
                match self.config.prefs.taken {
                    Taken::Ask if !free => self.ask = Some(ask),
                    Taken::Keep => self.answered(ctx, ask, Answer::KeepBoth),
                    Taken::Ask | Taken::Replace => self.answered(ctx, ask, Answer::Yes),
                }
            }
        }
    }

    fn run(&mut self, tasks: Vec<Task>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut ids = Vec::new();
        for task in &tasks {
            for id in std::iter::once(task.id).chain(task.joined.iter().map(|part| part.id)) {
                if !ids.contains(&id) && let Some(job) = self.job_mut(id) {
                    job.status = Status::Waiting;
                    job.outputs = task.outputs.clone();
                    ids.push(id);
                }
            }
        }
        // What is finished is still right after it.
        self.looping = self.looping.take().filter(LoopView::is_current);
        if !self.stage.is_current() {
            self.stage = Stage::default();
        }
        self.batch = Some(Batch {
            cancel: cancel.clone(),
            started: Instant::now(),
            joined: ids.len() > tasks.len(),
            ids,
            finished: 0,
            at: HashMap::new(),
            speed: None,
        });
        let thread = work::run_batch(self.mail.clone(), tasks, self.settings.clone(), cancel);
        self.keep(thread);
    }

    /// Make a file of what is in the audio editor. Never over another one.
    pub fn export_mix(&mut self, ctx: &Context) {
        let Some((recipe, file)) = self.mix_to_export().filter(|_| self.batch.is_none()) else { return };
        let folder = file.parent().unwrap_or(Path::new("."));
        if let Err(e) = std::fs::create_dir_all(folder) {
            self.say(ctx, format!("Can't use that folder: {e}"));
            return;
        }
        let file = free_path(&file, |path| path.exists());
        // One that no file in the queue has, or ever gets.
        let (id, cancel) = (self.next_id, Arc::new(AtomicBool::new(false)));
        self.next_id += 1;
        self.batch = Some(Batch {
            cancel: cancel.clone(),
            started: Instant::now(),
            joined: true,
            ids: vec![id],
            finished: 0,
            at: HashMap::new(),
            speed: None,
        });
        let thread = work::run_export(self.mail.clone(), id, recipe, self.settings.clone(), file, cancel);
        self.keep(thread);
    }

    fn exported(&mut self, ctx: &Context, file: PathBuf, result: Result<Done, Failure>) {
        self.batch = None;
        ctx.send_viewport_cmd(ViewportCommand::Title("Laxy's Toolbox".into()));
        self.tell_desktop(Tell::Progress(None));
        let text = match result {
            Ok(done) => {
                self.celebrate(Some(&file));
                format!("Saved {} ({}).", file_name(&file), human_size(done.size))
            }
            Err(Failure::Cancelled) => "Cancelled.".into(),
            Err(Failure::Failed(log)) => format!("The export failed: {}", explain(&log)),
        };
        self.finished(ctx, &text);
        self.say(ctx, text);
    }

    /// A sound and the folder, for who wants that.
    fn celebrate(&self, file: Option<&PathBuf>) {
        if self.config.prefs.sound {
            self.tell_desktop(Tell::Sound);
        }
        if let Some(file) = file.filter(|_| self.config.prefs.reveal) {
            work::open(&self.mail, file, true);
        }
    }

    pub fn cancel(&mut self) {
        if let Some(batch) = &self.batch {
            batch.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn keep(&mut self, thread: JoinHandle<()>) {
        self.threads.retain(|t| !t.is_finished());
        self.threads.push(thread);
    }

    /// A folder that is gone when the app closes.
    pub fn sample_folder(&mut self) -> Option<PathBuf> {
        if self.samples.is_none() {
            self.samples = Scratch::new(&std::env::temp_dir()).ok();
        }
        self.samples.as_ref().map(|folder| folder.0.clone())
    }

    /// A new name in that folder.
    pub fn sample_file(&mut self, ext: &str) -> Option<PathBuf> {
        self.next_id += 1;
        Some(self.sample_folder()?.join(format!("sample_{}.{ext}", self.next_id)))
    }

    fn sample(&mut self, ctx: &Context) {
        if self.sample.is_some() || self.batch.is_some() {
            self.say(ctx, "Finish or cancel what is running first.");
            return;
        }
        let Some(file) = self.sample_file("mp4") else { return };
        let Some(job) = self.selected_job().filter(|j| self.uses(j)) else { return };
        match self.task(job) {
            Err(problem) => self.say(ctx, problem),
            Ok(mut task) => {
                task.outputs = vec![file];
                let cancel = Arc::new(AtomicBool::new(false));
                self.sample = Some(cancel.clone());
                self.say(ctx, "Encoding a 5 second sample…");
                let thread = work::run_sample(self.mail.clone(), task, &self.settings, cancel);
                self.keep(thread);
            }
        }
    }

    fn download(&mut self, ctx: &Context) {
        let url = self.url.trim().to_owned();
        if !is_link(&url) {
            self.say(ctx, "That doesn't look like a link.");
            return;
        }
        self.url.clear();
        let s = &self.settings;
        let request = Request {
            folder: match s.outdir.trim() {
                "" => downloads_dir(),
                folder => folder.into(),
            },
            max_height: s.dl_resolution.height(),
            audio_only: s.dl_audio,
            cookies: s.dl_cookies.browser(),
            playlist: s.dl_playlist,
            url: url.clone(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let link = Link { cancel: cancel.clone(), height: request.max_height, parked: true };
        let kind = if s.dl_audio { Kind::Audio } else { Kind::Video };
        let job = self.new_job(PathBuf::new(), url, kind, Status::Running(0.0));
        job.link = Some(link);
        let id = job.id;
        let thread = work::run_download(self.mail.clone(), id, request, cancel);
        self.keep(thread);
    }

    // ---- What the threads say ----

    pub fn receive(&mut self, ctx: &Context) {
        while let Ok(msg) = self.inbox.try_recv() {
            self.handle(ctx, msg);
        }
    }

    fn handle(&mut self, ctx: &Context, msg: Msg) {
        match msg {
            Msg::Say(text) => self.say(ctx, text),
            Msg::Probed(id, result) => self.probed(ctx, id, result),
            Msg::Thumb(id, image) => {
                let texture = ctx.load_texture("thumb", image, TextureOptions::LINEAR);
                if let Some(job) = self.job_mut(id) {
                    job.thumb = Some(texture);
                }
            }
            Msg::Handed(files) => {
                self.view = View::Tool;
                self.add(ctx, files);
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Msg::Backdrop(run, movie, about) => self.backdrop_ready(run, movie, about),
            Msg::Loop(run, result) => self.loop_ready(run, result),
            Msg::Compared(run, result) => self.compared(ctx, run, result),
            Msg::Wave(path, track, image) => self.wave_ready(ctx, (path, track), image),
            Msg::Art(layer, art) => self.art_ready(ctx, layer, art),
            Msg::Fonts(fonts) => self.fonts = fonts,
            Msg::Recordings(found) => self.mixer.add(found),
            Msg::Exported(file, result) => self.exported(ctx, file, result),
            Msg::Progress(id, at, speed) => {
                for id in self.one_file(id) {
                    if let Some(job) = self.job_mut(id) {
                        job.status = Status::Running(at);
                    }
                }
                if let Some(batch) = self.batch.as_mut().filter(|b| b.ids.contains(&id)) {
                    batch.at.insert(id, at);
                    batch.speed = speed;
                    let overall = batch.overall();
                    let title = format!("{:.0}% · Laxy's Toolbox", overall * 100.0);
                    ctx.send_viewport_cmd(ViewportCommand::Title(title));
                    self.tell_desktop(Tell::Progress(Some(overall)));
                }
            }
            Msg::Finished(id, result) => {
                if let Some(batch) = &mut self.batch {
                    batch.finished += 1;
                    batch.at.remove(&id);
                }
                let ids = self.one_file(id);
                let sources = ids.iter().filter_map(|id| self.job(*id)?.info.as_ref()?.size);
                let from = sources.sum();
                let status = match result {
                    Ok(done) => Status::Done { size: done.size, over_limit: done.over_limit, from },
                    Err(Failure::Cancelled) => Status::Ready,
                    Err(Failure::Failed(log)) => Status::Failed(explain(&log)),
                };
                for other in ids {
                    let done = other != id && matches!(status, Status::Done { .. });
                    if let Some(job) = self.job_mut(other) {
                        job.status = if done { Status::Joined } else { status.clone() };
                    }
                }
            }
            Msg::BatchOver => self.batch_over(ctx),
            Msg::Item(id, item, total) => {
                if let Some(job) = self.job_mut(id) {
                    job.name = format!("Playlist, video {item} of {total}");
                }
            }
            Msg::Downloaded(id, result) => self.downloaded(ctx, id, result),
            Msg::Sample(result) => {
                self.sample = None;
                match result {
                    Ok(file) => {
                        self.say(ctx, "Opening the sample in your player.");
                        work::open(&self.mail, &file, false);
                    }
                    Err(Failure::Cancelled) => {}
                    Err(Failure::Failed(log)) => {
                        self.say(ctx, format!("The sample failed: {}", explain(&log)));
                    }
                }
            }
            Msg::Picked(what, paths) => self.picked(ctx, what, paths),
            Msg::Gpu(gpu) => {
                let s = &mut self.settings;
                if s.hardware == gpu.hardware && !gpu.codecs.contains(&s.codec) {
                    s.hardware = Hardware::Cpu;
                }
                self.gpus_pending = gpu.hardware != Hardware::Qsv;
                self.gpus.push(gpu);
            }
            Msg::Update(update) => self.update = Some(update),
            Msg::Updating(at) => self.updating = Some(at),
            Msg::Updated(Ok(())) => match update::restart() {
                Ok(()) => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Err(_) => self.say(ctx, "Updated. Start the app again to use the new version."),
            },
            Msg::Updated(Err(problem)) => {
                self.updating = None;
                self.say(ctx, format!("The update failed: {problem}"));
                if let Some(update) = &self.update {
                    work::open(&self.mail, Path::new(&update.page), false);
                }
            }
        }
    }

    /// Every row that ends up in the same file as this one.
    fn one_file(&self, id: JobId) -> Vec<JobId> {
        match &self.batch {
            Some(batch) if batch.joined && batch.ids.contains(&id) => batch.ids.clone(),
            _ => vec![id],
        }
    }

    fn probed(&mut self, ctx: &Context, id: JobId, result: Result<Info, String>) {
        let tuned = self.tuned;
        let Some(job) = self.job_mut(id) else { return };
        let info = match result {
            Err(problem) => {
                job.status = Status::Failed(problem);
                return;
            }
            Ok(info) => info,
        };
        (job.status, job.info) = (Status::Ready, Some(info.clone()));
        if info.is_loop() && info.duration > 0.0 && job.cut == Cut::default() {
            // Somebody who opens a GIF wants all of it.
            job.cut.gif_len = format!("{:.2}", info.duration);
        }
        let cap = job.link.as_ref().map(|link| link.height.unwrap_or(u32::MAX));
        if job.kind == Kind::Video && cap.is_some_and(|cap| cap >= 1080 && info.height < 720) {
            let name = job.name.clone();
            self.say(ctx, format!(
                "The site only gave {}p for “{name}”. Picking a browser under Cookies often helps.",
                info.height
            ));
        } else if job.kind == Kind::Video && cap.is_none() && !tuned {
            // Start from what suits the first video, once: later files must
            // not undo what was picked by hand.
            let best = recommend(&info);
            let name = job.name.clone();
            (self.settings.crf, self.settings.audio) = (best.crf, best.audio);
            self.tuned = true;
            self.say(ctx, format!("Quality and audio set to suit “{name}”."));
        }
        self.select_usable();
    }

    fn batch_over(&mut self, ctx: &Context) {
        let Some(batch) = self.batch.take() else { return };
        ctx.send_viewport_cmd(ViewportCommand::Title("Laxy's Toolbox".into()));
        self.tell_desktop(Tell::Progress(None));
        let (mut done, mut failed, mut before, mut after) = (0, 0, 0, 0);
        for job in self.jobs.iter_mut().filter(|j| batch.ids.contains(&j.id)) {
            match job.status {
                Status::Done { size, from, .. } => {
                    done += 1;
                    after += size;
                    before += from;
                }
                Status::Joined => {}
                Status::Failed(_) => failed += 1,
                _ => job.status = Status::Ready,
            }
        }
        let files = if done == 1 { "1 file".to_owned() } else { format!("{done} files") };
        let failures = if failed > 0 { format!(", {failed} failed") } else { String::new() };
        if batch.cancel.load(Ordering::Relaxed) {
            self.say(ctx, format!("Cancelled. {files} finished{failures}."));
            return;
        }
        let saved = before.saturating_sub(after);
        let saved = if saved > 0 {
            format!("  Saved {} ({:.0}%).", human_size(saved), saved as f64 / before as f64 * 100.0)
        } else {
            String::new()
        };
        let text = format!("Done: {files}{failures}.{saved}");
        self.finished(ctx, &text);
        self.say(ctx, text);
        let first = self.jobs.iter().find(|j| batch.ids.contains(&j.id) && matches!(j.status, Status::Done { .. }));
        self.celebrate(first.and_then(|job| job.outputs.first()));
    }

    fn downloaded(&mut self, ctx: &Context, id: JobId, result: Result<Vec<PathBuf>, Failure>) {
        let Some(at) = self.jobs.iter().position(|j| j.id == id) else { return };
        let files = match result {
            Ok(files) => files,
            Err(Failure::Cancelled) => {
                self.jobs.remove(at);
                return;
            }
            Err(Failure::Failed(log)) => {
                self.jobs[at].status = Status::Failed(explain(&log));
                return;
            }
        };
        // The first file takes over the row of the link, the rest follow.
        let height = self.jobs[at].link.as_ref().and_then(|link| link.height);
        for (i, path) in files.into_iter().enumerate() {
            let kind = Kind::of(&path).unwrap_or(Kind::Video);
            let id = if i == 0 {
                let job = &mut self.jobs[at];
                (job.name, job.kind, job.status) = (file_name(&path), kind, Status::Reading);
                job.path = path.clone();
                job.id
            } else {
                let job = self.new_job(path.clone(), file_name(&path), kind, Status::Reading);
                job.link = Some(Link { cancel: Arc::default(), height, parked: true });
                job.id
            };
            self.prober.add(id, path);
        }
        // A list of links is only done when the last one is.
        if !self.jobs.iter().any(|j| matches!(j.status, Status::Running(_))) {
            self.finished(ctx, "The download is finished.");
        }
    }

    // ---- Files, dialogs and the clipboard ----

    pub fn pick(&mut self, what: Pick) {
        if !std::mem::replace(&mut self.picking, true) {
            let name = match what {
                Pick::Frame(id, at) => self.job(id).map(|job| {
                    let stem = job.path.file_stem().unwrap_or_default().to_string_lossy();
                    format!("{stem}_{at:.1}s.png")
                }),
                _ => None,
            };
            work::pick(self.mail.clone(), what, name.unwrap_or_default());
        }
    }

    fn picked(&mut self, ctx: &Context, what: Pick, paths: Vec<PathBuf>) {
        self.picking = false;
        let Some(first) = paths.first().cloned() else { return };
        match what {
            Pick::Files | Pick::Folder => self.add(ctx, paths),
            Pick::Picture => self.add_pictures(paths),
            Pick::SaveTo => self.settings.outdir = first.to_string_lossy().into_owned(),
            Pick::Subtitles => {
                self.settings.subtitles = laxy_core::settings::Subtitles::File(first);
            }
            Pick::Lut => {
                let grade = match self.settings.tool {
                    Tool::Images => &mut self.settings.img_grade,
                    _ => &mut self.settings.gif_style.grade,
                };
                grade.lut = Some(first);
            }
            Pick::Frame(id, at) => {
                let Some(job) = self.job(id) else { return };
                let tiles = job.info.as_ref().and_then(|i| i.tile_group);
                let to = if first.extension().is_some() { first } else { first.with_extension("png") };
                work::save_frame(self.mail.clone(), job.path.clone(), tiles, at, to);
            }
        }
    }

    pub fn copy(&mut self, ctx: &Context, files: &[PathBuf]) {
        let copied = self.clipboard.as_mut().is_some_and(|c| c.set().file_list(files).is_ok());
        self.say(ctx, match (copied, files.len()) {
            (false, _) => "Could not reach the clipboard.",
            (true, 1) => "Copied the file. Paste it anywhere.",
            (true, _) => "Copied the files. Paste them anywhere.",
        });
    }

    /// Files go into the queue, a link goes to the downloader.
    fn paste(&mut self, ctx: &Context) {
        let editing = self.is_editing();
        let Some(clipboard) = &mut self.clipboard else { return };
        if let Ok(files) = clipboard.get().file_list()
            && !files.is_empty()
        {
            let files = expand(files);
            if self.takes_pictures(&files) { self.add_pictures(files) } else { self.add(ctx, files) }
        } else if editing && let Ok(image) = clipboard.get_image() {
            // Copied in a browser, for example.
            let Some(file) = self.sample_file("png") else { return };
            let (w, h) = (image.width as u32, image.height as u32);
            if image::save_buffer(&file, &image.bytes, w, h, image::ColorType::Rgba8).is_ok() {
                self.add_pictures([file]);
            }
        } else if let Ok(text) = clipboard.get_text()
            && is_link(&text)
        {
            self.url = text.trim().into();
            self.open_tool(Tool::Download);
        }
    }

    pub fn open_tool(&mut self, tool: Tool) {
        let other = std::mem::replace(&mut self.settings.tool, tool) != tool;
        self.view = View::Tool;
        self.crop = None;
        if other {
            self.looping = None;
        }
        self.stage = Stage::default();
        // A link that was just copied is most likely what this is for.
        if tool == Tool::Download
            && self.url.is_empty()
            && let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok())
            && is_link(&text)
        {
            self.url = text.trim().into();
        }
        self.select_usable();
    }

    /// Whether these go on the GIF or the video that is being edited, and not in
    /// the queue: photos do, as long as the GIF isn't made of photos itself. In the
    /// image tool they are more pictures to convert.
    pub fn takes_pictures(&self, files: &[PathBuf]) -> bool {
        let photo = |path: &PathBuf| Kind::of(path) == Some(Kind::Image);
        let moving = matches!(self.settings.tool, Tool::Gif | Tool::Compress) && self.view == View::Tool;
        moving && self.is_editing() && !self.has_photos() && files.iter().all(photo)
    }

    pub fn input(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        let dropped: Vec<PathBuf> =
            ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if !dropped.is_empty() {
            if self.takes_pictures(&dropped) {
                self.add_pictures(dropped);
            } else {
                self.view = View::Tool;
                self.add(ctx, dropped);
            }
        }
        if std::mem::take(&mut self.paste) {
            self.paste(ctx);
        }
        if ui.input(|i| i.viewport().close_requested()) && (self.batch.is_some() || !self.mixer.is_empty()) && !self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask = Some(Ask::Quit);
        }
        let asks = self.ask.is_some() || self.crop.is_some() || Popup::is_any_open(ctx);
        if !asks && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick(Pick::Files);
        }
        if !asks && self.view == View::Settings && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.view = View::Tool;
        }
        // Keys belong to whatever has the focus: a slider moves with the
        // arrows too. Only a row of the queue leaves them to the queue.
        let free = ctx.memory(|m| m.focused())
            .is_none_or(|focus| self.jobs.iter().any(|j| row_id(j.id) == focus));
        // With a layer selected they are about that.
        let elsewhere = asks || self.is_mixing() || self.is_editing() && self.layer.is_some();
        if !free || self.view != View::Tool || elsewhere {
            return;
        }
        let (enter, delete, up, down, alt) = ui.input(|i| {
            let [enter, delete, up, down] =
                [Key::Enter, Key::Delete, Key::ArrowUp, Key::ArrowDown].map(|key| i.key_pressed(key));
            (enter, delete, up, down, i.modifiers.alt)
        });
        if enter && self.settings.tool != Tool::Download {
            self.start(ctx);
        }
        let Some(at) = self.jobs.iter().position(|j| Some(j.id) == self.selected) else { return };
        if delete {
            self.remove(self.jobs[at].id);
        } else if up || down {
            let to = if up { at.saturating_sub(1) } else { (at + 1).min(self.jobs.len() - 1) };
            if alt {
                self.jobs.swap(at, to);
                self.seen = None;
            } else {
                self.selected = Some(self.jobs[to].id);
            }
        }
    }

    // ---- Questions, actions and presets ----

    pub fn answered(&mut self, ctx: &Context, ask: Ask, answer: Answer) {
        match (ask, answer) {
            (_, Answer::No) => {}
            (Ask::Replace(tasks, _), Answer::Yes) => self.run(tasks),
            (Ask::Replace(mut tasks, _), Answer::KeepBoth) => {
                let mut claimed: HashSet<_> =
                    tasks.iter().flat_map(|t| &t.outputs).map(|o| path_key(o)).collect();
                for output in tasks.iter_mut().flat_map(|t| &mut t.outputs).filter(|o| o.exists()) {
                    *output = free_path(output, |p| p.exists() || claimed.contains(&path_key(p)));
                    claimed.insert(path_key(output));
                }
                self.run(tasks);
            }
            (Ask::Quit, _) => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            (Ask::Reset, _) => {
                if self.config.prefs.right_click {
                    self.set_right_click(false);
                }
                self.config.reset();
                self.settings = Settings { tool: self.settings.tool, ..Default::default() };
                (self.same_cut, self.tuned) = (false, false);
                self.dress(ctx);
                self.save();
                self.say(ctx, "Everything is back to how it was. Your presets are still there.");
            }
            (Ask::Update, _) => {
                let Some(update) = self.update.clone() else { return };
                if update::can_install() {
                    self.updating = Some(0.0);
                    let thread = work::install_update(self.mail.clone(), update, Arc::default());
                    self.keep(thread);
                } else {
                    work::open(&self.mail, Path::new(&update.page), false);
                }
            }
        }
    }

    pub fn act(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Start => self.start(ctx),
            Action::Sample => self.sample(ctx),
            Action::AddText => self.add_layer(What::Text(Words { text: "your text".into(), ..Default::default() })),
            Action::AddPicture => self.pick(Pick::Picture),
            Action::AddCover => self.add_layer(What::Cover {
                how: Cover::Blur, width: 0.25, height: 0.25, strength: 0.4, color: [0; 3],
            }),
            Action::PickColor => {
                self.config.prefs.preview = true;
                let view = self.looping.get_or_insert_default();
                (view.picking, view.paused) = (true, true);
            }
            Action::PickSubtitles => self.pick(Pick::Subtitles),
            Action::PickLut => self.pick(Pick::Lut),
            Action::SaveFrame(at) => {
                if let Some(id) = self.selected {
                    self.pick(Pick::Frame(id, at));
                }
            }
            Action::Crop => {
                if let Some(id) = self.selected {
                    self.edit_crop(id);
                }
            }
            Action::ClearCrop => {
                if let Some(job) = self.selected.and_then(|id| self.job_mut(id)) {
                    job.crop = None;
                }
            }
        }
    }

    pub fn edit_crop(&mut self, id: JobId) {
        let Some(job) = self.job(id) else { return };
        let Some(info) = &job.info else { return };
        let size = vec2(info.width as f32, info.height as f32);
        let drawn = job.crop.map(|c| {
            let min = pos2(c.x as f32 / size.x, c.y as f32 / size.y);
            Rect::from_min_size(min, vec2(c.w as f32, c.h as f32) / size)
        });
        let turn = job.crop.map_or(0.0, |c| c.turn);
        self.selected = Some(id);
        self.crop = Some(CropEdit { job: id, drawn, turn, area: Rect::ZERO, grip: [false; 4] });
    }

    /// Close the crop editor, and keep what was drawn or not.
    pub fn finish_crop(&mut self, keep: bool) {
        let Some(edit) = self.crop.take().filter(|_| keep) else { return };
        if let Some(job) = self.job_mut(edit.job)
            && let Some(info) = &job.info
        {
            job.crop = Some(CropBox { turn: edit.turn, ..crop_box(edit.area, info.width, info.height) });
        }
    }

    pub fn load_preset(&mut self, ctx: &Context, name: &str, preset: &Map<String, Value>) {
        self.settings.patch(preset);
        if preset.contains_key("trim_start") {
            // It was saved with a trim of its own, so that is for every file.
            self.same_cut = self.settings.cut != Cut::default();
        }
        self.tuned = true;
        self.select_usable();
        self.say(ctx, format!("Preset: {name}."));
    }

    /// Everything as it is now, under the typed name.
    pub fn save_preset(&mut self, ctx: &Context) {
        let name = self.preset_name.trim().to_owned();
        let mut now = self.settings.clone();
        now.cut = match self.selected_job() {
            Some(job) => self.cut_of(job).clone(),
            None => now.cut,
        };
        if let Some(canvas) = self.canvas() {
            *now.cut.on_mut(now.tool) = canvas.clone();
        }
        let mut preset = now.to_map();
        // Where files go and what is unfolded isn't part of a recipe.
        preset.remove("outdir");
        preset.remove("advanced");
        self.config.presets.insert(name.clone(), preset.into());
        self.preset_name.clear();
        self.save();
        self.say(ctx, format!("Saved the preset “{name}”."));
    }

    /// The color and the text size that were picked.
    pub fn dress(&self, ctx: &Context) {
        theme::apply(ctx, self.config.prefs.hue);
        ctx.set_zoom_factor(self.config.prefs.text_size.factor());
    }

    /// Keep the preferences and the presets for next time.
    pub fn save(&self) {
        if let Some(Err(e)) = self.config_file.as_ref().map(|file| self.config.save(file)) {
            eprintln!("could not save the preferences: {e}");
        }
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// By file, not by place, so a drag survives the row changing places.
pub fn row_id(id: JobId) -> Id {
    Id::NULL.with(("job", id))
}

/// In whole even pixels, which every video format can store.
pub fn crop_box(area: Rect, width: u32, height: u32) -> CropBox {
    let side = |from: f32, to: f32, all: u32| {
        let px = |at: f32| (at.clamp(0.0, 1.0) * all as f32).round() as u32;
        let (from, to) = (px(from.min(to)) & !1, px(from.max(to)));
        let from = from.min(all.saturating_sub(16) & !1);
        (from, (to.saturating_sub(from) & !1).max(16.min(all & !1)))
    };
    let (x, w) = side(area.left(), area.right(), width);
    let (y, h) = side(area.top(), area.bottom(), height);
    CropBox { w, h, x, y, turn: 0.0 }
}

/// How far a box reaches on a picture of this size that is turned under it: 1
/// is up to its edge.
fn reach(area: Rect, size: Vec2, turn: f64) -> f32 {
    let back = emath::Rot2::from_angle(-turn.to_radians() as f32);
    // The box ends up in whole pixels, which can be a little further out.
    let half = size / 2.0 - vec2(2.0, 2.0);
    let corners = [area.left_top(), area.right_top(), area.left_bottom(), area.right_bottom()];
    corners.map(|at| ((back * ((at - pos2(0.5, 0.5)) * size)).abs() / half).max_elem()).into_iter().fold(0.0, f32::max)
}

/// The same box, made smaller until all of it is on the turned picture.
pub fn on_picture(area: Rect, size: Vec2, turn: f64) -> Rect {
    let part = if turn == 0.0 { 1.0 } else { (1.0 / reach(area, size, turn)).min(1.0) };
    let middle = pos2(0.5, 0.5);
    Rect::from_min_max(middle + (area.min - middle) * part, middle + (area.max - middle) * part)
}

/// As far from `old` to `new` as stays on it. Sideways and up are apart, so a
/// box slides along an edge.
pub fn dragged(old: Rect, new: Rect, size: Vec2, turn: f64) -> Rect {
    let fits = |area: Rect| turn == 0.0 || reach(area, size, turn) <= 1.0;
    let mut area = old;
    for axis in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
        let goal = Rect::from_min_max(area.min + (new.min - area.min) * axis, area.max + (new.max - area.max) * axis);
        let (mut low, mut high) = (0.0, 1.0);
        if fits(goal) {
            low = 1.0;
        } else {
            for _ in 0..14 {
                let half = (low + high) / 2.0;
                if fits(area.lerp_towards(&goal, half)) { low = half } else { high = half }
            }
        }
        area = area.lerp_towards(&goal, low);
    }
    area
}

/// Whether all of a window in the middle of the screen can be seen. On most
/// laptops the start button would be behind the taskbar.
fn fits(window: Vec2, screen: Vec2) -> bool {
    // Its title bar and the taskbar, and as much above it.
    const AROUND: Vec2 = vec2(0.0, 130.0);
    (screen - window - AROUND).min_elem() >= 0.0
}

impl App {
    /// The last thing that happens: keep the preferences, end everything.
    fn close(&mut self) {
        self.save();
        let batch = self.batch.iter().map(|b| &b.cancel);
        let links = self.jobs.iter().filter_map(|j| j.link.as_ref()).map(|l| &l.cancel);
        let looping = self.looping.iter().filter_map(LoopView::cancel).chain(self.stage.cancel());
        for cancel in batch.chain(links).chain(&self.sample).chain(looping) {
            cancel.store(true, Ordering::Relaxed);
        }
        stop_everything();
        // Give them a moment to clean up behind them.
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.threads.iter().any(|t| !t.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx();
        if ctx.cumulative_frame_nr() == 0
            && let Some(screen) = ctx.input(|i| i.viewport().monitor_size)
            && !fits(ctx.content_rect().size(), screen)
        {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        self.show(ui);
    }

    /// egui drops a paste when the clipboard holds files instead of text, so
    /// it leaves these keys alone (see `main.rs`) and they are sorted out here.
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        let editing = ctx.text_edit_focused();
        for event in &mut raw.events {
            let Event::Key { key, pressed: true, modifiers, .. } = *event else { continue };
            match key {
                Key::C if modifiers.command => *event = Event::Copy,
                Key::X if modifiers.command => *event = Event::Cut,
                Key::V if modifiers.command && !editing => self.paste = true,
                Key::V if modifiers.command => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
                Key::Insert if modifiers.shift && editing => {
                    ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                }
                _ => {}
            }
        }
    }

    #[cfg(not(windows))]
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.close();
    }

    #[cfg(windows)]
    fn on_exit(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_is_too_tall_for_a_laptop_is_noticed() {
        let window = vec2(1240.0, 800.0);
        assert!(fits(window, vec2(1920.0, 1080.0)));
        // The same screen at 125% and 150%, and a small one.
        for screen in [vec2(1536.0, 864.0), vec2(1280.0, 720.0), vec2(1366.0, 768.0)] {
            assert!(!fits(window, screen), "{screen}");
        }
    }

    #[test]
    fn a_box_stays_on_a_turned_picture() {
        let (size, unit) = (vec2(400.0, 300.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        assert_eq!(on_picture(unit, size, 0.0), unit);
        for turn in [-45.0, -3.0, 0.5, 20.0] {
            let area = on_picture(unit, size, turn);
            assert!((reach(area, size, turn) - 1.0).abs() < 0.001 && area.width() == area.height(), "{turn} {area}");
            // Pulled into the corner it stops at the edge, and never jumps back.
            let by = vec2(0.4, 0.4);
            let small = Rect::from_center_size(pos2(0.5, 0.5), vec2(0.2, 0.2));
            let moved = dragged(small, small.translate(by), size, turn);
            assert!(reach(moved, size, turn) <= 1.0 && moved.min.x > small.min.x && moved.min.y >= small.min.y, "{turn} {moved}");
        }
        // A quarter turn of a degree hardly costs anything.
        assert!(on_picture(unit, size, 0.25).width() > 0.98);
    }

    #[test]
    fn a_drawn_crop_is_even_and_inside_the_picture() {
        let area = |a, b, c, d| Rect::from_min_max(pos2(a, b), pos2(c, d));
        let whole = crop_box(area(-1.0, 0.0, 2.0, 1.0), 853, 480);
        assert_eq!((whole.w, whole.h, whole.x, whole.y), (852, 480, 0, 0));
        // Drawn from the bottom right to the top left.
        let turned = crop_box(area(0.75, 0.75, 0.25, 0.25), 1920, 1080);
        assert_eq!((turned.w, turned.h, turned.x, turned.y), (960, 540, 480, 270));
        let speck = crop_box(area(1.0, 1.0, 1.0, 1.0), 641, 481);
        assert!(speck.w >= 16 && speck.x + speck.w <= 641 && speck.y + speck.h <= 481);
    }
}
