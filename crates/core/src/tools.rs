//! Finding and starting the bundled command line tools.

use crate::options::{Choice, Codec, Hardware};
use crate::plan::encoder_name;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

static BUNDLE: OnceLock<PathBuf> = OnceLock::new();

/// Where the packaged app keeps its own tools. Without a call to this (running
/// from source) they come from PATH.
pub fn set_bundle_dir(dir: PathBuf) {
    let _ = BUNDLE.set(dir);
}

/// Whether this is a packaged app rather than a run from source.
pub fn is_packaged() -> bool {
    BUNDLE.get().is_some()
}

/// The licenses of everything in the packaged app.
pub fn licenses() -> Option<PathBuf> {
    Some(BUNDLE.get()?.parent()?.join("licenses"))
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

/// yt-dlp and the logs. Both folders are where v1 kept them.
pub fn data_dir() -> PathBuf {
    let from = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        from("LOCALAPPDATA").unwrap_or_else(home).join("LaxyCompressor")
    } else {
        from("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share")).join("LaxyToolbox")
    }
}

/// Settings and presets, shared with v1. A run from source keeps its own.
pub fn config_file() -> PathBuf {
    let dev = if is_packaged() { "" } else { ".dev" };
    if cfg!(windows) {
        return home().join(format!(".laxy_compressor{dev}.json"));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty());
    let base = base.map_or_else(|| home().join(".config"), PathBuf::from);
    base.join("LaxyToolbox").join(format!("config{dev}.json"))
}

pub fn downloads_dir() -> PathBuf {
    home().join("Downloads")
}

/// A folder of our own, gone when this is dropped. Work in progress lives in
/// here, so whatever goes wrong, nothing half finished is left behind.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(inside: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = inside.join(format!(".laxy_{}_{n}", std::process::id()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Windows can keep a file of a program that was just ended locked.
        for _ in 0..10 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

/// What one brand of graphics card can do on this computer.
#[derive(Clone, Debug)]
pub struct Gpu {
    pub hardware: Hardware,
    /// The codecs it really encodes.
    pub codecs: Vec<Codec>,
    /// Why it can't, when there is something to do about it.
    pub problem: Option<&'static str>,
}

/// Try a frame of every codec. Being in ffmpeg says nothing: the wrong card or
/// an old driver only fails when it is used.
pub fn try_gpu(hardware: Hardware) -> Gpu {
    let mut gpu = Gpu { hardware, codecs: Vec::new(), problem: None };
    for codec in Codec::ALL {
        let mut cmd = command(path("ffmpeg"));
        cmd.args(["-v", "error", "-f", "lavfi", "-i", "color=black:s=256x256:d=0.1"]);
        cmd.args(["-frames:v", "1", "-c:v", encoder_name(hardware, *codec), "-f", "null", "-"]);
        let Ok(out) = output(&mut cmd, Duration::from_secs(20)) else { continue };
        if out.status.success() {
            gpu.codecs.push(*codec);
        } else if String::from_utf8_lossy(&out.stderr).contains("required nvenc API version") {
            gpu.problem = Some(
                "Your NVIDIA driver is too old for GPU encoding. It needs 610 or newer, which \
                 GTX 900 and 10 cards can't run.",
            );
        }
    }
    gpu
}

pub fn path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    match BUNDLE.get().map(|dir| dir.join(&file)) {
        Some(bundled) if bundled.exists() => bundled,
        _ => file.into(),
    }
}

/// A command that never flashes a console window on Windows.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Run a short command to the end, or kill it after `timeout`: one file on a
/// sleeping network drive must not hold up everything queued behind it.
pub fn output(cmd: &mut Command, timeout: Duration) -> std::io::Result<Output> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // Both pipes are drained on their own threads, or a chatty child fills one
    // up and waits forever.
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    };
    let stdout = drain(Box::new(child.stdout.take().expect("stdout is piped")));
    let stderr = drain(Box::new(child.stderr.take().expect("stderr is piped")));
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    Ok(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}
