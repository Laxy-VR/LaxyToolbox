#!/usr/bin/env bash
# Fetch the pinned tools: ffmpeg, ffprobe and qjs, with their licenses.
#   ./tools.sh           into tools/linux
#   ./tools.sh windows   into tools/windows
# Every download is checked against its SHA256 before it is used.
set -euo pipefail
cd "$(dirname "$0")"
SYSTEM="${1:-linux}"

# BtbN's GPL build with shared libraries, a third of the size of the static one.
# The last build of a month is kept for about two years; the daily ones are gone
# within weeks, so only ever pin a month's last.
FFMPEG="https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/ffmpeg-n9.1-7-gb19b76de55"
# QuickJS-ng runs the scripts YouTube hides its links behind. One small file,
# where the usual choice (Deno) is over 100 MB.
QJS="https://github.com/quickjs-ng/quickjs/releases/download/v0.18.0"
QJS_LICENSE="https://raw.githubusercontent.com/quickjs-ng/quickjs/v0.18.0/LICENSE"

case "$SYSTEM" in
linux)
    FFMPEG_URL="$FFMPEG-linux64-gpl-shared-9.1.tar.xz"
    FFMPEG_SHA256="85073619134aceab23f39b27e60fc7fed27a59e15b40ad12555b172bf4b595a5"
    QJS_URL="$QJS/qjs-linux-x86_64"
    QJS_SHA256="85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d"
    ;;
windows)
    FFMPEG_URL="$FFMPEG-win64-gpl-shared-9.1.zip"
    FFMPEG_SHA256="65b78c3dd8e2885e1ac98f8ff39ae04fde4d88e9373fe30f24b87a4644ff3df4"
    QJS_URL="$QJS/qjs-windows-x86_64.exe"
    QJS_SHA256="ff03398d74ea6e6bd3a8e58058f7003225abcac229d7d57775b7aaae812a49c7"
    ;;
*) echo "linux or windows?" >&2; exit 1 ;;
esac
QJS_LICENSE_SHA256="96f73f9d2a16c21a36b418f06073be26e7d6d5e7c1bc99756b21a4f2c74ef171"

OUT="$PWD/tools/$SYSTEM"
CACHE="$PWD/tools/cache"
rm -rf "$OUT"
mkdir -p "$OUT/bin" "$OUT/licenses" "$CACHE"

fetch() { # url sha256: prints the path of the verified file
    local file="$CACHE/${1##*/}"
    [ -f "$file" ] || { curl -fsSL -o "$file.part" "$1" && mv "$file.part" "$file"; }
    echo "$2  $file" | sha256sum -c --quiet >&2 || { rm -f "$file"; exit 1; }
    echo "$file"
}

archive=$(fetch "$FFMPEG_URL" "$FFMPEG_SHA256")
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
if [ "$SYSTEM" = windows ]; then
    if [ "${OS:-}" = Windows_NT ]; then
        # Git Bash may have no unzip, and its own tar can't read a zip.
        "$SYSTEMROOT/System32/tar.exe" -xf "$archive" -C "$dir"
    else
        unzip -q "$archive" -d "$dir"
    fi
    mv "$dir"/*/* "$dir"
    cp "$dir"/bin/{ffmpeg,ffprobe}.exe "$dir"/bin/*.dll "$OUT/bin/"
    cp "$(fetch "$QJS_URL" "$QJS_SHA256")" "$OUT/bin/qjs.exe"
else
    tar -xJf "$archive" -C "$dir" --strip-components=1
    cp "$dir"/bin/{ffmpeg,ffprobe} "$OUT/bin/"
    mkdir "$OUT/lib"
    # Each library under the one name that the programs look for.
    for library in "$dir"/lib/*.so.*.*.*; do
        name=${library##*/}
        cp "$library" "$OUT/lib/${name%.*.*}"
    done
    cp "$(fetch "$QJS_URL" "$QJS_SHA256")" "$OUT/bin/qjs"
    chmod +x "$OUT"/bin/*
    "$OUT/bin/ffmpeg" -version | head -1
fi
cp "$dir/LICENSE.txt" "$OUT/licenses/FFmpeg.txt"
cp "$(fetch "$QJS_LICENSE" "$QJS_LICENSE_SHA256")" "$OUT/licenses/QuickJS-ng.txt"
