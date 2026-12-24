//! Videos from links, through yt-dlp. It isn't bundled: sites change all the
//! time, so the app fetches the newest one itself and keeps it fresh.

use crate::fetch;
use crate::media::{Kind, expand};
use crate::plan::free_path;
use crate::run::{self, Failure, Tail};
use crate::tools::{self, Scratch};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

const RELEASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
const ASSET: &str = if cfg!(windows) {
    "yt-dlp.exe"
} else if cfg!(target_arch = "aarch64") {
    "yt-dlp_linux_aarch64"
} else {
    "yt-dlp_linux"
};

pub struct Request {
    pub url: String,
    pub folder: PathBuf,
    pub max_height: Option<u32>,
    pub audio_only: bool,
    pub cookies: Option<&'static str>,
    pub playlist: bool,
}

pub enum Event {
    /// The downloader itself is being fetched or refreshed.
    Preparing,
    Progress(f64),
    /// Which one of how many, for a playlist.
    Item(u32, u32),
}

pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    let rest = text.strip_prefix("https://").or(text.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty()) && !text.contains(char::is_whitespace)
}

/// The finished files, in the order they arrived.
pub fn download(
    request: &Request,
    cancel: &AtomicBool,
    mut on_event: impl FnMut(Event),
) -> Result<Vec<PathBuf>, Failure> {
    std::fs::create_dir_all(&request.folder).map_err(|e| e.to_string())?;
    refresh(false, cancel, &mut on_event)?;
    match attempt(request, cancel, &mut on_event) {
        // Nearly always a site that changed. Try once more, but only if there
        // is a newer downloader (this also replaces a damaged one).
        Err(Failure::Failed(log)) => match refresh(true, cancel, &mut on_event) {
            Ok(true) => attempt(request, cancel, &mut on_event),
            _ => Err(Failure::Failed(log)),
        },
        result => result,
    }
}

/// Make sure the newest yt-dlp is there. True when a new one was fetched.
/// Sites quietly give outdated copies worse quality, so it looks every week.
fn refresh(
    now: bool,
    cancel: &AtomicBool,
    on_event: &mut impl FnMut(Event),
) -> Result<bool, Failure> {
    // Two downloads started together must not both write the file.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);

    let path = tools::data_dir().join(ASSET);
    let age = path.metadata().and_then(|m| m.modified()).ok().map(|t| t.elapsed().unwrap_or_default());
    if !now && age.is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600)) {
        return Ok(false);
    }
    on_event(Event::Preparing);
    let result = (|| {
        std::fs::create_dir_all(tools::data_dir()).map_err(|e| e.to_string())?;
        let sums = fetch::text(&format!("{RELEASE}/SHA2-256SUMS"))?;
        let expected = checksum_of(&sums, ASSET).ok_or("The downloader has no published checksum.")?;
        if hash_of(&path).as_deref() == Some(expected) {
            // Already the newest: look again in a week.
            let file = std::fs::File::options().write(true).open(&path);
            let _ = file.and_then(|f| f.set_modified(SystemTime::now()));
            return Ok(false);
        }
        fetch::file(&format!("{RELEASE}/{ASSET}"), expected, &path, cancel, |_| {})?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        Ok(true)
    })();
    match result {
        _ if cancel.load(Ordering::Relaxed) => Err(Failure::Cancelled),
        // An older copy is better than none when there is no connection.
        Err(_) if age.is_some() && !now => Ok(false),
        result => result.map_err(|problem: String| problem.into()),
    }
}

fn checksum_of<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then_some(sum)
    })
}

fn hash_of(path: &Path) -> Option<String> {
    let hash = Sha256::digest(std::fs::read(path).ok()?);
    Some(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn attempt(
    request: &Request,
    cancel: &AtomicBool,
    on_event: &mut impl FnMut(Event),
) -> Result<Vec<PathBuf>, Failure> {
    let staging = Scratch::new(&request.folder).map_err(|e| e.to_string())?;
    let program = tools::data_dir().join(ASSET);
    let mut cmd = tools::command(&program);
    cmd.args(arguments(request, &staging.0));
    let (mut tail, mut log) = (Tail::default(), String::new());
    let status = run::lines(cmd, cancel, |line| {
        if let Some(item) = item_of(line) {
            on_event(Event::Item(item.0, item.1));
        } else if let Some(done) = progress_of(line) {
            on_event(Event::Progress(done));
        }
        tail.push(line);
        log += line;
        log += "\n";
    })
    .map_err(|e| format!("Could not start the downloader: {e}"))?;
    // The whole story of the last download, for when something looks off.
    let _ = std::fs::write(tools::data_dir().join("last_download.log"), log);

    let finished = finished_files(&staging.0);
    let mut moved = Vec::new();
    for file in finished {
        let name = file.file_name().unwrap_or_default();
        let to = free_path(&request.folder.join(name), Path::exists);
        std::fs::rename(&file, &to).map_err(|e| e.to_string())?;
        moved.push(to);
    }
    match status {
        // Videos of a playlist that were done before a cancel or an error stay.
        _ if !moved.is_empty() => Ok(moved),
        None => Err(Failure::Cancelled),
        Some(_) => {
            let log = tail.into_lines();
            // The last lines can be warnings; the reason starts with ERROR.
            let error = log.iter().rfind(|line| line.contains("ERROR")).cloned();
            Err(Failure::Failed(error.map_or(log, |line| vec![line])))
        }
    }
}

fn arguments(request: &Request, staging: &Path) -> Vec<std::ffi::OsString> {
    let name = if request.playlist {
        "%(playlist_index)s · %(title).70s.%(ext)s"
    } else {
        "%(title).80s.%(ext)s"
    };
    // Somebody's own yt-dlp config must not steer the app.
    let mut args: Vec<std::ffi::OsString> = vec!["--ignore-config".into(), "--newline".into()];
    let mut add = |more: &[&str]| args.extend(more.iter().map(Into::into));
    add(&["--windows-filenames", if request.playlist { "--yes-playlist" } else { "--no-playlist" }]);
    if let Some(browser) = request.cookies {
        add(&["--cookies-from-browser", browser]);
    }
    if request.audio_only {
        add(&["-x", "--audio-format", "mp3"]);
    } else {
        add(&["--merge-output-format", "mp4"]);
        if let Some(height) = request.max_height {
            add(&["-S", &format!("res:{height}")]);
        }
    }
    // Without ffmpeg it can't join HD video and audio, and settles for 360p.
    let ffmpeg = tools::path("ffmpeg");
    if let Some(folder) = ffmpeg.parent().filter(|_| ffmpeg.is_absolute()) {
        args.extend(["--ffmpeg-location".into(), folder.into()]);
    }
    // YouTube hides its links behind scripts, and this is what runs them.
    let scripts = tools::path("qjs");
    let mut runtime = std::ffi::OsString::from("quickjs");
    if scripts.is_absolute() {
        runtime.push(":");
        runtime.push(scripts);
    }
    args.extend(["--js-runtimes".into(), runtime]);
    args.extend(["-o".into(), staging.join(name).into()]);
    // Nothing after -- is an option, whatever the link looks like.
    args.extend(["--".into(), request.url.trim().into()]);
    args
}

fn finished_files(staging: &Path) -> Vec<PathBuf> {
    let mut files = expand([staging.to_owned()]);
    // "title.f137.mp4" is one half of a video that hasn't been joined yet.
    files.retain(|file| {
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        // An id is "137" or "140-drc": the rest of a title has a space or a dot.
        let is_id = |id: &str| {
            id.starts_with(|c: char| c.is_ascii_digit()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        let half = stem.rsplit_once(".f").is_some_and(|(_, id)| is_id(id));
        !half && Kind::of(file) != Some(Kind::Image)
    });
    files.sort_by_key(|file| file.metadata().and_then(|m| m.modified()).ok());
    files
}

/// "[download]  42.3% of ..."
fn progress_of(line: &str) -> Option<f64> {
    let (percent, _) = line.strip_prefix("[download]")?.split_once('%')?;
    Some(percent.trim().parse::<f64>().ok()? / 100.0)
}

/// "[download] Downloading item 3 of 12"
fn item_of(line: &str) -> Option<(u32, u32)> {
    let (_, rest) = line.split_once("Downloading item ")?;
    let (item, total) = rest.split_once(" of ")?;
    Some((item.trim().parse().ok()?, total.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_downloader_says() {
        assert_eq!(progress_of("[download]  42.5% of 10MiB at 1MiB/s"), Some(0.425));
        assert_eq!(progress_of("[download] Destination: 50% off.mp4"), None);
        assert_eq!(item_of("[download] Downloading item 3 of 12"), Some((3, 12)));
        let sums = "aaa  yt-dlp\nbbb  yt-dlp.exe\nccc *yt-dlp_linux\n";
        assert_eq!(checksum_of(sums, "yt-dlp.exe"), Some("bbb"));
        assert_eq!(checksum_of(sums, "yt-dlp_linux"), Some("ccc"));
        assert_eq!(checksum_of(sums, "nope"), None);
    }

    #[test]
    fn only_real_links_are_links() {
        assert!(is_link(" https://example.com/watch?v=1 "));
        for bad in ["", "https://", "example.com", "--exec=rm", "https://a b"] {
            assert!(!is_link(bad), "{bad}");
        }
    }

    #[test]
    fn halves_and_leftovers_are_not_finished() {
        let staging = Scratch::new(&std::env::temp_dir()).unwrap();
        for name in ["one.mp4", "two.f137.mp4", "two.f140-drc.m4a", "three.mp4.part", "Mr.fox.mp4", "www.f1.com live.mp4"] {
            std::fs::write(staging.0.join(name), "x").unwrap();
        }
        let mut names: Vec<_> =
            finished_files(&staging.0).iter().map(|f| f.file_name().unwrap().to_owned()).collect();
        names.sort();
        assert_eq!(names, ["Mr.fox.mp4", "one.mp4", "www.f1.com live.mp4"]);
        let folder = staging.0.clone();
        drop(staging);
        assert!(!folder.exists());
    }
}
