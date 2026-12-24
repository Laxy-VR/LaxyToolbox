# Development notes

How the app is put together, how to work on it, and the lessons that cost time
to learn.

**Contents:** [Getting started](#getting-started) ·
[How it is put together](#how-it-is-put-together) ·
[Adding something](#adding-something) · [Testing](#testing) ·
[Releasing](#releasing) · [Lessons](#lessons)

## Getting started

You need a recent stable Rust (edition 2024), and on Linux the usual build
tools (a C compiler, cmake and pkg-config) and the headers of ALSA
(`alsa-lib-devel` on Fedora, `libasound2-dev` on Ubuntu).

```bash
./tools.sh                               # ffmpeg, ffprobe and qjs, pinned, into tools/linux
export PATH="$PWD/tools/linux/bin:$PATH" # a run from source takes them from PATH
cargo run --release                      # the app
cargo clippy --all-targets               # has to stay clean
cargo test                               # everything, about a minute
```

- **Use the tools from `tools.sh`.** ffmpeg packages of distributions are often
  stripped down: Fedora's `ffmpeg-free` has no x264 or x265.
- A run from source keeps its own settings (`config.dev.json`, or
  `.laxy_compressor.dev.json` on Windows), so it never touches those of the
  installed app.
- **Windows from Linux,** with
  [cargo-xwin](https://github.com/rust-cross/cargo-xwin): `cargo xwin clippy
  --all-targets --target x86_64-pc-windows-msvc` checks it, and `./package.sh
  windows` builds the exe. Wine runs it when Proton's `d3d12.dll`,
  `d3d12core.dll` and `dxgi.dll` and Microsoft's `d3dcompiler_47.dll` lie next to
  it.
- `assets/icon.py` draws the icon (needs Pillow).

## How it is put together

Two crates, and the dependency only goes one way:

```mermaid
flowchart LR
    subgraph app["crates/app · the window"]
        screen --> state[app]
        stage --> state
        loops --> state
        tools["tools/*"] --> state
        state --> work[work: threads]
    end
    subgraph core["crates/core · no interface at all"]
        convert --> plan
        plan --> gif & layers & estimate
        gif --> gifenc & layers & grade
        convert --> run
        download --> run
    end
    work --> core
    run --> ffmpeg([ffmpeg])
    run --> ytdlp([yt-dlp])
```

### `crates/core`: what the app knows about media

| Module | What it does |
|---|---|
| `options` | Every menu, as an enum with labels. **The labels are stored in presets**, so changing one drops that choice for everybody who saved it. |
| `settings` | One struct for every control. The window edits it, the planner reads it, and it is the format of a preset. |
| `config` | What is remembered between runs: preferences and presets, not the settings of the tools. Shares its file with version 1. |
| `media` | What kind of file something is, and what ffprobe says about it. |
| `plan` | One file plus the settings gives the commands to run (`Plan`: one or more attempts, each a list of stages), and the names of the results. Runs nothing itself. |
| `gif` | The same for loops and pictures. |
| `layers` | Text, pictures and covers as ffmpeg filters, for loops, pictures and videos. |
| `mix`, `effects` | The project of the audio editor as one ffmpeg graph, and the table of effects. |
| `gifenc` | The GIF encoder. ffmpeg sends it full color frames. |
| `grade` | Color grading as ffmpeg filters, for loops and pictures. |
| `estimate`, `notes` | Predicted sizes, bitrates for a limit, and the line of advice. |
| `convert`, `run` | Runs a plan: progress, cancel, later attempts, and moving the result into place. |
| `download`, `fetch`, `update` | yt-dlp, checked downloads, and replacing the app with a newer one. |
| `errors` | Turns messages of ffmpeg and yt-dlp into a sentence somebody can act on. |
| `handoff` | Files for a window that is already open. |
| `tools` | Finds the bundled programs, tests graphics cards, says where data goes. |

### `crates/app`: the window

| Module | What it does |
|---|---|
| `app` | What the app knows and does. |
| `screen` | Draws the window: sidebar, queue, settings, bottom bar, questions. |
| `stage` | Above the queue: before and after, the film strip, the waveform. |
| `loops` | The editor of layers: on a playing loop, on a picture, and on one moment of a video. |
| `mixer`, `rack`, `player` | The audio editor: tracks, the effects on them, and playing the mix. |
| `tools/*` | One file for each tool: its name, icon, which files it takes, its settings. |
| `widgets`, `theme` | Controls that egui doesn't have, and colors, fonts and icons. |
| `work` | Background threads. |
| `bundle` | The programs inside the packaged app. |
| `desktop` | Taskbar progress, notifications, sound, the right-click menu. |

### Threads

egui draws the whole window again on every frame, so nothing slow may happen
there. Long work runs on threads in `work`, which **never touch the app**. They
send a `Msg`, ask for a repaint, and `App::handle` deals with it on the next
frame. A batch gets a copy of the settings when it starts, so changing them
halfway changes nothing. Videos and GIFs go one by one, because each of them
uses the whole processor. Pictures and songs go four at a time.

### The previews

- `work::Redo` starts work over when what it is about changes, after it has
  been still for a moment (a slider that is dragged changes sixty times a
  second). Every run has a number that is never used twice, so a late result
  can't end up with the wrong file.
- The preview is **the real thing**: Compress encodes a second of the video (two
  with a size limit), Images and GIF make the whole file. That is why those two
  can show the real size.
- In the GIF editor, layers are drawn live by egui while you drag them, over a
  backdrop without layers. When it is quiet, the real file replaces that. Text
  comes from libass both times, so it looks the same. Blur is only imitated
  live.
- **On a video** the editor shows one moment (`plan::still`), not a real encode;
  *Compare* does that. Layers on a video are timed by the **clock of the file as it
  was**, so a trim, a split or another speed doesn't move them. Those on a loop
  follow the finished loop. That is why `Cut` keeps the two apart.

### Where data lives

| What | Windows | Linux |
|---|---|---|
| Preferences, presets | `~\.laxy_compressor.json` | `~/.config/LaxyToolbox/config.json` |
| yt-dlp, `last_download.log`, `errors.log` | `%LOCALAPPDATA%\LaxyCompressor\` | `~/.local/share/LaxyToolbox/` |
| Work in progress (`.laxy_*`) | next to where the result goes | the same |

The first two are the places version 1 used. Values in the first file that
this version doesn't know are written back untouched.

## Adding something

- **A choice in a menu:** add it to the enum in `options`. The compiler then
  points at every place that has to know.
- **A setting:** add a field to `Settings` (with a default), use it in `plan` or
  `gif`, and show it in the file of the tool. Saving, presets and the preview
  follow by themselves.
- **A tool:** write `crates/app/src/tools/<name>.rs` with a `PAGE`, list it in
  `options::Tool` and in `tools::page`, and teach `plan` what it makes.
- **A look or a color slider:** `grade`, and `tools::colors` for the control.

## Testing

- **Unit tests** sit in the modules: commands, planning, sizes, settings of
  version 1, updating.
- **`crates/core/tests/real.rs`** makes real files with ffmpeg and looks at
  what came out.
- **`crates/app/src/tests.rs`** drives the real window without a screen: it
  clicks, types, drags and waits for results. These tests skip themselves
  without ffmpeg.
- **Pictures of every screen,** to look at after a change:
  `SHOTS=<folder> MEDIA=<folder with some files> cargo test shots`. The ones in
  `docs/` come from `shots_for_the_readme`, with a clip of *Big Buck Bunny* in
  the media folder.
- **By hand:** `cargo run -p laxy-core --example try` for things that need the
  internet, a graphics card or odd files. `cargo test real_desktop -- --ignored`
  shows a real notification and writes real menu files (set `XDG_DATA_HOME` to
  a folder for it).
- **Against version 1:** `--example plan` reads cases as JSON and prints the
  commands. That is how the planner was compared with the Python code on
  thousands of random settings.
- Tests don't cover the real window (graphics driver, dropping files, the
  desktop), so start the real program too before a release.

## Releasing

These can't change, because installed copies update with them, version 1 too:
- Tags look like `v2.0.0`. The version itself is in `Cargo.toml`.
- A release has **`Laxy.Toolbox.exe`**, one file that needs nothing else (v1
  installs the first `.exe` it finds), and
  **`Laxy.Toolbox-x86_64.AppImage`**. GitHub adds the SHA256 digests that the
  updater checks.

`./package.sh` (or `./package.sh windows`) builds that file into `dist/`:
1. `tools.sh` fetches the pinned programs.
2. With the feature `bundle`, `crates/app/build.rs` packs them into the app
   (200 MB becomes 57).
3. At the first start `bundle.rs` unpacks them into the folder for yt-dlp and
   the logs, under a name that changes with their content. Other `tools-` folders
   there are from earlier versions and get removed.
4. On Linux it becomes an AppImage, which is only that program with an icon.

`--selftest` unpacks and tries the programs without a window.

**GitHub Actions** (`.github/workflows/ci.yml`) lints, tests, packages and
starts the app on Windows and on Ubuntu 22.04 for every push. Both files and a
picture of the open window are kept with the run for testers. **A tag that starts
with `v` publishes a release** with both files and that part of the changelog. A
tag like `v2.0.0-beta.1` becomes a pre-release: nobody is offered it as an
update, but whoever has it is offered the real one.

Before a release:
1. Set the version in `Cargo.toml` (and run `cargo check`, for `Cargo.lock`), and
   give the *unreleased* part of the changelog its date.
2. When packages changed: `python3 assets/licenses.py`.
3. Make the pictures in `docs/` again: they show the version number.
4. Push, and try the two files of that run on Windows and Linux.
5. Tag that commit and push the tag.

## Lessons

### The audio editor

- **What plays is what is exported:** `Project::recipe` makes one graph for both.
  When it changes, ffmpeg makes the whole mix again and the old one plays on
  until the new one has passed that moment.
- **Filters can be late.** `afftdn` is 25 ms, `alimiter` 5 ms without
  `latency=1`. The test `every_effect_works_from_end_to_end` catches that, and
  values at the ends of a slider that ffmpeg refuses.
- ffmpeg makes mono 3 dB softer when it becomes stereo, so mono goes through
  `pan`.
- `adeclick` below a threshold of about 1.8 takes a hundred times as long.
- Count in samples, not seconds: that is why a split can't be heard.
- The sound device runs ahead of what is heard, 170 ms with PipeWire.

### ffmpeg

- **The version is pinned** in `tools.sh`, with checksums. Only pin the last
  BtbN build of a month: those stay for about two years, the daily ones are gone
  within weeks. ffmpeg 9.1 needs NVIDIA driver 610 or newer for NVENC; that was
  a choice, and the app explains it when a driver is too old.
- **Trim on the input side:** `-ss` and `-t` go before `-i`. After it, `-t` caps
  the output, which breaks everything that stretches time.
- **Never seek in a still image.** ffmpeg then writes nothing and reports
  success, and ffprobe gives a JPEG a duration, so you can't tell.
- **Order of filters:** deinterlace first, crop before anything heavy, denoise
  before scaling, subtitles before a speed change, `fps` after it, and
  `mpdecimate` after `fps`.
- **Subtitle paths are parsed twice,** so they need two levels of escaping and
  no quotes.
- **`amix` needs `normalize=0`,** or two tracks come out at half volume.
- **x265 ignores `-passlogfile`** and writes in the working folder; the path
  goes into `-x265-params stats=`.
- **H.265 in an MP4 needs `-tag:v hvc1`,** or Apple devices refuse it.
- **An encoder that is in ffmpeg may still not work.** Only a real test encode
  says what a graphics card can do, for every codec apart.
- **iPhone photos are a grid of tiles** in one stream group. Read as a normal
  stream you get a single tile.
- **`-map_metadata -1` leaves the EXIF in a PNG,** with the place where a photo
  was taken: it travels with the frame. `sidedata=mode=delete:type=31` takes it
  out; 9.1 has no name for that number, so check it when ffmpeg changes. The
  test `a_stripped_picture_says_nothing_about_itself` does.
- **A picture is a loop of one frame** (`as_loop` in `gif`), so whatever can be
  put on a GIF works on a photo too.
- **`colorbalance` does nothing to gray.** Tints use a curve for each channel.
- **Many color filters forget transparency.** `grade::keep_clear` puts it back.
- **`palettegen stats_mode=diff` forgets what stands still,** such as stickers
  and photos. Only use it for a plain clip.
- WebP `compression_level 6` takes four times as long for 1% less as soon as
  something is see-through.

### Sizes

- **A limit never inflates.** When there is room, a video is encoded at constant
  quality with the limit as a ceiling, and only a result that still lands over
  it is made again with an exact bitrate.
- **How much a video needs depends on what is in it.** `needed_kbps` reads that
  from the bitrate of the source. It was fitted on two films, so a prediction
  can still be half too high.
- How strong each attempt is for a loop with a limit was measured too. When you
  change the encoder, measure again (`share` in `gifenc`, `levels` in `gif`).

### The GIF encoder

- Picks colors in OKLab with the original at hand, and does the LZW itself, so
  it can take the color that makes the longest repeat among those that look
  right.
- A pixel may only stay the same from frame to frame if a small square around it
  is right on average as well, or slow changes leave ghosts.
- A delay under 2 hundredths of a second is played as 10 by most players.
- It is far too slow without optimization, which is why `laxy-core` has
  `opt-level = 2` in development builds.

### The window

- **Linux always uses X11** (through XWayland): winit can't receive dropped
  files on Wayland. Leaving out eframe's `wayland` feature isn't enough, because
  `accesskit_winit` turns it on again, so `main.rs` picks X11.
- **egui drops a paste when the clipboard holds files,** so those keys are
  handled in `raw_input_hook`.
- **A graphics card limits the size of a texture.** Previews are read smaller
  than that, and the zoom button says what you really see.
- Never take the lock of a `Context` inside `ui.input(|i| ...)`: that hangs.

- **Windows draws with DirectX 12, Linux with OpenGL.** Without a graphics driver
  Windows has no usable OpenGL, and the app would vanish at the start: in virtual
  machines and over remote desktop.
- **Linux taskbars know a window by the name of its program,** so `AppRun` in the
  AppImage starts one that is called `laxy-toolbox`.

### Files and processes

- **Results appear only when they are finished.** Everything is written in a
  folder next to the destination and moved into place.
- **End the whole group.** yt-dlp starts itself again and then starts ffmpeg, so
  ending only the process you know leaves the work running.
- **Windows can't lock a file that was opened only to append.** Open it to read as
  well. Wine doesn't mind, so only a test on real Windows shows it.
- **Windows ignores upper and lower case,** so `IMG.JPG` to `IMG.jpg` is the
  same file. Compare with `plan::path_key`.
- **Check what you download before you run it.** A dropped connection just ends
  early.
- **yt-dlp** needs `--ignore-config` (somebody's own settings would steer the
  app), the place of ffmpeg, and a fresh version: sites quietly give old ones
  worse quality.
