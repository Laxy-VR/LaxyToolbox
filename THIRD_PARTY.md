# Third party software

Laxy's Toolbox itself is MIT licensed (see [LICENSE](LICENSE)). The Windows
exe and the Linux AppImage include or use the following software, each under
its own license.

The complete license texts are inside the app: *settings*, *about*, *made with*,
**Every license**. Those of the Rust packages are also in
[assets/LICENSES.txt](assets/LICENSES.txt).

## Bundled programs

Separate programs that the app runs. They are not linked into it.

| Software | License | Source |
|---|---|---|
| **FFmpeg** 9.1 (`ffmpeg`, `ffprobe`), the shared GPL build by BtbN, which includes x264, x265, SVT-AV1, libaom, libwebp, libass and other libraries | GPL v3 | https://ffmpeg.org · build details: https://github.com/BtbN/FFmpeg-Builds |
| **QuickJS-ng** 0.18.0 (`qjs`), which runs scripts for yt-dlp | MIT | https://github.com/quickjs-ng/quickjs |

## Bundled fonts

All under the SIL Open Font License 1.1, see [assets/OFL.txt](assets/OFL.txt).

| Font | Copyright |
|---|---|
| **DM Sans** | 2014 The DM Sans Project Authors |
| **IBM Plex Mono** | 2017 IBM Corp. |
| **JetBrains Mono** | 2020 The JetBrains Mono Project Authors |
| **Anton** | 2020 The Anton Project Authors |

## Libraries in the app

About 300 Rust packages are compiled into the app. The ones it uses directly:

| Software | What for | License |
|---|---|---|
| **egui** and **eframe** | the window and everything in it | MIT or Apache 2.0 |
| **winit** | windows and input | Apache 2.0 |
| **fontique** | finding the fonts on the computer | Apache 2.0 or MIT |
| **image** | reading and writing PNG | MIT or Apache 2.0 |
| **rfd** | file dialogs | MIT |
| **arboard** | the clipboard | MIT or Apache 2.0 |
| **cpal** | playing sound in the audio editor | Apache 2.0 |
| **opener** | opening files and showing them in their folder | MIT or Apache 2.0 |
| **keepawake** | no sleep during a batch | MIT |
| **zbus** (Linux), **windows** (Windows) | notifications and the taskbar | MIT; MIT or Apache 2.0 |
| **ureq**, with rustls and aws-lc | downloads and updates | MIT or Apache 2.0; aws-lc also ISC and others |
| **serde**, **serde_json** | settings | MIT or Apache 2.0 |
| **sha2** | checksums | MIT or Apache 2.0 |
| **zstd** | unpacking the bundled programs | MIT, with Zstandard itself under BSD |

The packages under those are all under MIT, Apache 2.0, BSD, ISC, Zlib,
Boost, Unicode 3.0, CDLA Permissive 2.0 or the Unlicense. The whole list, with
versions and licenses:

```bash
cargo tree -p laxy-toolbox -e normal --prefix none -f '{p} {l}' | sort -u
```

## Downloaded on first use (not bundled)

| Software | License | Source |
|---|---|---|
| **yt-dlp**, from its official GitHub releases with its checksum verified, for the Download tool: `yt-dlp.exe` on Windows, `yt-dlp_linux` on Linux | Unlicense (public domain); its standalone builds include components under their own licenses | https://github.com/yt-dlp/yt-dlp |
