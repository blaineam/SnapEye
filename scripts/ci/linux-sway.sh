#!/usr/bin/env bash
# A headless Sway compositor with a solid red background, then the real command-line tool.
set -euo pipefail
cargo build --locked -p snapeye-cli -p snapeye-gst-record
cli=$PWD/target/debug/snapeye-cli
out=$(mktemp -d)

export XDG_RUNTIME_DIR=$out/run
mkdir -m 700 "$XDG_RUNTIME_DIR"
export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset DISPLAY
cat > "$out/sway.conf" <<CONF
xwayland disable
output HEADLESS-1 mode 1280x720
output * bg #ff0000 solid_color
CONF
sway -c "$out/sway.conf" > "$out/sway.log" 2>&1 &
sway_pid=$!
trap 'kill $sway_pid 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do
  [ -S "$XDG_RUNTIME_DIR/wayland-1" ] && break
  sleep 0.2
done
[ -S "$XDG_RUNTIME_DIR/wayland-1" ] || { cat "$out/sway.log"; exit 1; }
export WAYLAND_DISPLAY=wayland-1
sleep 1

"$cli" doctor | tee "$out/doctor.txt"
grep -q "Wayland" "$out/doctor.txt"
grep -q "screen *yes" "$out/doctor.txt"
grep -q "global hotkeys *no" "$out/doctor.txt" # Sway has no GlobalShortcuts portal: the binding hint is shown
grep -q "Bind these commands" "$out/doctor.txt"

"$cli" shot -o "$out/full.png"
size=$(identify -format '%wx%h' "$out/full.png"); echo "size $size"
[ "$size" = 1280x720 ]
px=$(convert "$out/full.png" -format '%[hex:u.p{10,10}]' info:); echo "pixel $px"
case "$px" in FF0000*) ;; *) echo "wrong colour"; exit 1 ;; esac
"$cli" shot --region 100,100,400,300 -o "$out/region.png"
[ "$(identify -format '%wx%h' "$out/region.png")" = 400x300 ]

# A shortcut can't be registered here; the tool says what to do instead of failing silently.
if "$cli" daemon > "$out/daemon.txt" 2>&1; then echo "daemon should refuse"; exit 1; fi
grep -q "Bind these commands" "$out/daemon.txt"

# The clipboard really holds the picture, read back with an independent tool.
"$cli" shot --region 0,0,400,300 --to clipboard
wl-paste --list-types | grep -q image/png
wl-paste --type image/png > "$out/clip.png"
[ "$(identify -format '%wx%h' "$out/clip.png")" = 400x300 ]
echo ok
