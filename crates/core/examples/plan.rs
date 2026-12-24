//! Prints the commands for cases read from stdin, one JSON object per line.
//! Made to compare this planner with the Python version's.

use laxy_core::media::Info;
use laxy_core::plan::{CropBox, Source, outputs, plan};
use laxy_core::settings::{Settings, Subtitles};
use serde_json::{Value, json};
use std::path::Path;

fn main() {
    for line in std::io::stdin().lines() {
        let case: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let mut s = Settings::default();
        s.patch(case["settings"].as_object().unwrap());
        // v1 never did this by itself.
        s.shrink_to_fit = false;
        s.gif_fit = laxy_core::options::GifFit::Stretch;
        s.subtitles = match case["subtitles"].as_str() {
            None => Subtitles::Off,
            Some("auto") => Subtitles::Auto,
            Some(path) => Subtitles::File(path.into()),
        };
        let i = &case["info"];
        let text = |key: &str| i[key].as_str().map(str::to_owned);
        let int = |key: &str| i[key].as_u64().unwrap_or(0) as u32;
        let info = Info {
            width: int("width"),
            height: int("height"),
            duration: i["duration"].as_f64().unwrap(),
            fps: i["fps"].as_f64().unwrap(),
            audio_codec: text("audio_codec"),
            pix_fmt: text("pix_fmt"),
            color_transfer: text("color_transfer"),
            field_order: text("field_order"),
            audio_tracks: int("audio_tracks"),
            ..Default::default()
        };
        let crop: Vec<u32> = serde_json::from_value(case["crop"].clone()).unwrap_or_default();
        let src = Source {
            path: Path::new(case["path"].as_str().unwrap()),
            info: &info,
            trim: serde_json::from_value(case["trim"].clone()).unwrap_or(None).or(s.cut.parts().unwrap().first().copied()),
            clip: s.cut.clips().unwrap()[0],
            crop: crop.first().map(|_| CropBox { w: crop[0], h: crop[1], x: crop[2], y: crop[3], turn: 0.0 }),
            canvas: &Default::default(),
            joined: Vec::new(),
        };
        let files = outputs(&src, &s, None);
        let answer = match plan(&src, &s, &files, Path::new("/SCRATCH")) {
            Err(problem) => json!({ "error": problem }),
            Ok(plan) => json!({ "max_bytes": plan.max_bytes, "attempts": plan.attempts.iter().map(|attempt| {
                attempt.stages.iter().map(|stage| json!({
                    "cmd": stage.cmd.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>(),
                    "seconds": stage.seconds,
                })).collect::<Vec<_>>()
            }).collect::<Vec<_>>() }),
        };
        println!("{}", json!({ "outputs": files, "plan": answer }));
    }
}
