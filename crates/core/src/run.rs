//! Running the tools: reading what they say, stopping them, and never leaving
//! one behind.

use crate::gifenc;
use crate::plan::Stage;
use crate::text::parse_time;
use crate::tools;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Failure {
    Cancelled,
    /// The last lines the tool wrote. `errors::explain` makes them readable.
    Failed(Vec<String>),
}

impl From<String> for Failure {
    fn from(problem: String) -> Self {
        Self::Failed(vec![problem])
    }
}

/// Everything still running, so closing the window can end it. Child processes
/// outlive their parent and would keep encoding at full speed.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn running() -> MutexGuard<'static, Vec<u32>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn stop_everything() {
    for pid in running().drain(..) {
        kill_tree(pid, true);
    }
}

/// yt-dlp is a small launcher that starts the real downloader, which starts
/// ffmpeg, so ending only the process we know leaves the work running.
fn kill_tree(pid: u32, force: bool) {
    #[cfg(unix)]
    {
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        // SAFETY: plain system call. The child leads its own group (see
        // `spawn`), so this can't reach the app itself.
        unsafe { libc::killpg(pid as libc::pid_t, signal) };
    }
    #[cfg(windows)]
    {
        let _ = force;
        let pid = pid.to_string();
        let _ = tools::command("taskkill").args(["/T", "/F", "/PID", &pid]).output();
    }
}

fn spawn(mut cmd: Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut list = running();
    let child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    list.push(child.id());
    Ok(child)
}

/// Run to the end, handing over every line of output as it comes. `cancel` is
/// noticed even while the tool is silent.
pub fn lines(cmd: Command, cancel: &AtomicBool, on_line: impl FnMut(&str)) -> std::io::Result<Option<ExitStatus>> {
    watch(cmd, cancel, None, on_line)
}

type Taker = Box<dyn FnOnce(ChildStdout) + Send>;

/// The same, except that `taker` gets what goes to the standard output.
fn watch(
    cmd: Command,
    cancel: &AtomicBool,
    taker: Option<Taker>,
    mut on_line: impl FnMut(&str),
) -> std::io::Result<Option<ExitStatus>> {
    let mut child = spawn(cmd)?;
    let pid = child.id();
    let (send, lines) = channel();
    let forward = |pipe: Box<dyn Read + Send>| {
        let send = send.clone();
        std::thread::spawn(move || {
            // File names in a log are not always valid UTF-8.
            for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
                let _ = send.send(String::from_utf8_lossy(&line).trim().to_owned());
            }
        });
    };
    let output = child.stdout.take().expect("stdout is piped");
    match taker {
        None => forward(Box::new(output)),
        Some(taker) => {
            // Holds on to the channel, so this only ends when that is done.
            let busy = send.clone();
            std::thread::spawn(move || {
                taker(output);
                drop(busy);
            });
        }
    }
    forward(Box::new(child.stderr.take().expect("stderr is piped")));
    drop(send);

    let mut stopping: Option<Instant> = None;
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) if !line.is_empty() && stopping.is_none() => on_line(&line),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if cancel.load(Ordering::Relaxed) {
            match stopping {
                None => {
                    kill_tree(pid, false);
                    stopping = Some(Instant::now());
                }
                Some(since) if since.elapsed() > Duration::from_secs(2) => kill_tree(pid, true),
                Some(_) => {}
            }
        }
    }
    let status = child.wait();
    running().retain(|p| *p != pid);
    let status = status?;
    Ok(stopping.is_none().then_some(status))
}

/// The last lines of a log, where the reason for a failure is.
#[derive(Default)]
pub struct Tail(VecDeque<String>);

impl Tail {
    pub fn push(&mut self, line: &str) {
        if self.0.len() == 25 {
            self.0.pop_front();
        }
        self.0.push_back(line.to_owned());
    }

    pub fn into_lines(self) -> Vec<String> {
        self.0.into()
    }
}

/// Run to the end, with what goes to the standard output for `taker`.
pub fn pour(cmd: Command, cancel: &AtomicBool, taker: impl FnOnce(ChildStdout) + Send + 'static) -> Result<(), Failure> {
    let mut tail = Tail::default();
    let status = watch(cmd, cancel, Some(Box::new(taker)), |line| tail.push(line));
    match status.map_err(|e| format!("Could not start ffmpeg: {e}"))? {
        None => Err(Failure::Cancelled),
        Some(status) if status.success() => Ok(()),
        Some(_) => Err(Failure::Failed(tail.into_lines())),
    }
}

/// Run one stage. `progress` gets a fraction and ffmpeg's speed (2.0 is twice
/// as fast as playing the file).
pub fn stage(
    stage: &Stage,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f64, Option<f64>),
) -> Result<(), Failure> {
    let (program, args) = stage.cmd.split_first().expect("a stage names its program");
    let mut cmd = tools::command(program);
    cmd.args(args);
    let (mut tail, mut speed) = (Tail::default(), None);
    let (send, written) = channel();
    let taker = stage.gif.clone().map(|gif| -> Taker {
        Box::new(move |pictures| drop(send.send(gifenc::write(&gif, pictures))))
    });
    let status = watch(cmd, cancel, taker, |line| {
        match line.split_once('=') {
            Some(("speed", value)) => speed = value.trim().trim_end_matches('x').parse().ok(),
            Some(("out_time", value)) if stage.seconds > 0.0 => {
                if let Some(at) = parse_time(value) {
                    progress((at / stage.seconds).min(1.0), speed);
                }
            }
            _ => {}
        }
        tail.push(line);
    })
    .map_err(|e| format!("Could not start {}: {e}", program.to_string_lossy()))?;
    match status {
        None => Err(Failure::Cancelled),
        // First, because ffmpeg then only knows that nobody is listening.
        _ if let Ok(Err(problem)) = written.try_recv() => Err(format!("Could not write the GIF: {problem}").into()),
        Some(status) if status.success() => Ok(()),
        Some(_) => Err(Failure::Failed(tail.into_lines())),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn shell(script: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        cmd
    }

    #[test]
    fn both_outputs_are_read_and_failure_is_reported() {
        let mut seen = Vec::new();
        let status = lines(shell("echo one; echo two >&2; exit 3"), &AtomicBool::new(false), |l| {
            seen.push(l.to_owned());
        });
        seen.sort();
        assert_eq!(seen, ["one", "two"]);
        assert_eq!(status.unwrap().unwrap().code(), Some(3));
    }

    #[test]
    fn cancel_ends_a_silent_tool_and_what_it_started() {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        // The grandchild keeps the pipe open, so this hangs if it survives.
        let status = lines(shell("sleep 30 & sleep 30"), &cancel, |_| {});
        assert!(status.unwrap().is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
