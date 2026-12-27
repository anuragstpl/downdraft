#!/bin/sh
# Regenerates every icon from the SVGs in assets/logo.
# Needs rsvg-convert (librsvg) and ImageMagick's `convert`.
set -e
cd "$(dirname "$0")/.."
L=assets/logo
T=$(mktemp -d)
png() { rsvg-convert -w "$2" -h "$2" "$L/$1.svg" -o "$3"; }

# Desktop app: window/taskbar icon and the .ico embedded in the Windows executable.
png logo 256 assets/icon.png
for s in 16 24; do png logo-small $s "$T/$s.png"; done
for s in 32 48 64 128 256; do png logo $s "$T/$s.png"; done
convert "$T/16.png" "$T/24.png" "$T/32.png" "$T/48.png" "$T/64.png" "$T/128.png" "$T/256.png" assets/icon.ico

# Browser extension: toolbar icons (in colour, and grey while the app is not running).
png logo-small 16 extension/icons/16.png
png logo 32 extension/icons/32.png
png logo 48 extension/icons/48.png
png logo 128 extension/icons/128.png
png logo-small-off 16 extension/icons/16-off.png
png logo-off 32 extension/icons/32-off.png
rm -rf "$T"
echo "icons written"
