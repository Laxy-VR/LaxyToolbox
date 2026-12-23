//! The tools inside the packaged app. `build.rs` packs them, and the first start
//! puts them in the data folder, where they stay for the next one.

use laxy_core::tools::{self, Scratch, data_dir};
use std::path::Path;
use std::time::Duration;
use std::{fs, io};

include!(concat!(env!("OUT_DIR"), "/bundle.rs"));

pub fn unpack() -> io::Result<()> {
    // First: with or without its tools, this is the packaged app.
    tools::set_bundle_dir(data_dir().join(FOLDER).join("bin"));
    unpack_in(&data_dir())
}

fn unpack_in(data: &Path) -> io::Result<()> {
    let folder = data.join(FOLDER);
    if !is_complete(&folder) {
        fs::create_dir_all(data)?;
        let work = Scratch::new(data)?;
        for (name, _, packed) in FILES {
            let file = work.0.join(name);
            fs::create_dir_all(file.parent().unwrap_or(data))?;
            zstd::stream::copy_decode(*packed, fs::File::create(&file)?)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
            }
        }
        // What is there is damaged, or of another window that starts right now.
        let _ = fs::remove_dir_all(&folder);
        // A virus scanner on Windows can hold on to new files for a moment.
        let mut tries = 0;
        while let Err(e) = fs::rename(&work.0, &folder) {
            if is_complete(&folder) {
                break;
            }
            tries += 1;
            if tries > 40 {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    // Those of an earlier version of the app.
    for old in fs::read_dir(data)?.flatten() {
        let name = old.file_name();
        if name != FOLDER && name.to_string_lossy().starts_with("tools-") {
            let _ = fs::remove_dir_all(old.path());
        }
    }
    Ok(())
}

fn is_complete(folder: &Path) -> bool {
    FILES.iter().all(|(name, size, _)| fs::metadata(folder.join(name)).is_ok_and(|file| file.len() == *size))
}

/// Whether the tools in this file really run here: `--selftest`.
pub fn self_test() -> bool {
    [("ffmpeg", "-version"), ("ffprobe", "-version"), ("qjs", "--help")].iter().all(|(name, flag)| {
        let path = tools::path(name);
        let ran = tools::output(tools::command(&path).arg(flag), Duration::from_secs(60));
        let first = ran.as_ref().map(|out| String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").to_owned());
        println!("{}: {first:?}", path.display());
        path.is_absolute() && first.is_ok_and(|line| !line.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_are_put_in_place_and_repaired() {
        let data = std::env::temp_dir().join(format!("laxy_bundle_{}", std::process::id()));
        let (old, ours) = (data.join("tools-old/bin"), data.join(FOLDER));
        fs::create_dir_all(&old).unwrap();
        fs::write(data.join("errors.log"), "mine").unwrap();
        unpack_in(&data).unwrap();
        assert!(is_complete(&ours) && !old.exists() && data.join("errors.log").exists());

        let damaged = ours.join(FILES[0].0);
        fs::write(&damaged, "half").unwrap();
        unpack_in(&data).unwrap();
        assert!(is_complete(&ours));
        assert_eq!(fs::read_dir(&data).unwrap().count(), 2, "nothing is left behind");
        fs::remove_dir_all(data).unwrap();
    }
}
