#!/bin/zsh
# Regenerates the menu bar template images from the brand master docs/assets/icon-mono.svg (see
# design/BRAND.md). Needs rsvg-convert. The app icon is apple/AppIcon.icon, one Icon Composer file for
# iPhone, iPad and Mac, drawn from docs/assets/icon.svg.
set -euo pipefail
root=${0:A:h}/../../..; cat=${0:A:h}/../App/Resources/Assets.xcassets
mono="$root/docs/assets/icon-mono.svg"
# Menu bar: black on transparent, marked as a template so macOS tints it. Recording is shown by a small
# red dot badge the app draws over the corner (not by recolouring the eye).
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
echo "icons written to $cat"
