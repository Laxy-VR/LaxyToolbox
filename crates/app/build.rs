//! The icon of the Windows program, and with the `bundle` feature the tools
//! inside it.

use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::{env, fs, thread};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../../assets/laxy.ico");
    let system = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if system == "windows" {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/laxy.ico");
        // What Task Manager calls it. An apostrophe comes out as \' there.
        resource.set("ProductName", "Laxy Toolbox").set("FileDescription", "Laxy Toolbox");
        resource.set("LegalCopyright", "Copyright (c) 2026 Laxy-VR");
        if let Err(e) = resource.compile() {
            // Building on Linux is only for testing, and works without an icon.
            if cfg!(windows) {
                panic!("no icon: {e}");
            }
            println!("cargo::warning=no icon in this exe: {e}");
        }
    }
    if env::var_os("CARGO_FEATURE_BUNDLE").is_some() {
        bundle(&Path::new("../../tools").join(system));
    }
}

/// Pack every file for `src/bundle.rs`.
fn bundle(tools: &Path) {
    println!("cargo::rerun-if-changed={}", tools.display());
    println!("cargo::rerun-if-changed=../../assets/LICENSES.txt");
    let mut files = Vec::new();
    find(tools, &mut files);
    assert!(!files.is_empty(), "run ./tools.sh first: there is nothing in {}", tools.display());
    files.sort();
    let mut files: Vec<_> = files.into_iter().map(|file| (name(&file, tools), file)).collect();
    files.push(("licenses/Rust packages.txt".into(), "../../assets/LICENSES.txt".into()));

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut id = DefaultHasher::new();
    let mut list = String::from("const FILES: &[(&str, u64, &[u8])] = &[\n");
    for (n, (name, file)) in files.iter().enumerate() {
        let content = fs::read(file).unwrap();
        (name, &content).hash(&mut id);
        let packed = out.join(format!("{n}.zst"));
        let mut encoder = zstd::Encoder::new(fs::File::create(&packed).unwrap(), 19).unwrap();
        encoder.multithread(thread::available_parallelism().map_or(1, |n| n.get() as u32)).unwrap();
        encoder.long_distance_matching(true).unwrap();
        std::io::copy(&mut &content[..], &mut encoder).unwrap();
        encoder.finish().unwrap();
        writeln!(list, "    ({name:?}, {}, include_bytes!({packed:?})),", content.len()).unwrap();
    }
    write!(list, "];\nconst FOLDER: &str = \"tools-{:016x}\";\n", id.finish()).unwrap();
    fs::write(out.join("bundle.rs"), list).unwrap();
}

fn find(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() { find(&path, files) } else { files.push(path) }
    }
}

/// Its place in the folder, the same on every system.
fn name(file: &Path, folder: &Path) -> String {
    file.strip_prefix(folder).unwrap().to_str().unwrap().replace('\\', "/")
}
