#!/usr/bin/env bash
# Renders the icon files from the SVG sources. Needs rsvg-convert, magick and (on macOS)
# iconutil. The results are committed, so a build needs none of these tools.
set -euo pipefail
cd "$(dirname "$0")"

for name in app session; do
    rsvg-convert -w 256 -h 256 "$name.svg" -o "$name-256.png"
done

set_dir="$(mktemp -d)/FerroLink.iconset"
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" -h "$size" app.svg -o "$set_dir/icon_${size}x${size}.png"
    rsvg-convert -w $((size * 2)) -h $((size * 2)) app.svg -o "$set_dir/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$set_dir" -o ../macos/FerroLink.icns
magick app-256.png -define icon:auto-resize=256,64,48,32,16 ../windows/ferrolink.ico
rm -rf "$(dirname "$set_dir")"
