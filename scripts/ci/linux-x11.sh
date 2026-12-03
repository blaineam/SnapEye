#!/usr/bin/env bash
# Runs inside xvfb-run: drives the real command-line tool the way a user would.
set -euo pipefail
cargo build --locked -p snapeye-cli -p snapeye-gst-record
cli=target/debug/snapeye-cli
out=$(mktemp -d)

"$cli" doctor | tee "$out/doctor.txt"
grep -q "backend: linux (X11)" "$out/doctor.txt"
grep -q "screen *yes" "$out/doctor.txt"
"$cli" list
"$cli" selftest --expect-displays 1 --expect-scale 100 --save "$out/selftest"

"$cli" shot -o "$out/full.png"
"$cli" shot --region 0,0,400,300 -o "$out/region.png"
"$cli" shot --display 0 --format jpg --folder "$out"
file "$out/full.png" | grep -q "1920 x 1080"
file "$out/region.png" | grep -q "400 x 300"

# The clipboard really holds the picture, read back with an independent tool.
"$cli" shot --region 0,0,400,300 --to clipboard
xclip -selection clipboard -t TARGETS -o | grep -q image/png
xclip -selection clipboard -t image/png -o > "$out/clip.png"
file "$out/clip.png" | grep -q "400 x 300"
echo "ok"
