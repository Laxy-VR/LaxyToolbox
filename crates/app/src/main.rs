#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "bundle")]
mod bundle;
mod desktop;
mod loops;
mod mixer;
mod player;
mod rack;
mod screen;
mod stage;
mod theme;
mod tools;
mod widgets;
mod work;

use eframe::egui::{IconData, ViewportBuilder};
use laxy_core::config::Config;
use laxy_core::run::stop_everything;
use laxy_core::{handoff, tools as programs, update};
use std::io::Write;
use std::path::PathBuf;

/// There is no terminal to read a crash from, so it goes to a file.
fn log_crashes() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let folder = programs::data_dir();
        let _ = std::fs::create_dir_all(&folder);
        let log = std::fs::File::options().create(true).append(true).open(folder.join("errors.log"));
        if let Ok(mut log) = log {
            let trace = std::backtrace::Backtrace::force_capture();
            let _ = writeln!(log, "v{}: {info}\n{trace}\n", env!("CARGO_PKG_VERSION"));
        }
        usual(info);
        // The window is gone after this, and what it started would work on unseen.
        if std::thread::current().name() == Some("main") {
            stop_everything();
            complain(&format!(
                "The app ran into a problem and has to close, sorry. What happened is in\n{}",
                programs::data_dir().join("errors.log").display()
            ));
        }
    }));
}

/// The window as Windows knows it, for its taskbar button.
fn handle(cc: &eframe::CreationContext) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(window)) => window.hwnd.get(),
        _ => 0,
    }
}

/// For when there is no window to say it in.
fn complain(what: &str) {
    eprintln!("{what}");
    let dialog = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error);
    dialog.set_title("Laxy's Toolbox").set_description(what).show();
}

fn give_up(why: &str) -> ! {
    complain(why);
    std::process::exit(1);
}

fn main() {
    log_crashes();
    #[cfg(feature = "bundle")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--selftest") {
        let ok = bundle::unpack().inspect_err(|e| println!("{e}")).is_ok() && bundle::self_test();
        std::process::exit(if ok { 0 } else { 1 });
    }
    // Files on the command line go straight into the queue: of the window that
    // is open, if there is one.
    let files: Vec<PathBuf> = std::env::args_os().skip(1).filter_map(|f| std::path::absolute(f).ok()).collect();
    let claim = handoff::claim();
    if claim.is_none() && !files.is_empty() && handoff::send(&files) {
        return;
    }
    #[cfg(feature = "bundle")]
    if let Err(e) = bundle::unpack() {
        give_up(&format!("The app could not unpack its tools in {}.\n\n{e}", programs::data_dir().display()));
    }
    update::clean_up();
    let config_file = programs::config_file();
    let (width, height) = Config::load(&config_file).prefs.window.unwrap_or((1240.0, 800.0));
    let icon = image::load_from_memory(include_bytes!("../../../assets/laxy.png"))
        .map(|i| i.into_rgba8())
        .map(|i| IconData { width: i.width(), height: i.height(), rgba: i.into_raw() })
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Laxy's Toolbox")
            .with_app_id("laxy-toolbox")
            .with_icon(icon)
            .with_inner_size([width.max(980.0), height.max(620.0)])
            .with_min_inner_size([980.0, 620.0]),
        // Linux desktops find a good place themselves.
        centered: cfg!(windows),
        // The app sorts these out itself, see `raw_input_hook`.
        clipboard_shortcuts: false,
        // winit can't receive dropped files on native Wayland, and it would pick
        // that by itself: accesskit_winit turns its `wayland` feature on.
        #[cfg(target_os = "linux")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        })),
        ..Default::default()
    };
    let ran = eframe::run_native(
        "laxy-toolbox",
        options,
        Box::new(move |cc| {
            let app = app::App::new(&cc.egui_ctx, files, Some(config_file)).with_desktop(handle(cc));
            work::receive_files(app.mail.clone(), claim);
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = ran {
        give_up(&format!("The window could not be opened. A newer graphics driver usually helps.\n\n{e}"));
    }
}

#[cfg(test)]
mod tests;
