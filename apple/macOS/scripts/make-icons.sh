#!/bin/zsh
# Regenerates the macOS app icon set and the menu bar template images from the brand masters
# (docs/assets/icon.svg and icon-mono.svg, see design/BRAND.md). Needs rsvg-convert and ImageMagick.
set -euo pipefail
root=${0:A:h}/../../..; cat=${0:A:h}/../App/Resources/Assets.xcassets
icon="$root/docs/assets/icon.svg"; mono="$root/docs/assets/icon-mono.svg"
tmp=$(mktemp -d)

# App icon: the standard Mac shape is the art at 824/1024 of the canvas with a soft shadow in the margin.
set_dir="$cat/AppIcon.appiconset"; mkdir -p "$set_dir"
render() { # pixel size -> png with margin and shadow
  local px=$1 out=$2 body=$(( $1 * 824 / 1024 ))
  rsvg-convert -w $body -h $body "$icon" -o "$tmp/body.png"
  magick "$tmp/body.png" \( +clone -background black -shadow 38x$(( px / 60 + 1 ))+0+$(( px / 90 + 1 )) \) +swap \
    -background none -layers merge +repage -gravity center -extent ${px}x${px} "$out"
}
for s in 16 32 128 256 512; do
  render $s "$set_dir/icon_${s}x${s}.png"; render $(( s * 2 )) "$set_dir/icon_${s}x${s}@2x.png"
done
cat > "$set_dir/Contents.json" <<JSON
{ "images": [
  { "size": "16x16", "idiom": "mac", "scale": "1x", "filename": "icon_16x16.png" },
  { "size": "16x16", "idiom": "mac", "scale": "2x", "filename": "icon_16x16@2x.png" },
  { "size": "32x32", "idiom": "mac", "scale": "1x", "filename": "icon_32x32.png" },
  { "size": "32x32", "idiom": "mac", "scale": "2x", "filename": "icon_32x32@2x.png" },
  { "size": "128x128", "idiom": "mac", "scale": "1x", "filename": "icon_128x128.png" },
  { "size": "128x128", "idiom": "mac", "scale": "2x", "filename": "icon_128x128@2x.png" },
  { "size": "256x256", "idiom": "mac", "scale": "1x", "filename": "icon_256x256.png" },
  { "size": "256x256", "idiom": "mac", "scale": "2x", "filename": "icon_256x256@2x.png" },
  { "size": "512x512", "idiom": "mac", "scale": "1x", "filename": "icon_512x512.png" },
  { "size": "512x512", "idiom": "mac", "scale": "2x", "filename": "icon_512x512@2x.png" }
], "info": { "version": 1, "author": "xcode" } }
JSON

# Menu bar: black on transparent, marked as a template so macOS tints it. The recording variant has the
# pupil cut out; the app draws a red pupil into the hole.
template() { # svg name
  local d="$cat/$2.imageset"; mkdir -p "$d"
  rsvg-convert -w 18 -h 18 "$1" -o "$d/$2.png"; rsvg-convert -w 36 -h 36 "$1" -o "$d/$2@2x.png"
  cat > "$d/Contents.json" <<JSON
{ "images": [
  { "idiom": "universal", "scale": "1x", "filename": "$2.png" },
  { "idiom": "universal", "scale": "2x", "filename": "$2@2x.png" }
], "info": { "version": 1, "author": "xcode" }, "properties": { "template-rendering-intent": "template" } }
JSON
}
template "$mono" MenuBarIcon
sed '/<circle cx="512" cy="512" r="52"/d' "$mono" > "$tmp/mono-nopupil.svg"
template "$tmp/mono-nopupil.svg" MenuBarIconRecording
echo "icons written to $cat"
