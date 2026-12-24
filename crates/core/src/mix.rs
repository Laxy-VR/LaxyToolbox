//! What the audio editor works on: tracks with clips on them, and the ffmpeg
//! graph that makes one sound of it.

use crate::effects::{Effect, loudness};
use crate::media::probe;
use crate::plan::{Args, MONO_TO_STEREO, Plan, encoded, ending};
use crate::run::{Failure, pour};
use crate::settings::Settings;
use crate::tools::{self, Scratch};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::ChildStdout;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

/// Samples in a second of everything the editor makes.
pub const RATE: u32 = 48_000;
/// How often a second the loudness of a recording is measured.
const PEAKS: f64 = 200.0;
/// The shortest a clip can get, in seconds.
pub const LEAST: f64 = 0.1;
const STEREO: &str = "aformat=sample_fmts=fltp:channel_layouts=stereo";

/// One sound out of a file. Clips use parts of it.
#[derive(Debug)]
pub struct Recording {
    pub path: PathBuf,
    /// Which one, when the file has more than one.
    pub track: u32,
    pub name: String,
    pub seconds: f64,
    mono: bool,
    /// How loud it is, once it has been listened to.
    peaks: OnceLock<Vec<f32>>,
}

impl PartialEq for Recording {
    fn eq(&self, other: &Self) -> bool {
        self.track == other.track && self.path == other.path
    }
}

impl Recording {
    /// Every sound that is in a file.
    pub fn all(path: &Path) -> Result<Vec<Arc<Self>>, String> {
        let info = probe(path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let recording = |(track, channels): (usize, &u32)| {
            let mut name = name.clone().into_owned();
            if info.audio_tracks > 1 {
                let own = info.audio_names.get(track).filter(|own| !own.is_empty());
                name += &own.map_or(format!(" ({})", track + 1), |own| format!(" ({own})"));
            }
            let (path, track) = (path.to_owned(), track as u32);
            Arc::new(Self { path, track, name, seconds: info.duration, mono: *channels == 1, peaks: OnceLock::new() })
        };
        let all: Vec<_> = info.audio_channels.iter().enumerate().map(recording).collect();
        match all.is_empty() || info.duration <= LEAST {
            true => Err("There is no sound in this file.".into()),
            false => Ok(all),
        }
    }

    /// Go through all of it to find out how loud it is.
    pub fn listen(self: &Arc<Self>) -> Result<(), Failure> {
        const SLOW: usize = 8000;
        let channels = if self.mono { 1 } else { 2 };
        let mut cmd = tools::command(tools::path("ffmpeg"));
        cmd.args(["-v", "error", "-i"]).arg(&self.path);
        cmd.args(["-map", &format!("0:a:{}", self.track), "-ac", &channels.to_string()]);
        cmd.args(["-af", &format!("aresample={SLOW}:async=1:first_pts=0"), "-f", "s16le", "-"]);
        let this = self.clone();
        pour(cmd, &AtomicBool::new(false), move |out| {
            let (mut out, mut peaks) = (BufReader::new(out), Vec::new());
            let mut part = vec![0; SLOW / PEAKS as usize * channels * 2];
            while out.read_exact(&mut part).is_ok() {
                let loud = part.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b).unsigned_abs());
                peaks.push(f32::from(loud.max().unwrap_or(0)) / 32768.0);
            }
            let _ = this.peaks.set(peaks);
        })
    }

    /// The loudest between two moments, 1 being the most that fits.
    pub fn peak(&self, from: f64, to: f64) -> f64 {
        let peaks = self.peaks.get().map_or(&[][..], Vec::as_slice);
        loudest(peaks, from * PEAKS, to * PEAKS)
    }
}

/// The highest of a part of these, and at least one of them.
pub fn loudest(peaks: &[f32], from: f64, to: f64) -> f64 {
    let first = (from.max(0.0) as usize).min(peaks.len());
    let last = (to.max(0.0) as usize).clamp(first, peaks.len());
    let part = &peaks[first..(last.max(first + 1)).min(peaks.len())];
    f64::from(part.iter().copied().fold(0.0, f32::max))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: u32,
    pub recording: Arc<Recording>,
    /// Where it starts on the timeline.
    pub start: f64,
    /// The part of the recording that is used.
    pub from: f64,
    pub to: f64,
    pub speed: f64,
    /// The pitch goes up and down with the speed, like a record.
    pub record: bool,
    pub gain: f64,
    pub fade_in: f64,
    pub fade_out: f64,
}

impl Clip {
    pub fn new(id: u32, recording: Arc<Recording>, start: f64) -> Self {
        let to = recording.seconds;
        Self { id, recording, start, from: 0.0, to, speed: 1.0, record: false, gain: 0.0, fade_in: 0.0, fade_out: 0.0 }
    }

    pub fn seconds(&self) -> f64 {
        (self.to - self.from) / self.speed
    }

    pub fn end(&self) -> f64 {
        self.start + self.seconds()
    }

    /// Whether it can be cut in two there.
    pub fn has(&self, at: f64) -> bool {
        at > self.start + LEAST / 2.0 && at < self.end() - LEAST / 2.0
    }

    /// Move one end to this moment, as far as the recording goes.
    pub fn trim(&mut self, end: bool, at: f64) {
        let wanted = self.from + (at - self.start) * self.speed;
        let least = LEAST * self.speed;
        if end {
            self.to = wanted.clamp(self.from + least, self.recording.seconds.max(self.from + least));
        } else {
            // Not before the start of the timeline either.
            let first = (self.from - self.start * self.speed).max(0.0);
            let from = wanted.clamp(first, (self.to - least).max(first));
            self.start += (from - self.from) / self.speed;
            self.from = from;
        }
        self.keep_fades();
    }

    pub fn keep_fades(&mut self) {
        self.fade_in = self.fade_in.min(self.seconds());
        self.fade_out = self.fade_out.min(self.seconds() - self.fade_in);
    }

    /// How loud it is between two moments on the timeline.
    pub fn level(&self, (fade_in, fade_out): (f64, f64), at: f64, until: f64) -> f64 {
        let part = |seconds: f64, fade: f64| if fade > 0.0 { (seconds / fade).clamp(0.0, 1.0) } else { 1.0 };
        // The same curve as in the graph.
        let curve = |part: f64| (part * std::f64::consts::FRAC_PI_2).sin();
        let fade = curve(part(at - self.start, fade_in)) * curve(part(self.end() - at, fade_out));
        let there = |at: f64| self.from + (at - self.start) * self.speed;
        self.recording.peak(there(at), there(until)) * fade * loudness(self.gain)
    }

    /// The input it reads from, and its part of the graph: `length` samples.
    fn part(&self, n: usize, length: u64, (fade_in, fade_out): (f64, f64)) -> ((f64, f64), String) {
        // From a whole second on and then counted in samples, so two halves of
        // a recording fit together without a click.
        let from = self.from.floor();
        let first = samples(self.from - from);
        let last = first + samples(self.to - self.from);
        let input = (from, (self.to - from).ceil() + 1.0);
        let stereo = if self.recording.mono { MONO_TO_STEREO } else { STEREO };
        let speed = match self.record {
            _ if self.speed == 1.0 => String::new(),
            true => format!("asetrate={},aresample={RATE},", (f64::from(RATE) * self.speed).round()),
            false => format!("atempo={},", self.speed),
        };
        let mut part = format!(
            "[{n}:a:{}]aresample={RATE}:async=1:first_pts=0,{stereo},atrim=start_sample={first}:end_sample={last},\
             asetpts=PTS-STARTPTS,{speed}volume={}dB,{}",
            self.recording.track, self.gain, exactly(length)
        );
        if fade_in > 0.0 {
            part += &format!(",afade=t=in:d={fade_in}:curve=qsin");
        }
        if fade_out > 0.0 {
            part += &format!(",afade=t=out:st={}:d={fade_out}:curve=qsin", (self.seconds() - fade_out).max(0.0));
        }
        (input, part + &format!("[c{n}]"))
    }
}

fn samples(seconds: f64) -> u64 {
    (seconds * f64::from(RATE)).round() as u64
}

/// Silence after it when it is too short, and nothing after it.
fn exactly(length: u64) -> String {
    format!("apad=whole_len={length},atrim=end_sample={length}")
}

/// These inputs together, for the filters that follow it.
fn together(inputs: &[String]) -> String {
    let mix = if inputs.len() > 1 { format!("amix=inputs={}:normalize=0,", inputs.len()) } else { String::new() };
    inputs.concat() + &mix
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: u32,
    pub name: String,
    pub volume: f64,
    /// From -100, only the left ear, to 100.
    pub balance: f64,
    pub mute: bool,
    pub solo: bool,
    pub clips: Vec<Clip>,
    pub effects: Vec<Effect>,
}

impl Track {
    pub fn new(id: u32, name: &str) -> Self {
        Self {
            id, name: name.into(), volume: 0.0, balance: 0.0, mute: false, solo: false, clips: vec![], effects: vec![],
        }
    }

    /// How long a clip takes to come in and go out. Clips that overlap fade
    /// into each other by themselves.
    pub fn fades(&self, clip: &Clip) -> (f64, f64) {
        let (mut fade_in, mut fade_out) = (clip.fade_in, clip.fade_out);
        for other in self.clips.iter().filter(|other| other.id != clip.id) {
            if other.start <= clip.start && other.end() < clip.end() {
                fade_in = fade_in.max(other.end() - clip.start);
            }
            if other.start > clip.start && other.end() >= clip.end() {
                fade_out = fade_out.max(clip.end() - other.start);
            }
        }
        (fade_in, fade_out)
    }

    /// How loud it is around a moment.
    ///
    /// shortcut: without what the effects do, which would need every track
    /// rendered on its own.
    pub fn level(&self, at: f64) -> f64 {
        let inside = self.clips.iter().filter(|clip| at >= clip.start && at < clip.end());
        inside.map(|clip| clip.level(self.fades(clip), at, at + 0.03)).sum::<f64>() * loudness(self.volume)
    }
}

/// How long the effects still sound after the last clip.
fn tail(effects: &[Effect]) -> f64 {
    effects.iter().filter(|effect| effect.on).map(Effect::tail).sum()
}

/// Everything that undo brings back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub tracks: Vec<Track>,
    /// Of all tracks together, before the effects on them.
    pub volume: f64,
    pub effects: Vec<Effect>,
}

impl Project {
    /// Until the last clip and what the effects add to it have died out.
    pub fn seconds(&self) -> f64 {
        let ends = self.tracks.iter().filter_map(|track| {
            let last = track.clips.iter().map(Clip::end).reduce(f64::max)?;
            Some(last + tail(&track.effects))
        });
        ends.reduce(f64::max).map_or(0.0, |end| end + tail(&self.effects))
    }

    pub fn is_heard(&self, track: &Track) -> bool {
        !track.mute && (track.solo || !self.tracks.iter().any(|track| track.solo))
    }

    pub fn clip(&mut self, id: u32) -> Option<&mut Clip> {
        self.tracks.iter_mut().flat_map(|track| &mut track.clips).find(|clip| clip.id == id)
    }

    /// The track that a clip is on.
    pub fn home(&self, id: u32) -> Option<usize> {
        self.tracks.iter().position(|track| track.clips.iter().any(|clip| clip.id == id))
    }

    pub fn remove(&mut self, id: u32) {
        for track in &mut self.tracks {
            track.clips.retain(|clip| clip.id != id);
        }
    }

    /// Cut a clip in two. False when that moment isn't in it.
    pub fn split(&mut self, id: u32, at: f64, new: u32) -> bool {
        let Some(home) = self.home(id) else { return false };
        let clips = &mut self.tracks[home].clips;
        let Some(left) = clips.iter_mut().find(|clip| clip.id == id && clip.has(at)) else { return false };
        let middle = left.from + (at - left.start) * left.speed;
        let mut right = Clip { id: new, start: at, from: middle, fade_in: 0.0, ..left.clone() };
        (left.to, left.fade_out) = (middle, 0.0);
        left.keep_fades();
        right.keep_fades();
        clips.push(right);
        true
    }

    /// Next to its first recording, or in `folder`.
    pub fn output(&self, s: &Settings, folder: Option<&Path>) -> Option<PathBuf> {
        let first = &self.tracks.iter().flat_map(|track| &track.clips).next()?.recording.path;
        let stem = first.file_stem().unwrap_or_default().to_string_lossy();
        let folder = folder.or(first.parent()).unwrap_or(Path::new(""));
        Some(folder.join(format!("{stem}_mix{}", ending(s.aud_format, None))))
    }

    /// How to make it, or None when there is nothing on it.
    ///
    /// shortcut: ffmpeg opens a file again for every clip of it, which gets slow
    /// (and too long for a command on Windows) with more than a hundred.
    pub fn recipe(&self) -> Option<Recipe> {
        let seconds = self.seconds();
        let all = samples(seconds);
        if all == 0 {
            return None;
        }
        let (mut inputs, mut graph, mut tracks) = (Vec::new(), Vec::new(), Vec::new());
        for (t, track) in self.tracks.iter().enumerate() {
            if track.clips.is_empty() || !self.is_heard(track) {
                continue;
            }
            let mut clips: Vec<_> = track.clips.iter().collect();
            clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            // One after another, with silence in between. What overlaps goes in
            // another row.
            let mut rows: Vec<(u64, String, usize)> = Vec::new();
            for clip in clips {
                let n = inputs.len();
                let (start, end) = (samples(clip.start), samples(clip.end()));
                let row = rows.iter().position(|(busy, ..)| *busy <= start).unwrap_or_else(|| {
                    rows.push((0, String::new(), 0));
                    rows.len() - 1
                });
                let (busy, pieces, count) = &mut rows[row];
                if start > *busy {
                    graph.push(format!("anullsrc=r={RATE}:cl=stereo,atrim=end_sample={},{STEREO}[g{n}]", start - *busy));
                    *pieces += &format!("[g{n}]");
                    *count += 1;
                }
                let (input, part) = clip.part(n, end - start, track.fades(clip));
                inputs.push((clip.recording.path.clone(), input));
                graph.push(part);
                *pieces += &format!("[c{n}]");
                (*busy, *count) = (end, *count + 1);
            }
            let mut ready = Vec::new();
            for (r, (_, pieces, count)) in rows.into_iter().enumerate() {
                graph.push(format!("{pieces}concat=n={count}:v=0:a=1[r{t}_{r}]"));
                ready.push(format!("[r{t}_{r}]"));
            }
            // Until the end, or an echo stops where the last clip does.
            graph.push(format!("{}apad=whole_len={all}[t{t}_0]", together(&ready)));
            let last = through(&track.effects, &format!("t{t}"), &mut graph);
            let (left, right) = ((1.0 - track.balance / 100.0).min(1.0), (1.0 + track.balance / 100.0).min(1.0));
            graph.push(format!("[{last}]volume={}dB,pan=stereo|c0={left}*c0|c1={right}*c1[t{t}]", track.volume));
            tracks.push(format!("[t{t}]"));
        }
        if tracks.is_empty() {
            graph.push(format!("anullsrc=r={RATE}:cl=stereo[t]"));
            tracks.push("[t]".into());
        }
        graph.push(format!("{}volume={}dB,apad=whole_len={all}[m_0]", together(&tracks), self.volume));
        let last = through(&self.effects, "m", &mut graph);
        graph.push(format!("[{last}]{}[mix]", exactly(all)));
        Some(Recipe { inputs, graph: graph.join(";\n"), seconds })
    }
}

/// Add these effects after `name`_0. Returns what the last one is called.
fn through(effects: &[Effect], name: &str, graph: &mut Vec<String>) -> String {
    let mut last = format!("{name}_0");
    for (n, effect) in effects.iter().filter(|effect| effect.on).enumerate() {
        let next = format!("{name}_{}", n + 1);
        graph.push(effect.filter(&last, &next, &format!("{next}_")));
        last = next;
    }
    last
}

/// Everything that is heard of a project, as ffmpeg wants it. Two that are the
/// same sound the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// Files, with the start and length of what is needed of them.
    inputs: Vec<(PathBuf, (f64, f64))>,
    graph: String,
    pub seconds: f64,
}

impl Recipe {
    fn args(&self, scratch: &Path) -> Result<Args, String> {
        // In a file: Windows only takes so much on a command line.
        let graph = scratch.join("graph.txt");
        std::fs::write(&graph, &self.graph).map_err(|e| e.to_string())?;
        let args = Args(vec![tools::path("ffmpeg").into(), "-y".into()]);
        let args = self.inputs.iter().fold(args, |args, (path, part)| args.and_input(path, Some(*part)));
        Ok(args.add(["-/filter_complex"]).add([graph]).add(["-map", "[mix]"]))
    }

    /// Hand all of it to `taker`: 16 bit samples, left and right in turn.
    pub fn render(&self, cancel: &AtomicBool, taker: impl FnOnce(ChildStdout) + Send + 'static) -> Result<(), Failure> {
        let scratch = Scratch::new(&std::env::temp_dir()).map_err(|e| e.to_string())?;
        let args = self.args(&scratch.0)?.add(["-nostats", "-f", "s16le", "-"]).0;
        let mut cmd = tools::command(&args[0]);
        cmd.args(&args[1..]);
        pour(cmd, cancel, taker)
    }

    pub(crate) fn plan(&self, s: &Settings, output: &Path, scratch: &Path) -> Result<Plan, String> {
        Ok(Plan::once(vec![encoded(self.args(scratch)?, s).write(output, self.seconds)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(seconds: f64) -> Arc<Recording> {
        let peaks: Vec<_> = (0..(seconds * PEAKS) as u32).map(|n| (n % 97) as f32 / 97.0).collect();
        Arc::new(Recording {
            path: "voice.wav".into(), track: 0, name: "voice.wav".into(), seconds, mono: true, peaks: peaks.into(),
        })
    }

    fn clip(id: u32, start: f64, from: f64, to: f64) -> Clip {
        Clip { from, to, ..Clip::new(id, recording(30.0), start) }
    }

    fn project(clips: Vec<Clip>) -> Project {
        Project { tracks: vec![Track { clips, ..Track::new(1, "voice") }], ..Default::default() }
    }

    #[test]
    fn a_split_changes_nothing_that_is_heard() {
        let mut project = project(vec![Clip { speed: 1.25, fade_out: 1.0, ..clip(1, 5.0, 0.0, 9.8) }]);
        let levels = |project: &Project| -> Vec<_> {
            // Around the cut two of them are measured.
            let moments = (0..480).map(|n| f64::from(n) / 10.0 + 0.003).filter(|at| (at - 9.0).abs() > 0.05);
            moments.map(|at| project.tracks[0].level(at)).collect()
        };
        let before = levels(&project);
        assert!(!project.split(1, 40.0, 2), "it isn't there");
        assert!(project.split(1, 9.0, 2));
        let (left, right) = (project.clip(1).unwrap().clone(), project.clip(2).unwrap().clone());
        assert!((left.end() - right.start).abs() < 1e-9 && (left.to - right.from).abs() < 1e-9);
        for (n, (a, b)) in levels(&project).iter().zip(&before).enumerate() {
            assert!((a - b).abs() < 1e-6, "at {n}: {a} and {b}");
        }
    }

    #[test]
    fn a_trim_stops_where_the_recording_does() {
        let mut long = Clip { fade_out: 3.0, ..clip(1, 5.0, 2.0, 12.0) };
        long.trim(false, 0.0);
        assert_eq!((long.start, long.from), (3.0, 0.0), "2 seconds are left in front of it");
        long.trim(true, 500.0);
        assert_eq!(long.to, 30.0);
        long.trim(true, 0.0);
        assert!((long.seconds() - LEAST).abs() < 1e-9 && long.fade_out <= long.seconds());
        // The start of the timeline is an end too.
        let mut early = clip(1, 1.0, 5.0, 12.0);
        early.trim(false, -9.0);
        assert_eq!((early.start, early.from), (0.0, 4.0));
    }

    #[test]
    fn clips_that_overlap_fade_into_each_other() {
        let project = project(vec![
            Clip { fade_in: 2.0, ..clip(1, 0.0, 0.0, 21.0) },
            Clip { fade_out: 4.0, ..clip(2, 18.0, 0.0, 30.0) },
        ]);
        let track = &project.tracks[0];
        assert_eq!(track.fades(&track.clips[0]), (2.0, 3.0));
        assert_eq!(track.fades(&track.clips[1]), (3.0, 4.0));
    }

    #[test]
    fn a_name_is_no_reason_to_make_it_again() {
        let mut project = project(vec![clip(1, 0.0, 0.0, 9.0)]);
        project.tracks.push(Track { mute: true, clips: vec![clip(2, 0.0, 0.0, 3.0)], ..Track::new(2, "music") });
        let before = project.recipe();
        project.tracks[0].name = "me".into();
        project.tracks[1].volume = 5.0;
        assert_eq!(project.recipe(), before, "nor what is muted");
        project.tracks[0].volume = -3.0;
        assert_ne!(project.recipe(), before);
        assert_eq!(Project::default().recipe(), None);
    }
}
