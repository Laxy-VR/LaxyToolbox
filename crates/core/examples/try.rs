//! Tries the parts that need the internet or special files, by hand:
//! `try download <url> <folder>`, `try photo <file> <folder>`, `try gpu`, `try update <version>`.

use laxy_core::download::{Event, Request, download};
use laxy_core::options::Hardware;
use laxy_core::plan::{Source, outputs};
use laxy_core::settings::Settings;
use laxy_core::{convert::convert, media::probe, options::Tool, tools, update};
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let no = AtomicBool::new(false);
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["download", url, folder] => {
            let request = Request {
                url: url.into(),
                folder: folder.into(),
                max_height: Some(720),
                audio_only: false,
                cookies: None,
                playlist: false,
            };
            let mut last = 0;
            let files = download(&request, &no, |event| match event {
                Event::Preparing => println!("preparing"),
                Event::Progress(at) if (at * 10.0) as u32 != last => {
                    last = (at * 10.0) as u32;
                    println!("{:.0}%", at * 100.0);
                }
                Event::Progress(_) => {}
                Event::Item(item, total) => println!("{item} of {total}"),
            });
            println!("{files:?}");
        }
        ["photo", file, folder] => {
            let info = probe(Path::new(file)).unwrap();
            println!("{}x{} tiles {:?}", info.width, info.height, info.tile_group);
            let s = Settings { tool: Tool::Images, ..Default::default() };
            let src = Source { path: Path::new(file), info: &info, trim: None, clip: (0.0, 5.0), crop: None, canvas: &Default::default(), joined: vec![] };
            let out = outputs(&src, &s, Some(Path::new(folder)));
            println!("{:?}", convert(&src, &s, &out, &no, |_, _| {}));
            let done = probe(&out[0]).unwrap();
            println!("{} is {}x{}", out[0].display(), done.width, done.height);
        }
        ["gpu"] => {
            for hardware in [Hardware::Nvenc, Hardware::Amf, Hardware::Qsv] {
                println!("{:?}", tools::try_gpu(hardware));
            }
        }
        ["update", version] => println!("{:?}", update::check(version)),
        _ => println!("see the top of this file"),
    }
}
