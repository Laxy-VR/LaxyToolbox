//! Files for a window that is already open. "Open with" and the right-click menu
//! start the app again, on Windows even once for every file, and those should
//! all end up in one queue.

use crate::tools::data_dir;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn inbox() -> PathBuf {
    data_dir().join("inbox")
}

/// Become the window that gets the files, for as long as this is kept. None
/// when another window already does. The system lets go of it when the app
/// ends, however it ends.
pub fn claim() -> Option<File> {
    claim_in(&data_dir())
}

fn claim_in(folder: &Path) -> Option<File> {
    std::fs::create_dir_all(folder).ok()?;
    // Windows only locks a file that can be read or written, not just added to.
    let lock = File::options().create(true).read(true).append(true).open(folder.join("window.lock")).ok()?;
    lock.try_lock().ok()?;
    Some(lock)
}

/// Hand `files` to the window that is open. False when that didn't work.
pub fn send(files: &[PathBuf]) -> bool {
    send_to(&inbox(), files).is_ok()
}

fn send_to(inbox: &Path, files: &[PathBuf]) -> std::io::Result<()> {
    std::fs::create_dir_all(inbox)?;
    let list = serde_json::to_vec(files)?;
    let part = inbox.join(format!("{}.part", std::process::id()));
    std::fs::write(&part, list)?;
    // The window only looks at whole lists.
    std::fs::rename(&part, part.with_extension("json"))
}

/// What came in since the last time.
pub fn collect() -> Vec<PathBuf> {
    collect_from(&inbox())
}

fn collect_from(inbox: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(inbox).into_iter().flatten().flatten() {
        let list = entry.path();
        if list.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        // Left over from a window that closed just then: nobody waits for it.
        let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let fresh = age.is_none_or(|age| age < Duration::from_secs(60));
        let found = std::fs::read(&list).ok().and_then(|text| serde_json::from_slice(&text).ok());
        if std::fs::remove_file(&list).is_ok() && fresh {
            files.extend(found.unwrap_or_else(Vec::new));
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Scratch;

    #[test]
    fn files_arrive_once_and_only_one_window_gets_them() {
        let dir = Scratch::new(&std::env::temp_dir()).unwrap();
        let first = claim_in(&dir.0).unwrap();
        assert!(claim_in(&dir.0).is_none());
        drop(first);
        assert!(claim_in(&dir.0).is_some());
        let files = [PathBuf::from("/v/it's.mp4"), PathBuf::from("/v/旅行.mp4")];
        send_to(&dir.0, &files).unwrap();
        assert_eq!(collect_from(&dir.0), files);
        assert!(collect_from(&dir.0).is_empty());
    }
}
