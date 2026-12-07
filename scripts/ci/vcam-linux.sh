#!/usr/bin/env bash
# Reads the SnapEye virtual camera back through Linux's own camera API (V4L2, via ffmpeg) and checks
# the test pattern, resolution, frame rate and the no-signal card. Needs the v4l2loopback module.
set -euo pipefail
cargo build --locked -p studio-vcam --bins
bin=$PWD/target/debug
out=$(mktemp -d)
# udev handles the device again whenever it changes (it is loaded, a feeder opens it) and puts its
# own mode back, undoing a plain chmod at a random moment. A rule makes the open mode the one udev sets.
rule=/etc/udev/rules.d/99-snapeye-ci-camera.rules
echo 'SUBSYSTEM=="video4linux", KERNEL=="video12", MODE="0666"' | sudo tee "$rule" > /dev/null
trap 'status=$?; [ $status = 0 ] || ls -l /dev/video* || true; sudo rm -f "$rule"' EXIT
sudo udevadm control --reload-rules
sudo modprobe v4l2loopback devices=1 video_nr=12 card_label="SnapEye Camera" exclusive_caps=1
grep -q "SnapEye Camera" /sys/class/video4linux/video12/name
sudo udevadm settle
sudo chmod 666 /dev/video12

capture() { # capture <frames> <file>
  ffmpeg -loglevel error -y -f v4l2 -i /dev/video12 -frames:v "$1" -pix_fmt bgra -f rawvideo "$2"
}

echo "== pattern at 1280x720@30"
"$bin/vcam-feed" --v4l2 /dev/video12 --seconds 12 --width 1280 --height 720 --fps 30 > "$out/feed.txt" &
feed=$!
sleep 3
v4l2-ctl -d /dev/video12 --all > "$out/v4l2.txt" || true
cat "$out/v4l2.txt" | grep -E "Width/Height|Pixel Format|Frames per second" || true
ffprobe -loglevel error -f v4l2 -select_streams v:0 -show_entries stream=width,height -of csv=p=0 -i /dev/video12 | tee "$out/probe.txt"
grep -q "1280,720" "$out/probe.txt"
start=$(date +%s.%N)
capture 60 "$out/p.bgra"
end=$(date +%s.%N)
python3 -I - "$start" "$end" <<'PY'
import sys
secs = float(sys.argv[2]) - float(sys.argv[1])
fps = 60 / secs
print(f"60 frames in {secs:.2f}s = {fps:.1f} fps")
assert 24 <= fps <= 36, f"frame rate {fps:.1f} is not about 30"
PY
"$bin/vcam-verify" "$out/p.bgra" 1280 720 pattern --min-frames 60 --distinct-counters 3
wait $feed

echo "== no-signal card when nothing feeds it"
"$bin/vcam-feed" --v4l2 /dev/video12 --seconds 8 --silent --width 1280 --height 720 --fps 30 > /dev/null &
feed=$!
sleep 3
capture 15 "$out/n.bgra"
"$bin/vcam-verify" "$out/n.bgra" 1280 720 nosignal --min-frames 15
wait $feed

echo "== picture, then the feed stops: card appears"
"$bin/vcam-feed" --v4l2 /dev/video12 --seconds 9 --silent-after 3 --width 1280 --height 720 --fps 30 > /dev/null &
feed=$!
sleep 7
capture 15 "$out/s.bgra"
"$bin/vcam-verify" "$out/s.bgra" 1280 720 nosignal --min-frames 15
wait $feed

echo "== 1920x1080@30 and 640x360"
for res in "1920 1080" "640 360"; do
  set -- $res
  "$bin/vcam-feed" --v4l2 /dev/video12 --seconds 6 --width "$1" --height "$2" --fps 30 > /dev/null &
  feed=$!
  sleep 3
  capture 20 "$out/r.bgra"
  "$bin/vcam-verify" "$out/r.bgra" "$1" "$2" pattern --min-frames 20
  wait $feed
done

echo "== the app's own Linux path (finds the loopback device itself)"
"$bin/vcam-feed" --auto --seconds 7 --width 1280 --height 720 --fps 30 > "$out/auto.txt" &
feed=$!
sleep 3
grep -q "camera via v4l2loopback" "$out/auto.txt"
capture 20 "$out/a.bgra"
"$bin/vcam-verify" "$out/a.bgra" 1280 720 pattern --min-frames 20
wait $feed

echo "== unloading leaves nothing"
sudo modprobe -r v4l2loopback
! test -e /sys/class/video4linux/video12
echo ok
