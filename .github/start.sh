#!/usr/bin/env bash
# Start the AppImage like somebody would, on a screen nobody sees, and keep a
# picture of it in window.png.
set -euo pipefail
APP="$PWD/dist/Laxy.Toolbox-x86_64.AppImage"
"$APP" --appimage-extract-and-run --selftest
xvfb-run -a -s "-screen 0 1240x800x24" bash -c '
    "$1" --appimage-extract-and-run 2> errors.txt & app=$!
    sleep 10
    import -window root window.png
    xwininfo -root -tree | grep "Laxy.s Toolbox"
    kill -0 $app && kill $app' _ "$APP"
cat errors.txt
[ ! -s ~/.local/share/LaxyToolbox/errors.log ]
