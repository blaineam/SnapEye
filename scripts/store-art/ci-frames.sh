#!/usr/bin/env bash
# render.py's App Store pictures for the devices this machine has captures of, as $FRAMED/<locale>/<device>/NN-<scene>.png.
set -euo pipefail
cd "$(dirname "$0")/../.."
out="$(mktemp -d)"
for t in apple-iphone:iphone-6.9 apple-ipad-landscape:ipad-13 apple-mac:mac; do
  [ -d "store-shots/${t#*:}" ] || continue
  python3 scripts/store-art/render.py --targets "${t%%:*}" --out "$out"
  for l in "$out/${t%%:*}"/*/; do mkdir -p "$FRAMED/$(basename "$l")"; mv "$l" "$FRAMED/$(basename "$l")/${t#*:}"; done
done
