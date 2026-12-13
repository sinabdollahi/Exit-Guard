#!/usr/bin/env bash
# Regenerate app, tray and DMG images from the SVGs in app/design.
# Needs rsvg-convert (brew install librsvg), iconutil (macOS) and the Tauri CLI.
set -euo pipefail
cd "$(dirname "$0")/../app"
D=design I=src-tauri/icons
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT

# App icon: Tauri generates the PNG/ICO set; keep only the macOS-relevant files.
rsvg-convert -w 1024 -h 1024 $D/app-icon.svg -o $D/app-icon-1024.png
cargo tauri icon $D/app-icon-1024.png -o $I
rm -rf $I/android $I/ios $I/Square*.png $I/StoreLogo.png $I/64x64.png

# icon.icns: the 16 and 32 px slots use the simplified drawing.
mkdir "$tmp/icon.iconset"
for spec in 16:16x16 32:16x16@2x 32:32x32 64:32x32@2x 128:128x128 256:128x128@2x \
            256:256x256 512:256x256@2x 512:512x512 1024:512x512@2x; do
  px=${spec%%:*} src=$D/app-icon.svg
  [ "$px" -le 32 ] && src=$D/app-icon-small.svg
  rsvg-convert -w "$px" -h "$px" "$src" -o "$tmp/icon.iconset/icon_${spec#*:}.png"
done
iconutil -c icns "$tmp/icon.iconset" -o $I/icon.icns
rsvg-convert -w 32 -h 32 $D/app-icon-small.svg -o $I/32x32.png

# Tray template images: black + alpha, 18 pt and @2x.
for n in allowed blocked disabled; do
  rsvg-convert -w 18 -h 18 $D/tray-$n.svg -o $I/tray-$n.png
  rsvg-convert -w 36 -h 36 $D/tray-$n.svg -o $I/tray-$n@2x.png
done

# DMG window background, 660x400 and @2x.
mkdir -p dmg
rsvg-convert -w 660 -h 400 $D/dmg-background.svg -o dmg/background.png
rsvg-convert -w 1320 -h 800 $D/dmg-background.svg -o dmg/background@2x.png
# Finder picks the right resolution from a multi-image TIFF.
tiffutil -cathidpicheck dmg/background.png dmg/background@2x.png -out dmg/background.tiff
