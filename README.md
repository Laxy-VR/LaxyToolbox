# Laxy's Toolbox

Compress videos, make GIFs, convert images and audio, and download videos
from links, all in batches. One portable app for Windows and Linux: no
installer, and nothing else to set up.

![The GIF editor with a text on a clip](docs/gif.png)

## Download

### Windows

1. Get **`Laxy.Toolbox.exe`** from the
   [latest release](https://github.com/Laxy-VR/LaxyToolbox/releases/latest).
2. Put it anywhere (Desktop, Documents, a USB stick) and double click it.

Runs on 64 bit Windows 10 and 11.

> **Windows SmartScreen** may warn about an unknown app, because the exe is
> not code signed. Click **More info**, then **Run anyway**.
>
> **Antivirus:** some scanners flag unsigned apps with generic detections.
> The exe is built in the open by GitHub Actions from the tagged source, and
> the release page lists its SHA256 checksum, so you can confirm that your
> copy is the real one: run `Get-FileHash .\Laxy.Toolbox.exe` in PowerShell
> and compare.

### Linux

1. Get **`Laxy.Toolbox-x86_64.AppImage`** from the
   [latest release](https://github.com/Laxy-VR/LaxyToolbox/releases/latest).
2. Make it executable (in your file manager: Properties, then Permissions,
   then *Is executable*; or `chmod +x Laxy.Toolbox-x86_64.AppImage`) and
   double click it.

Runs on 64 bit Linux from about 2022 on (Ubuntu 22.04, Debian 12, Fedora 36
and newer), on Wayland (through XWayland) and X11. To check your download,
compare `sha256sum Laxy.Toolbox-x86_64.AppImage` with the checksum on the
release page.

### Graphics cards

A graphics card is optional. When one works, Compress offers it for much
faster encodes: NVIDIA, AMD or Intel, each only after a real test encode on
your computer. NVIDIA needs **driver 610 or newer**. GTX 900 and GTX 10
cards can't run that driver, so there the app uses the CPU, and says so.

### Updates

The app looks for a new version when it starts (you can turn that off).
Click the notice and it downloads the new version, checks it against the
published checksum, replaces itself, and starts again. Presets from version 1
carry over.

## The window

The tools are on the left, your files in the middle, and the settings of the
open tool on the right. Add files with the buttons, by dragging them in, or
with Ctrl+V. One queue holds videos, GIFs, images and audio together; every
tool works on the files it can use and leaves the rest alone.

**Above the queue you see what you are making:**

| Tool | What it shows |
|---|---|
| **Compress** | The original and the result side by side, with a line to drag between them. The result is a real piece, made with your settings. Under it is a film strip with handles to trim. With text or blur on the video it is an editor, to move that around. |
| **GIF** | The editor: the finished loop plays with its real size in bytes, and you place text, pictures and blur on it with the mouse. |
| **Images** | The original and the result side by side, with their real sizes, or the editor when there is something on the photo. |
| **Audio** | The waveform, with handles to trim. **Editor** opens the one with tracks. |

One button next to *Add files* hides or shows it, and the app remembers that.

![A video before and after, with the line between them](docs/compress.png)

## The tools

### Compress

**Three ways to decide on a size**
- **Best quality** reads the video, picks settings for a small file that
  looks the same, and predicts its size.
- **Target size** stays under a limit, such as 20 MB for Discord or 1 GB with
  Nitro. When the limit is too tight for the original resolution, it goes
  down to one that still looks sharp (you can turn that off). A video that
  already fits at full quality is never inflated to fill the limit.
- **Split to fit** cuts a long video into parts that each stay under the
  limit. Pick how many, or leave it on Auto.

**Codec:** H.265 (recommended), AV1 (smallest, for fairly modern devices) or
H.264 (plays on everything).

**Trim** with the handles on the film strip, or type the times. *Keep another
part* keeps several pieces of one video and puts them behind each other.
**Join all files into one** does that with the whole queue; files with
another shape get black bars. **Cut only** trims without re-encoding, which
is instant and lossless, but the cuts snap to the nearest keyframe.

**On the picture:** text in any font, pictures and stickers, and boxes that blur,
pixelate or cover something, like a face or a name. Drag them where you want
them, look around with the film strip, and choose from when until when each one
shows. A box stays where you put it, so for something that moves, use a few
behind each other.

**Volume** makes a quiet clip louder without crackling, or a loud one softer.

**Test 5 seconds** makes a sample from the middle and opens it.

**Under advanced:** encoding speed, frame rate, playback speed (0.25x to 4x),
crop (black bars, 9:16, 1:1, or a box that you draw and can turn), rotate or flip,
denoise, subtitles burned into the picture (.srt, .ass or .vtt), and which
audio track to keep, by the names OBS gave them, or all of them mixed.

**Handled for you:** interlaced video is deinterlaced, HDR and 10 bit stay as
they are in H.265 and AV1 and are tone mapped properly otherwise (also with text
or a picture on it, which would glare in HDR), and phone videos keep their shape.

### GIF

**The clip:** any part of a video, several parts behind each other, the whole
queue joined into one with a crossfade, or a set of photos that become one
GIF. Existing GIFs can be edited and made smaller too.

**On the picture:** text in any font on your computer, pictures, stickers and
other GIFs, and boxes that blur, pixelate or cover something. Drag them
around, resize and turn them, and choose when each one shows. There are also
caption bars, above and below the picture.

**Quality and size**
- One **Quality** slider. The app has its own GIF encoder, which compares
  every pixel with the original and leaves out only what you would not see.
  In our tests its files were 12 to 31% smaller than those of ffmpeg with
  gifsicle at about the same measured quality. It works best on film and
  animation.
- **Limit** makes it again until it fits, for example under 256 KB for a
  Discord emote or 512 KB for a sticker.
- **Size** as a maximum height, an emote or sticker size, or any width and
  height you type.

**Playback:** frame rate, speed, how often it plays, a pause at the end, fades
from and to black, and the direction: forward, reverse, boomerang, or
**seamless**, which fades the end into the start.

**Edges:** round corners, a border, and a see-through background (pick the
color from the picture).

**Save as** GIF, animated WebP (much smaller), a silent MP4 loop (smallest),
APNG (every color, soft edges), or every frame as a PNG.

### Images

Convert PNG, JPEG, WebP, BMP, TIFF, AVIF and iPhone HEIC photos to WebP,
AVIF, JPEG or PNG. Set a size limit and it lowers the quality, then the
size of the picture, until the file fits. Resize to any size, crop, straighten,
rotate, and strip the metadata (camera, date and GPS location) before you share a
photo. Transparency stays in WebP and PNG, and becomes white in JPEG and AVIF.

**On the picture:** text, stickers, blur and caption bars, just like on a GIF.
Every photo has its own, or all of them get the same, like your name in a corner.
Round corners, a border, and denoise for photos made in the dark are there too.

**Copy the picture itself** with the button on a finished one, and paste it
straight into a chat or a document.

![A photo with a text, round corners and a border](docs/images.png)

### Colors, for GIFs and images

Thirteen looks to start from (teal and orange, faded film, grayscale and
more), sliders for brightness, contrast, shadows, highlights, fade, warmth,
tint, saturation, hue and sharpness, a color of their own for the dark and
the light parts, dark corners, and **LUTs**: `.cube` files with a color style
from a video editor or the internet.

### Audio

Take the audio out of videos, or convert audio files, to MP3, M4A, Opus
(smallest), FLAC or WAV (lossless), or **Copy original** (the untouched
track, instantly). Trim, join, change the speed, pick or mix tracks, and even
out the volume.

**The editor** puts everything in the queue on tracks. Move, trim, split and fade
clips, let them crossfade, and change their speed with or without the pitch. Every
track, and the whole mix, can have effects: 24 of them, like equalizers,
compressors, a gate, a limiter, denoise, de-hum, delay, reverb and pitch, each with
its own sliders and presets to start from. You hear all of it while you work, and
**Export the mix** saves it in the format you picked.

![The audio editor with three tracks and effects](docs/audio.png)

### Download

Paste a link from YouTube, Twitter or most other sites. Pick a maximum
resolution, only the audio as MP3, or a whole playlist. If a site only gives
low quality or wants you to sign in, pick a browser under **Cookies** that
you are signed in with; only that browser's cookies are read, and only for
the download.

Downloads go to your **Save to** folder, or your Downloads folder when that
is empty, and join the queue. They are left as they are, because sites
already compress their videos. To do more with one, right click it and choose
**Use in the other tools**. Videos with DRM can't be downloaded.

## Around the queue

- Every file shows its **predicted size**, and the bar at the bottom the
  total, before you start.
- **Trim, clip and crop belong to one file.** *Same for every file* changes
  that for trim and clip.
- Finished files only appear when they are really finished: a cancel or an
  error leaves nothing behind and never costs you an older file.
- Progress also shows on the taskbar button. When a batch is done while you
  are doing something else, the app says so.
- **Every start is a clean one:** the tools begin with their usual settings.
  Save what you want to keep as a **preset**. A few for Discord and archiving
  are already there.
- Double click a finished file to open it. **Right click** to open it, show
  it in its folder, copy it (to paste into Discord, for example), or crop it.
- The picture button under the film strip saves the frame you see as a PNG.

### Settings

Any color for the app, the text size, what to do when a file name is taken
(ask, keep both, replace), what happens when a batch is done (show the files,
play a sound, a notification), the preview, a place in the right-click menu
of your file manager, and the look for updates. *Reset everything* puts it
all back, except your presets.

### Keyboard

| Keys | What they do |
|---|---|
| Ctrl+O | Add files |
| Ctrl+V | Add copied files, put a copied picture on what you are editing, or paste a link into Download |
| Enter | Start |
| Up, Down | Select another file |
| Alt+Up, Alt+Down | Move the file up or down (or drag it) |
| Delete | Remove the file from the queue |
| Left, Right | One step in time under a video or waveform, with Shift a second |
| I, O | Start and end of the trim, at the line |
| Esc | Close the settings |

With a text, picture or box selected, the arrows move it (Shift for bigger steps),
Delete removes it, and Esc lets go of it. In the GIF and audio editors Space plays
and pauses.

## Where your files go

Leave **Save to** empty to save each result next to its original, or pick a
folder for everything.

| Job | Name |
|---|---|
| Compress | `clip_h265.mp4`, `clip_av1.mp4` or `clip_h264.mp4` |
| Split to fit | `clip_part1_h265.mp4`, `clip_part2_h265.mp4`, … |
| Cut only | `clip_cut.mkv` (keeps the format) |
| GIF | `clip.gif`, `clip.webp`, `clip_loop.mp4`, `clip.png` (APNG) or the folder `clip_frames` |
| Images | `photo.webp`, `photo.avif`, `photo.jpg` or `photo.png` |
| Audio | `clip.mp3`, `.m4a`, `.ogg` (Opus), `.flac` or `.wav` |
| Several files in one | `_joined` after the name of the first, like `clip_joined_h265.mp4` |
| Download | the title of the video |

A file that would land on its own original gets `_laxy` in its name, and two
results with the same name get `_2`, `_3` and so on.

## Privacy

The app goes online for two things:
- **Updates:** at the start it asks GitHub for the latest release. It only
  downloads something when you say so.
- **Downloads:** the first time you use that tool it gets
  [yt-dlp](https://github.com/yt-dlp/yt-dlp) from its GitHub releases, checks
  it, and looks for a newer one about once a week. yt-dlp then talks to the
  site you download from.

There are no accounts, no analytics and no tracking.

| What | Windows | Linux |
|---|---|---|
| The settings page and presets | `%USERPROFILE%\.laxy_compressor.json` | `~/.config/LaxyToolbox/config.json` |
| ffmpeg (unpacked at the first start, about 200 MB), yt-dlp and the logs | `%LOCALAPPDATA%\LaxyCompressor\` | `~/.local/share/LaxyToolbox/` |

**To uninstall,** turn off the right-click menu in the settings if you used
it, delete the app, and those two if you want.

## Questions

- **The GPU option is missing.** The card or its driver failed the test
  encode, so the CPU does the work. For NVIDIA, update to driver 610 or
  newer.
- **Compressing a downloaded video makes it bigger.** It is already
  compressed about as far as it goes; the line under the settings says so.
  Compress your own recordings instead.
- **My GIF is still too big.** Set a **Limit** and the app finds the best
  that fits. By hand, a shorter clip, a lower height and fewer frames per
  second help most. WebP or an MP4 loop is far smaller than any GIF.
- **A download failed or came out in low quality.** The site probably doesn't
  trust your connection. Pick a browser under **Cookies**, or try again
  later. `last_download.log` has the whole story.
- **Updating failed.** Download the new version from the release page. It
  happens when the app sits in a folder it may not write to, such as Program
  Files.
- **It doesn't start, or closes by itself.** `errors.log` in the folder in the
  table above says why.
- **Something else went wrong.** Hover over the failed file for the reason.
  To report a bug, [open an issue](https://github.com/Laxy-VR/LaxyToolbox/issues)
  and attach `errors.log` from the folder in the table above.

## Building it yourself

The app is written in Rust with [egui](https://github.com/emilk/egui). See
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for the setup, the tests and how it
is put together, and [CHANGELOG.md](CHANGELOG.md) for the history.

## License

MIT, see [LICENSE](LICENSE). The app comes with software by others under its
own licenses, listed in [THIRD_PARTY.md](THIRD_PARTY.md).

The clip in the pictures above is from *Big Buck Bunny*, (c) Blender
Foundation, [peach.blender.org](https://peach.blender.org),
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
