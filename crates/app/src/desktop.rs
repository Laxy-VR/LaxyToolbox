//! What the app does outside its own window: progress in the taskbar, a word
//! when a batch is done, and a place in the right-click menu.

use std::path::Path;
use std::sync::mpsc::{Sender, channel};

pub enum Tell {
    /// How far along everything is, or None when nothing is running.
    Progress(Option<f64>),
    Done(String),
    Sound,
}

/// All of it happens on its own thread: the desktop can be slow to answer, and
/// that must not hold up the window. `window` is its handle on Windows.
pub fn start(window: isize) -> Sender<Tell> {
    let (send, inbox) = channel();
    std::thread::spawn(move || {
        let Some(shell) = platform::Shell::new(window) else { return };
        let mut shown = None;
        for tell in inbox {
            match tell {
                Tell::Progress(at) => {
                    let percent = at.map(|at| (at * 100.0) as u32);
                    if percent != shown {
                        shown = percent;
                        shell.progress(at);
                    }
                }
                Tell::Done(text) => shell.done(&text),
                Tell::Sound => platform::sound(),
            }
        }
    });
    send
}

/// Add the app to the right-click menu for media files, or take it out.
pub fn set_right_click(on: bool) -> std::io::Result<()> {
    // An AppImage runs from a folder that is gone when it closes.
    let app = match std::env::var_os("APPIMAGE") {
        Some(image) => image.into(),
        None => std::env::current_exe()?,
    };
    platform::set_right_click(&app, on)
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use zbus::zvariant::Value;

    pub struct Shell(zbus::blocking::Connection);

    impl Shell {
        pub fn new(_: isize) -> Option<Self> {
            zbus::blocking::Connection::session().ok().map(Self)
        }

        /// Started by Ubuntu's Unity, and what KDE and most docks listen to now.
        /// They look for the menu entry with this name, so it only shows once
        /// the app has one.
        pub fn progress(&self, at: Option<f64>) {
            let state = HashMap::from([
                ("progress", Value::from(at.unwrap_or(0.0))),
                ("progress-visible", Value::from(at.is_some())),
            ]);
            let _ = self.0.emit_signal(
                None::<&str>,
                "/nl/laxy/toolbox",
                "com.canonical.Unity.LauncherEntry",
                "Update",
                &("application://laxy-toolbox.desktop", state),
            );
        }

        pub fn done(&self, text: &str) {
            let hints = HashMap::from([("desktop-entry", Value::from("laxy-toolbox"))]);
            let _ = self.0.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &("Laxy's Toolbox", 0u32, "laxy-toolbox", "Laxy's Toolbox", text, Vec::<&str>::new(), hints, -1i32),
            );
        }
    }

    /// The desktop's own sound for "complete", by whichever player there is.
    pub fn sound() {
        const FILE: &str = "/usr/share/sounds/freedesktop/stereo/complete.oga";
        for (program, args) in [("canberra-gtk-play", ["-i", "complete"]), ("pw-play", ["--volume=1", FILE]), ("paplay", ["--volume=65536", FILE])] {
            if laxy_core::tools::command(program).args(args).output().is_ok_and(|out| out.status.success()) {
                return;
            }
        }
    }

    /// Videos, pictures and sound by their exact names: a menu entry can't say
    /// "every video".
    const TYPES: &str = "video/mp4;video/x-matroska;video/matroska;video/quicktime;video/webm;\
        video/x-msvideo;video/vnd.avi;video/x-ms-wmv;video/x-flv;video/mpeg;video/mp2t;image/gif;image/png;\
        image/jpeg;image/webp;image/bmp;image/tiff;image/avif;image/heif;image/heic;audio/mpeg;audio/mp4;\
        audio/aac;audio/x-wav;audio/vnd.wave;audio/flac;audio/ogg;audio/x-opus+ogg;audio/x-ms-wma;";

    /// A program with a path that may hold anything, for an Exec line. That
    /// text is unescaped twice: as a value of the file, then as an argument.
    fn quoted(app: &Path) -> String {
        let mut line = String::from("\"");
        for c in app.to_string_lossy().chars() {
            match c {
                '"' | '`' | '$' => line.extend(['\\', '\\', c]),
                '\\' => line += r"\\\\",
                '%' => line += "%%",
                c => line.push(c),
            }
        }
        line + "\""
    }

    /// The menu entry (also "Open with" everywhere), and one for Dolphin's
    /// right-click menu itself.
    fn entries(app: &Path) -> [(&'static str, String); 2] {
        let app = quoted(app);
        [
            (
                "applications/laxy-toolbox.desktop",
                format!(
                    "[Desktop Entry]\nType=Application\nName=Laxy's Toolbox\n\
                     Comment=Compress videos, make GIFs, convert images and audio\nExec={app} %F\n\
                     Icon=laxy-toolbox\nCategories=AudioVideo;Graphics;\nMimeType={TYPES}\n\
                     StartupWMClass=laxy-toolbox\n"
                ),
            ),
            (
                "kio/servicemenus/laxy-toolbox.desktop",
                format!(
                    "[Desktop Entry]\nType=Service\nServiceTypes=KonqPopupMenu/Plugin\nMimeType={TYPES}\n\
                     Actions=open;\nX-KDE-Priority=TopLevel\n\n[Desktop Action open]\n\
                     Name=Open in Laxy's Toolbox\nIcon=laxy-toolbox\nExec={app} %F\n"
                ),
            ),
        ]
    }

    pub fn set_right_click(app: &Path, on: bool) -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
        let data = data.or(std::env::home_dir().map(|home| home.join(".local/share")));
        let data = data.ok_or(std::io::ErrorKind::NotFound)?;
        let icon = data.join("icons/hicolor/256x256/apps/laxy-toolbox.png");
        let files = entries(app).map(|(name, text)| (data.join(name), text.into_bytes()));
        let icon = (icon, include_bytes!("../../../assets/laxy.png").to_vec());
        for (file, content) in files.into_iter().chain([icon]) {
            if !on {
                match std::fs::remove_file(&file) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                    _ => continue,
                }
            }
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::write(&file, content)?;
            // KDE only trusts an entry that is allowed to run.
            if file.extension().is_some_and(|ext| ext == "desktop") {
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Shows a real notification and writes real menu files, so only by
        /// hand: `XDG_DATA_HOME=<folder> cargo test real_desktop -- --ignored`.
        #[test]
        #[ignore]
        fn real_desktop() {
            let shell = Shell::new(0).expect("no session bus");
            shell.progress(Some(0.4));
            shell.done("Done: 3 files.  Saved 41.0 MB (72%). This is a test.");
            shell.progress(None);
            super::set_right_click(Path::new("/tmp/it's 50% $new.AppImage"), true).unwrap();
        }

        #[test]
        fn odd_paths_survive_an_exec_line() {
            assert_eq!(quoted(Path::new("/a b/50% [x]'s.AppImage")), "\"/a b/50%% [x]'s.AppImage\"");
            assert_eq!(quoted(Path::new(r#"/a$b"c\d"#)), r#""/a\\$b\\"c\\\\d""#);
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use laxy_core::media::EXTENSIONS;
    use laxy_core::tools::{Scratch, command};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{ITaskbarList3, TBPF_NOPROGRESS, TaskbarList};
    use windows::Win32::UI::WindowsAndMessaging::{
        GCLP_HICON, GetSystemMetrics, ICON_BIG, IMAGE_ICON, IsWindowVisible, LR_SHARED, LoadImageW,
        MB_ICONASTERISK, SM_CXICON, SendMessageW, SetClassLongPtrW, WM_SETICON,
    };
    use windows::core::{HSTRING, PCWSTR};

    /// The name Windows knows the app by when it says something.
    const ID: &str = "Laxy.Toolbox";

    pub struct Shell {
        window: HWND,
        taskbar: Option<ITaskbarList3>,
    }

    impl Shell {
        pub fn new(window: isize) -> Option<Self> {
            // SAFETY: plain system calls, on a thread nothing else uses.
            let taskbar = unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                    .and_then(|bar| bar.HrInit().map(|()| bar))
                    .ok()
            };
            let window = HWND(window as _);
            set_icon(window);
            Some(Self { window, taskbar })
        }

        pub fn progress(&self, at: Option<f64>) {
            let Some(bar) = &self.taskbar else { return };
            // SAFETY: a window that is gone is only an error, which is ignored.
            let _ = unsafe {
                match at {
                    Some(at) => bar.SetProgressValue(self.window, (at * 1000.0) as u64, 1000),
                    None => bar.SetProgressState(self.window, TBPF_NOPROGRESS),
                }
            };
        }

        pub fn done(&self, text: &str) {
            let text = text.replace('&', "&amp;").replace('<', "&lt;");
            // Without a name in the registry it is dropped without a word.
            let key = format!(r"HKCU\Software\Classes\AppUserModelId\{ID}");
            let name = ["/v", "DisplayName", "/d", "Laxy's Toolbox", "/f"];
            let _ = command("reg").arg("add").arg(key).args(name).output();
            let show = || -> windows::core::Result<()> {
                let toast = XmlDocument::new()?;
                toast.LoadXml(&HSTRING::from(format!(
                    "<toast><visual><binding template=\"ToastGeneric\"><text>{text}</text></binding></visual></toast>"
                )))?;
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?
                    .Show(&ToastNotification::CreateToastNotification(&toast)?)
            };
            let _ = show();
        }
    }

    /// The icon in the taskbar, which asks for it when the window appears. A window
    /// that is still busy starting doesn't answer, and then the one of its class
    /// counts, which winit leaves empty. Setting it on a visible window makes the
    /// taskbar ask again.
    fn set_icon(window: HWND) {
        // SAFETY: plain system calls. Icon 1 is what build.rs put in the program.
        unsafe {
            let Ok(program) = GetModuleHandleW(None) else { return };
            let side = GetSystemMetrics(SM_CXICON);
            let icon = LoadImageW(Some(program.into()), PCWSTR(1 as _), IMAGE_ICON, side, side, LR_SHARED);
            if let Ok(icon) = icon {
                SetClassLongPtrW(window, GCLP_HICON, icon.0 as isize);
                for _ in 0..100 {
                    if IsWindowVisible(window).as_bool() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                SendMessageW(window, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }

    pub fn sound() {
        // SAFETY: plain system call.
        let _ = unsafe { MessageBeep(MB_ICONASTERISK) };
    }

    /// One entry for every kind of file the app opens, only for this user.
    fn registry(app: &Path, on: bool) -> String {
        let app = app.to_string_lossy().replace('\\', r"\\");
        let mut text = String::from("Windows Registry Editor Version 5.00\r\n");
        for ext in EXTENSIONS.iter().flat_map(|(_, known)| *known) {
            let key = format!(
                r"HKEY_CURRENT_USER\Software\Classes\SystemFileAssociations\.{ext}\shell\LaxyToolbox"
            );
            text += &if on {
                format!(
                    "\r\n[{key}]\r\n@=\"Open in Laxy's Toolbox\"\r\n\"Icon\"=\"\\\"{app}\\\",0\"\r\n\
                     \r\n[{key}\\command]\r\n@=\"\\\"{app}\\\" \\\"%1\\\"\"\r\n"
                )
            } else {
                format!("\r\n[-{key}]\r\n")
            };
        }
        text
    }

    pub fn set_right_click(app: &Path, on: bool) -> std::io::Result<()> {
        let folder = Scratch::new(&std::env::temp_dir())?;
        let file = folder.0.join("menu.reg");
        // The format wants UTF-16 with a mark in front.
        let text = registry(app, on);
        let text: Vec<u8> = "\u{feff}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&file, text)?;
        let done = command("reg").arg("import").arg(&file).output()?;
        if done.status.success() { Ok(()) } else { Err(std::io::ErrorKind::Other.into()) }
    }
}
