#!/usr/bin/env bash
# Build the file that is released into dist/, with the tools inside it.
#   ./package.sh           Laxy.Toolbox-x86_64.AppImage
#   ./package.sh windows   Laxy.Toolbox.exe, on Windows (Git Bash), or on Linux
#                          with cargo-xwin (then it has no icon)
# These two names can't change: every installed copy looks for them to update.
#
# An AppImage needs at least the glibc of the system it was built on, so
# releases are built on Ubuntu 22.04 (see .github/workflows/ci.yml).
set -euo pipefail
cd "$(dirname "$0")"
SYSTEM="${1:-linux}"
TARGET="${CARGO_TARGET_DIR:-target}"

./tools.sh "$SYSTEM"
mkdir -p dist

# Makes the program a fifth smaller, and takes minutes. So only here.
export CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1

if [ "$SYSTEM" = windows ]; then
    [ "${OS:-}" = Windows_NT ] && build="build" || build="xwin build"
    cargo $build --release --locked --features bundle -p laxy-toolbox --target x86_64-pc-windows-msvc
    cp "$TARGET/x86_64-pc-windows-msvc/release/laxy-toolbox.exe" dist/Laxy.Toolbox.exe
    ls -lh dist/Laxy.Toolbox.exe
    exit 0
fi

fetch() { # url sha256 file
    [ -f "$3" ] || { curl -fsSL -o "$3.part" "$1" && mv "$3.part" "$3"; }
    echo "$2  $3" | sha256sum -c --quiet || { rm -f "$3"; exit 1; }
}
fetch https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 tools/cache/appimagetool
# The small launcher in front of every AppImage. appimagetool would download
# whichever is newest by itself.
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d tools/cache/runtime-x86_64
chmod +x tools/cache/appimagetool

cargo build --release --locked --features bundle -p laxy-toolbox

APPDIR=$(mktemp -d)
trap 'rm -rf "$APPDIR"' EXIT
chmod 755 "$APPDIR"
cp "$TARGET/release/laxy-toolbox" "$APPDIR/"
# Taskbars know a window by the name of its program, so that can't be AppRun.
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/laxy-toolbox" "$@"
EOF
chmod +x "$APPDIR/AppRun"
cp assets/laxy.png "$APPDIR/laxy-toolbox.png"
ln -s laxy-toolbox.png "$APPDIR/.DirIcon"
cat > "$APPDIR/laxy-toolbox.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Laxy's Toolbox
Comment=Compress videos, make GIFs, convert images and audio
Exec=laxy-toolbox %F
Icon=laxy-toolbox
Categories=AudioVideo;Graphics;
StartupWMClass=laxy-toolbox
EOF
# appimagetool is an AppImage too, and build machines have no FUSE.
ARCH=x86_64 tools/cache/appimagetool --appimage-extract-and-run --no-appstream \
    --runtime-file tools/cache/runtime-x86_64 "$APPDIR" dist/Laxy.Toolbox-x86_64.AppImage
ls -lh dist/Laxy.Toolbox-x86_64.AppImage
