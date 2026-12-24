//! One file from start to finish.

use crate::gif::{self, Backdrop};
use crate::media::{Movie, movie};
use crate::mix::Recipe;
use crate::options::Tool;
use crate::plan::{Attempt, Plan, Source, plan, still};
use crate::run::{Failure, stage};
use crate::settings::Settings;
use crate::tools::Scratch;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Debug, PartialEq)]
pub struct Done {
    pub size: u64,
    /// It couldn't be made small enough. The file is there, but over the limit.
    pub over_limit: bool,
}

/// The bytes of a file, or of all files in a folder.
fn size_of(path: &Path) -> u64 {
    if path.is_dir() {
        let files = std::fs::read_dir(path).into_iter().flatten().flatten();
        return files.filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
    }
    path.metadata().map_or(0, |m| m.len())
}

/// The pictures of a loop without its layers, for a window that draws those. Of a
/// video it is the first frame, with the layers that `src` has.
pub fn backdrop(src: &Source, s: &Settings, cancel: &AtomicBool) -> Result<(Movie, Backdrop), Failure> {
    let scratch = Scratch::new(&std::env::temp_dir()).map_err(|e| e.to_string())?;
    let file = scratch.0.join("backdrop.mkv");
    let film = s.tool == Tool::Compress;
    let (step, about) = if film { still(src, s, &file, &scratch.0)? } else { gif::backdrop(src, s, &file, &scratch.0)? };
    stage(&step, cancel, |_, _| {})?;
    let seconds = if film { 1.0 } else { about.seconds + about.pause };
    let pictures = movie(&file, f64::from(about.fps), seconds);
    Ok((pictures.ok_or_else(|| "This loop could not be played.".to_owned())?, about))
}

/// Write `outputs`. They only appear once all of them are finished, so a
/// failure or a cancel leaves nothing behind and never costs an older file.
pub fn convert(
    src: &Source,
    s: &Settings,
    outputs: &[PathBuf],
    cancel: &AtomicBool,
    progress: impl FnMut(f64, Option<f64>),
) -> Result<Done, Failure> {
    make(outputs, cancel, progress, |staged, scratch| plan(src, s, staged, scratch))
}

/// The same for the project of the audio editor.
pub fn export(
    recipe: &Recipe,
    s: &Settings,
    output: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(f64, Option<f64>),
) -> Result<Done, Failure> {
    make(&[output.to_owned()], cancel, progress, |staged, scratch| recipe.plan(s, &staged[0], scratch))
}

fn make(
    outputs: &[PathBuf],
    cancel: &AtomicBool,
    mut progress: impl FnMut(f64, Option<f64>),
    plan: impl FnOnce(&[PathBuf], &Path) -> Result<Plan, String>,
) -> Result<Done, Failure> {
    let folder = outputs.first().and_then(|o| o.parent()).unwrap_or(Path::new("."));
    // Next to where the files go: moving them there is then only a rename.
    let staging = Scratch::new(folder)
        .map_err(|e| format!("Could not save in {}: {e}", folder.display()))?;
    let logs = Scratch::new(&std::env::temp_dir()).map_err(|e| e.to_string())?;
    let staged: Vec<_> =
        outputs.iter().map(|o| staging.0.join(o.file_name().unwrap_or_default())).collect();
    let plan = plan(&staged, &logs.0)?;
    let limit = plan.max_bytes.unwrap_or(u64::MAX);
    // The heaviest attempt that can still fit, going by how far off the last was.
    let mut worth_trying = f64::INFINITY;
    let sizes = || staged.iter().map(|f| size_of(f)).collect::<Vec<_>>();
    for (n, Attempt { stages, weight }) in plan.attempts.iter().enumerate() {
        if *weight > worth_trying && n + 1 < plan.attempts.len() {
            continue;
        }
        for (i, step) in stages.iter().enumerate() {
            stage(step, cancel, |done, speed| progress((i as f64 + done) / stages.len() as f64, speed))?;
        }
        let largest = sizes().into_iter().max().unwrap_or(0);
        if largest <= limit {
            break;
        }
        // A bit generous: the weights are averages.
        worth_trying = weight * limit as f64 / largest as f64 * 1.2;
    }
    let sizes = sizes();
    if sizes.contains(&0) {
        return Err("Nothing came out of this file. Check the trim, then try again.".to_owned().into());
    }
    for (from, to) in staged.iter().zip(outputs) {
        std::fs::rename(from, to).map_err(|e| format!("Could not save {}: {e}", to.display()))?;
    }
    Ok(Done { size: sizes.iter().sum(), over_limit: sizes.iter().any(|size| *size > limit) })
}
