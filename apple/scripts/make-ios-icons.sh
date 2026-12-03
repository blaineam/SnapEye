#!/bin/sh
# Regenerates the iOS/iPadOS app icon set (any, dark, tinted) from the master SVGs in docs/assets.
# Full-bleed squares with no alpha: the system rounds them. Needs rsvg-convert and sips.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
out="$root/apple/iOS/Resources/Assets.xcassets/AppIcon.appiconset"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

flat() { # svg png : render 1024, drop alpha
  rsvg-convert -w 1024 -h 1024 "$1" -o "$tmp/r.png"
  sips -s format jpeg "$tmp/r.png" --out "$tmp/r.jpg" >/dev/null
  sips -s format png "$tmp/r.jpg" --out "$2" >/dev/null
}

# any: the master with square corners
sed 's/rx="229"/rx="0"/g' "$root/docs/assets/icon.svg" > "$tmp/any.svg"
flat "$tmp/any.svg" "$out/icon-1024.png"

# dark: the same mark on a deeper gradient
sed -e 's/#6258f2/#34308a/' -e 's/#3f6fd0/#254a96/' -e 's/#0f9d8f/#0a5c55/' "$tmp/any.svg" > "$tmp/dark.svg"
flat "$tmp/dark.svg" "$out/icon-1024-dark.png"

# tinted: white mono mark on black; iOS applies the user's tint
{
  echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><rect width="1024" height="1024" fill="#000"/>'
  sed -e '1d;$d' -e 's/#000/#fff/g' "$root/docs/assets/icon-mono.svg"
  echo '</svg>'
} > "$tmp/tinted.svg"
flat "$tmp/tinted.svg" "$out/icon-1024-tinted.png"
