# Changelog

Every release, newest first. Download the app from the
[releases page](https://github.com/Laxy-VR/LaxyToolbox/releases).

## v2.1.0 · 2026-12-24

### Compress
- **Put text, pictures and blur on a video.** Hide a face or a name, or put your
  own name in a corner, with the mouse and for as long as you want. Every video
  has its own, or all of them get the same.
- **A volume slider,** for clips that are too quiet or too loud.

### Audio
- **An editor with tracks.** Open it with **Editor** in the Audio tool. Move,
  trim, split and fade clips, let them crossfade, change their speed with or
  without the pitch, and hear all of it while you work.
- **24 effects** for every track and for the whole mix, each with its own
  sliders: two equalizers, compressors, a gate, a limiter, denoise, de-hum,
  delay, reverb, pitch, distortion and more. Presets to start from.

### Images
- **Edit a photo before you convert it.** Put text, stickers and blur on it with
  the mouse, just like on a GIF, and caption bars above and below. Each photo has
  its own, or all of them get the same.
- **Any size in pixels,** round corners, a border, and denoise for photos made
  in the dark.
- **Copy the picture itself.** A new button on a finished picture lets you paste
  it straight into a chat or a document. Handy for WebP and AVIF, which not every
  program opens.

### Everywhere
- **Straighten** in the crop window, for photos, videos and GIFs.
- **Every start is a clean one.** The tools begin with their usual settings, and
  presets are how you keep your own. The settings page is still remembered.
- **Faster.** Pictures and songs are converted a few at a time, about four times
  as fast for a folder of photos. AVIF takes a tenth of the time for the same
  quality and size, and the preview of a photo is there in half the time.

### Fixed
- **Strip metadata did nothing for a PNG.** The camera, the date and the place
  where a photo was taken stayed in the file. If you shared a PNG that was made
  with this option in v2.0.0, make it again. JPEG, WebP and AVIF were fine.
- A video that was cropped small could be made **larger** again by a size limit
  or a picked resolution. Resolution now only ever makes a video smaller, and
  the predicted size knows about the crop.
- A download with a name like "www.f1.com highlights" was thrown away when it was
  finished.
- Pictures with something like "%20d" in their name got another name, or failed.
- When the subtitle file was gone, the video was made without subtitles. Now it
  says so.
- Joined files with a mono sound, like most microphones, came out a bit softer.
- Hundreds of photos in the GIF tool made the window freeze.
- Windows: the taskbar showed an empty icon until you clicked the window.

## v2.0.0 · 2026-12-24

**A new app, built from the ground up in Rust.** Everything version 1 could do
is still here, with a new look. Your settings and presets carry over, and the
update button in version 1 installs it.

### New everywhere
- **See what you are making.** Compress and Images show the original and the
  result side by side with a line to drag, made for real with your settings.
  Compress has a film strip and Audio a waveform, both with handles to trim.
- **Join files into one,** and keep several parts of one file.
- **Trim, clip and crop belong to one file** now, with a switch to share the
  trim and clip between all of them.
- **Any color** for the app instead of six, and a real settings page: text
  size, what to do when a name is taken, what happens when a batch is done,
  the preview, and more.
- **Open in Laxy's Toolbox** in the right-click menu of your file manager, if
  you turn it on. Files go to the window that is already open.
- Finished files only appear when they are complete, so a cancel or an error
  leaves nothing behind and never costs an older file.

### GIF
- **An editor.** Put text, pictures, stickers and blur on a loop with the
  mouse, turn and resize them, and choose when each one shows. Caption bars go
  above and below the picture. The loop plays while you work, with its real
  size in bytes.
- **A new GIF encoder,** made for this app: files are 12 to 31% smaller than
  with ffmpeg and gifsicle at about the same quality. One **Quality** slider
  replaces Lossy.
- **Limit** makes it fit under a size, like 256 KB for a Discord emote.
- Photos become one GIF, clips join with a crossfade, and **Seamless** fades
  the end into the start.
- Pause at the end, fades, how often it plays, round corners, border,
  see-through background.
- Save as APNG or as separate PNG files, next to GIF, WebP and MP4.

### Colors, for GIFs and images
- Thirteen looks, sliders from brightness to hue, a color of their own for the
  dark and the light parts, sharpness, dark corners, and `.cube` LUTs.

### Compress
- **Target size** can lower the resolution by itself when the limit is tight,
  and tries again when a file lands over the limit.
- **Better size predictions.** They now look at how compressed a video already
  is. Such a video is no longer blown up towards a size limit either.
- Audio tracks show the names that OBS gave them.
- Presets follow Discord's current limits: 20 MB, and 1 GB with Nitro.
- Subtitles stay in step when you burn them into a trimmed video.

### Download
- The app now brings the helper that yt-dlp needs for YouTube (QuickJS-ng,
  2 MB).

### Good to know
- **A smaller download:** about 80 MB, where it was 130. The first start
  unpacks ffmpeg once, so later starts don't have to.
- **NVIDIA encoding needs driver 610 or newer,** because of ffmpeg 9.1. GTX 900
  and GTX 10 cards can't run that driver, so there the app uses the CPU and
  says why. In return, AV1 on NVIDIA cards also works on Linux now.
- Copying and pasting files on Linux no longer needs wl-clipboard or xclip.

## v1.8.0 · 2026-10-04
- **New: a Linux version.** Every release now also has
  `Laxy.Toolbox-x86_64.AppImage`: one file, like the exe, with ffmpeg
  inside. It runs on 64 bit Linux from about 2022 on (Ubuntu 22.04, Debian
  12, Fedora 36 and newer), on Wayland and X11, and updates itself from the
  app the same way the exe does.
- Everything works the same on Linux, including NVIDIA GPU encoding (H.265
  and H.264; AV1 runs on the CPU there), the brand fonts, and drag and drop.
  Linux specifics:
  - **Open output folder** and double click use your file manager, and
    **Show in folder** highlights the file (Dolphin, Nautilus, and others).
  - The Download tab fetches yt-dlp's own Linux build.
  - While a batch runs, the PC is kept from going to sleep through systemd.
  - **Copy file** and pasting copied files need wl-clipboard (Wayland) or
    xclip (X11); the app says so when they're missing.
  - Settings live in `~/.config/LaxyToolbox/`, the downloader and logs in
    `~/.local/share/LaxyToolbox/`.
- Nothing changes on Windows.

## v1.7.2 · 2026-09-13
- **Fixed: JPEG photos showed no thumbnail** in the queue and no preview on
  the Images tab, and **Crop this file** on a JPEG said it could not read a
  frame.

## v1.7.1 · 2026-09-13
- **Fixed: converting a photo could replace the original.** A camera file
  like `IMG_0001.JPG` converted to JPEG in its own folder was written over
  itself (Windows treats `.JPG` and `.jpg` as the same file). Outputs now
  always avoid every queued source file, whatever the letter case.
- **Fixed: Target size and Split to fit (H.265 on CPU) left `x265_2pass.log`
  files** in whatever folder the app was started from, and failed outright
  when that folder was read only.
- **Fixed: cropping portrait phone videos.** Videos stored sideways with a
  rotation flag (iPhone portrait clips) now report their real shape, so the
  crop box, resolution menu, and size estimates all work on them.
- **Fixed: cancelling a download really stops it**, even mid merge, and its
  partial files are cleaned up. Downloads now finish in a private folder
  first, so files from a browser or another job in the same folder are never
  mistaken for the download.
- **Fixed: a download of the downloader or an update that got cut off** is
  now caught and retried, instead of breaking downloads (or the app) until
  reinstalled. The downloader is also checked against its published checksum.
- **Fixed: Remove black bars** did nothing for file names with Chinese,
  Japanese, or similar characters.
- **Mix all tracks keeps each track at its recorded volume** instead of
  halving them.
- Output files are named after the codec actually used (`_h265`, `_av1`,
  `_h264`).
- Clearer error messages for a missing subtitle file or a crop that does not
  fit, the size notes now account for trim and speed, the crop dialog and
  Save a frame no longer freeze the window, and the window reopens on screen
  after unplugging a monitor.
- Sturdier behind the scenes: an unexpected error can no longer freeze the
  window or leave a batch stuck running (details go to `errors.log` in
  `%LOCALAPPDATA%\LaxyCompressor`), settings are saved safely, and files
  can't be added mid batch.

## v1.7.0 · 2026-07-18
- **The app updates itself.** Clicking the update notice in the header now
  downloads the new version (verified against GitHub's checksum), installs
  it, and restarts, instead of sending you to the release page. If
  anything goes wrong the old version stays untouched and the release page
  opens as before.

## v1.6.0 · 2026-07-18
- **AMD and Intel GPU encoding.** The Hardware menu now offers NVIDIA
  (NVENC), AMD (AMF), and Intel (QSV) graphics cards for H.265, AV1, and
  H.264. Like before, a vendor is only listed after a real one second test
  encode proves it works on your machine, so the menu never offers a GPU
  that would fail mid batch.
- **Trim each file separately**: right click · **Trim this file** for a
  dialog with a range slider and live first/last frame previews. A per file
  trim wins over the shared Trim fields, so every file in a batch can keep
  its own range. Works for audio files too. Trimmed rows show a ✂ badge.
- **Crop by drawing a box**: right click · **Crop this file** shows a real
  frame; drag a rectangle over the part to keep. Wins over the Crop menu,
  works on images too, and also applies to GIFs made from that file.
  Cropped rows show a ◱ badge.
- **Paste into the queue**: Ctrl+V adds files copied in Explorer (or
  anywhere) straight to the queue, and a copied link jumps to the Download
  tab ready to go.
- **Speed**: play videos at 0.25x to 4x (in Advanced), with audio re-timed,
  subtitles kept in sync, and size targets aware of the new length. The
  Audio tab gets its own Speed for voice recordings.
- **Audio track choice**: files with several audio tracks (OBS recordings
  with game and mic kept separate) can keep one track or **mix them all
  into one**, when compressing and when extracting audio. The menu only
  appears when a queued file actually has more than one track.
- **Audio tab: lossless options and trim.** **Copy original** extracts the
  audio untouched (instant, zero quality loss, extension follows the source
  codec), plus **Opus** (smallest), **FLAC**, and **WAV** outputs, and the
  Trim fields now work on this tab.
- **Images: iPhone HEIC input, PNG output, and a size cap.** HEIC/HEIF
  photos convert like any other image. **Max size** re-tries down a quality
  ladder (then shrinks) until the file fits under Discord style limits
  (256 KB emoji, 512 KB sticker). **Rotate** joins the Images tab, and
  transparent images now flatten onto **white** for JPEG/AVIF instead of
  black (WebP and PNG keep transparency).
- **Denoise** (in Advanced): Light and Medium options that soften film
  grain and sensor noise. Grainy footage compresses dramatically better
  with Light on, so files come out smaller too.
- **Test a 5s sample** (in Advanced): encodes five seconds from the middle
  of the selected video with the current settings and opens it in your
  player, so you can judge quality before committing to a long encode.
- **Automatic deinterlacing**: interlaced sources (old TV captures, some
  camcorders) are detected during analysis and deinterlaced before
  encoding, on every tab including GIF. No setting needed.

## v1.5.0 · 2026-07-16
- **GIF size control**: a Size menu on the GIF tab caps the output height
  (Max 480p by default, 240p to 720p, never upscales a smaller source), or
  pick **Custom…** and type exact pixel width × height. Leave one side blank
  to keep the shape; typed sizes may deliberately upscale (a 128×128 emote
  from a small clip, for example). Loops no longer silently inherit the
  Compress tab's Resolution setting.
- **Copy file** in the queue's right click menu puts the finished output on
  the clipboard as a real file, so Ctrl+V pastes it straight into Discord,
  Explorer, and most chat apps.
- **Save a frame** in the right click menu grabs a full resolution PNG at
  any time you type (seconds or mm:ss), saved next to the source.
- **Boost quiet audio**: a new choice in the Audio menu that lifts a too
  quiet mic to a normal loudness while compressing.
- **Trim previews**: the Compress trim now shows the first and last frame of
  what you're keeping, updating live as you drag the slider or type times.
- **Crop** (in Advanced): **Remove black bars** measures each file and cuts
  the bars off automatically, **Vertical 9:16** crops the center for
  Shorts/TikTok, **Square 1:1** for thumbnails.
- The MP4 loop format no longer fails on odd sized sources (window captures).

## v1.4.2 · 2026-07-13
- The window now opens wide enough for the GIF tab's preview thumbnails and
  new controls; the width is measured from the widest tab at startup instead
  of a fixed size, so nothing clips off the right edge.

## v1.4.1 · 2026-07-13
- **Target size no longer inflates small videos.** A video that already fits
  under the limit at full quality is now encoded at constant quality with the
  limit as a safety ceiling, landing as far below the cap as the content
  allows (a 24 MB test clip with a 500 MB target now comes out at 0.2 MB
  instead of ballooning). Tight targets keep the precise 2 pass fitting, and
  the note under the settings says which will happen.
- Fixed the trim/clip sliders being stuck at a tiny range when a file was
  clicked before its analysis finished; they are also inert until a video is
  selected instead of writing meaningless times.

## v1.4.0 · 2026-07-13
- **Lossy GIF compression** (the ezgif trick): a new Lossy option on the GIF
  tab runs gifsicle after the encode, typically making GIFs 30 to 60% smaller
  for barely visible artifacts. Light / Medium / Strong levels.
- **Skip still frames**: drops frames where nothing moved (screen recordings
  shrink a lot). Timing is preserved.
- gifsicle 1.95 is bundled into the exe like ffmpeg, pinned and checksum
  verified in CI, credited in THIRD_PARTY.md.

## v1.3.3 · 2026-07-13
- Opening the **Advanced** section now grows the window to fit, so the trim
  controls and the Save to row no longer get pushed out of view.
- **App settings moved into the main window**: the gear button now swaps the
  middle of the window for the settings panel (accent colors and About)
  instead of opening a separate window. Escape or Close brings the app back.

## v1.3.2 · 2026-07-12
- Theme changes now apply **instantly**, no restart: the app rebuilds its
  interface in place, keeping the queue, thumbnails, selection, and every
  setting exactly as they were.
- New **About section** in the app settings (gear button): version, a link to
  the project, and credits to FFmpeg, yt-dlp, CustomTkinter, TkinterDnD2,
  Pillow, and the bundled fonts.

## v1.3.1 · 2026-07-12
- Fixed errors when switching themes ("failed to remove temporary directory",
  "failed to start embedded python interpreter"): the restarted copy was
  sharing the old one's unpacked files, which vanished when the old copy
  closed. Each restart now unpacks its own independent copy.

## v1.3.0 · 2026-07-12
- **Pick your accent color**: the new gear button offers Purple (classic),
  Blue, Green, Teal, Rose, and Amber. The whole app restyles on restart,
  including the dark backgrounds, surfaces, borders, and text, which are
  subtly tinted to follow the chosen accent instead of staying purple.
- **Two-handle range sliders**: drag start AND end handles to pick the GIF
  clip or the trim range visually; the text fields stay in sync both ways.
- **Times accept mm:ss everywhere**: type 1:30 instead of 90 in any trim or
  clip field (plain seconds still work).
- **Simpler Compress tab**: speed preset, frame rate, rotate, and subtitles
  now live behind an Advanced toggle, leaving the essentials up front.
- **Drag rows to reorder** the queue with the mouse (Alt+Up/Down still works).
- **Real taskbar progress**: the green fill on the taskbar button now shows
  batch progress while the app is minimized.
- Failed rows explain what went wrong when you hover them, instead of only
  when selected.
- The status bar shows the estimated total output size of the whole batch,
  and mentions when settings were auto-tuned from your file.

## v1.2.1 · 2026-07-12
- Fixed GIF clips coming out wrong in v1.2.0: the clip length was applied to
  the OUTPUT instead of the input, so boomerang lost its bounce, speed
  covered the wrong part of the video, reverse played the wrong seconds, and
  a short GIF from a long video sat at 0% while the whole source was read.
  Clips are now trimmed before any effect runs, which also makes GIF creation
  from long videos much faster.
- 2x speed now actually halves the frame count (smaller files), instead of
  producing a double frame rate GIF.

## v1.2.0 · 2026-07-12
- **GIF studio**: the GIF tab can now save loops as classic GIF, **animated
  WebP** (much smaller at better quality), or a silent **MP4 loop** (smallest).
  New scrubber slider with live previews of the clip's first AND last frame,
  playback speed (0.25x to 4x), direction (forward, reverse, **boomerang**),
  and a palette size choice (256/128/64 colors) for smaller GIFs.
- **Rotate/flip** on the Compress tab for sideways phone videos.
- **Burn in subtitles**: auto finds a matching .srt/.ass/.vtt next to each
  video (or pick a file) and burns it into the picture.
- **Normalize volume** option on the Audio tab.
- **Strip metadata** option on the Images tab (EXIF, GPS) for safer sharing.
- Every ready file in the queue now shows a rough **predicted output size**
  that updates live as you change settings.
- Fixed: closing the app mid encode or mid download no longer leaves ffmpeg
  or yt-dlp running invisibly in the background; partial output files are
  cleaned up too.
- Fixed: videos with non ASCII names (Japanese, Korean, accented characters,
  common in downloaded titles) could fail to encode with a decoding error.
- The app now warns before replacing files that already exist in the output
  folder (from an earlier run, for example).
- "Reveal in folder" now opens Explorer with the file highlighted instead of
  just opening the folder.
- Settings are saved after every finished batch, not only on a clean exit.
- Under the hood: CI verifies the bundled ffmpeg download against a pinned
  checksum, real ffmpeg smoke tests run on every push, job planning moved to
  its own tested module, Pillow/tkinterdnd2 are properly pinned, and the
  2,300 line app.py was split into seven focused gui modules (build, queue,
  downloads, notes, settings, run, config).

## v1.1.0 · 2026-07-11
- Renamed to **Laxy's Toolbox**, since it now does far more than compress.
- **Setting presets**: one-click bundles (Discord under 500 MB, Discord under
  10 MB, top quality archive, smallest file with AV1), plus save your own
  named presets and reload them any time.
- **Tooltips** on the settings that a newcomer won't know (codec, quality,
  speed, audio, resolution, cookies, GPU), in plain language.
- **Queue thumbnails**: each row shows a small preview frame of the file.
- **Gentler error messages**: a failed job now explains what went wrong in one
  plain sentence (disk full, file in use, no internet, private or age
  restricted video, format not available, and more) instead of a raw log line.
- **Playlist downloads**: a Whole playlist toggle on the Download tab grabs
  every video a link points to, adding each to the queue as it finishes.
- **Queue tidying**: a Clear finished button removes completed rows, and you
  can reorder the queue with Move up / Move down (or Alt+Up / Alt+Down).

## v1.0.5 · 2026-07-11
- Fixed downloads being stuck at 360p on machines without ffmpeg installed:
  yt-dlp needs ffmpeg to merge HD video and audio streams, and it could not
  see the copy bundled inside the app. Downloads now always use the bundled
  ffmpeg, independent of what is installed on the machine.

## v1.0.4 · 2026-07-11
- New Cookies option on the Download tab: borrow a browser's logged in
  session (Firefox, Edge, or Chrome) for sites that withhold HD formats or
  require login. The low quality warning now points at it.

## v1.0.3 · 2026-07-11
- Small screen support: the bottom bar (progress and action buttons) is now
  pinned and always visible, and the middle section scrolls when the screen
  is too short for it (small laptops, high DPI scaling).

## v1.0.2 · 2026-07-11
- Fixed release packaging: CI now bundles the full ffmpeg build pinned to
  7.1.1 (v1.0 lacked CPU AV1 encoding; v1.0.1 shipped ffmpeg 8.1.2 whose
  NVENC requires NVIDIA driver 610+ and broke GPU encoding on most machines).
- GPU encoding is now verified with a real test encode before the GPU option
  is offered, so machines with AMD/Intel GPUs or old NVIDIA drivers fall back
  to CPU cleanly instead of failing.

## v1.0.1 · 2026-07-11 (withdrawn)
- Release packaging attempt; shipped an ffmpeg whose NVENC required a newer
  NVIDIA driver than most machines have. Replaced by v1.0.2.

## v1.0 · 2026-07-11 (withdrawn)
- First public release of Laxy's Compressor: batch video compression
  (H.265/AV1/H.264 on CPU or NVIDIA GPU · best quality, target size, split to
  fit · trim and lossless cut · HDR aware), GIF maker with live preview,
  image conversion (WebP/AVIF/JPEG), audio extraction (MP3/M4A), and link
  downloads via self updating yt-dlp. Self contained exe with bundled ffmpeg
  and brand fonts, in app update notifications.
