//! Replacing the app with a newer release of itself.

use crate::{fetch, tools};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const LATEST: &str = "https://api.github.com/repos/Laxy-VR/LaxyToolbox/releases/latest";
/// v1 looks for these endings too, so they can't change.
const ASSET: &str = if cfg!(windows) { ".exe" } else { "-x86_64.appimage" };

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub tag: String,
    /// The release page, for when it can't be installed from here.
    pub page: String,
    url: String,
    sha256: String,
}

/// The one file that is the app, or None when running from source.
fn app_file() -> Option<PathBuf> {
    if !tools::is_packaged() {
        return None;
    }
    // Inside an AppImage the running program sits in a read only mount.
    if cfg!(windows) { std::env::current_exe().ok() } else { Some(std::env::var_os("APPIMAGE")?.into()) }
}

pub fn can_install() -> bool {
    app_file().is_some()
}

/// A release that is newer than `current` and has a file for this system.
pub fn check(current: &str) -> Option<Update> {
    newer(&serde_json::from_str(&fetch::text(LATEST).ok()?).ok()?, current)
}

fn newer(release: &Value, current: &str) -> Option<Update> {
    let tag = release["tag_name"].as_str()?;
    if order(tag) <= order(current) {
        return None;
    }
    let asset = release["assets"].as_array()?.iter().find(|asset| {
        asset["name"].as_str().is_some_and(|name| name.to_lowercase().ends_with(ASSET))
    })?;
    Some(Update {
        tag: tag.into(),
        page: release["html_url"].as_str()?.into(),
        url: asset["browser_download_url"].as_str()?.into(),
        sha256: asset["digest"].as_str()?.strip_prefix("sha256:")?.into(),
    })
}

/// "v1.10.0" as something that compares. "2.0.0-beta.1" comes before 2.0.0.
fn order(text: &str) -> (Vec<u32>, bool) {
    let text = text.trim_start_matches(['v', 'V']);
    let (numbers, test) = text.split_once('-').map_or((text, false), |(numbers, _)| (numbers, true));
    (numbers.split('.').map(|part| part.parse().unwrap_or(0)).collect(), !test)
}

/// Download the release and put it in place of the running app. Start
/// `restart` afterwards.
pub fn install(update: &Update, cancel: &AtomicBool, progress: impl FnMut(f64)) -> Result<(), String> {
    let app = app_file().ok_or("This copy of the app can't update itself.")?;
    let new = app.with_added_extension("new");
    fetch::file(&update.url, &update.sha256, &new, cancel, progress)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    swap(&app, &new)
}

/// A running program can't be overwritten on Windows, but it can be renamed.
/// The old one stays until the next start, so there is always one that works.
fn swap(app: &Path, new: &Path) -> Result<(), String> {
    let old = app.with_added_extension("old");
    if old.exists() {
        std::fs::remove_file(&old)
            .map_err(|_| "An earlier update is still in use. Restart the app and try again.")?;
    }
    std::fs::rename(app, &old).map_err(|e| format!("Could not install the update: {e}"))?;
    std::fs::rename(new, app).map_err(|e| {
        let _ = std::fs::rename(&old, app);
        format!("Could not install the update: {e}")
    })
}

pub fn restart() -> std::io::Result<()> {
    let app = app_file().map_or_else(std::env::current_exe, Ok)?;
    tools::command(app).spawn().map(drop)
}

/// Remove what an update left behind. Call this when the app starts.
pub fn clean_up() {
    let Some(app) = app_file() else { return };
    for ending in ["old", "new", "new.part"] {
        let _ = std::fs::remove_file(app.with_added_extension(ending));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_newer_releases_with_a_checked_file_count() {
        let release = |tag: &str, digest: Value| {
            json!({"tag_name": tag, "html_url": "page", "assets": [
                {"name": "notes.txt", "browser_download_url": "x", "digest": "sha256:0"},
                {"name": "Laxy.Toolbox.exe", "browser_download_url": "win", "digest": digest},
                {"name": "Laxy.Toolbox-x86_64.AppImage", "browser_download_url": "linux", "digest": digest}]})
        };
        let good = json!("sha256:abc");
        assert_eq!(newer(&release("v1.10.0", good.clone()), "1.9.0").unwrap().sha256, "abc");
        assert_eq!(newer(&release("v1.9.0", good.clone()), "1.10.0"), None);
        assert!(newer(&release("v2.0.0", good.clone()), "2.0.0-beta.1").is_some(), "testers get the real one");
        assert_eq!(newer(&release("v2.0.0", good), "2.0.0"), None);
        assert_eq!(newer(&release("v3.0.0", Value::Null), "2.0.0"), None, "never unchecked");
    }

    #[test]
    fn a_failed_swap_puts_the_old_app_back() {
        let dir = std::env::temp_dir().join(format!("laxy_swap_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, new) = (dir.join("app.exe"), dir.join("app.exe.new"));
        std::fs::write(&app, "one").unwrap();
        assert!(swap(&app, &new).is_err());
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "one");
        std::fs::write(&new, "two").unwrap();
        swap(&app, &new).unwrap();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(dir.join("app.exe.old")).unwrap(), "one");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
