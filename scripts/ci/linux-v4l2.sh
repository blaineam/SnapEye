#!/usr/bin/env bash
# A real V4L2 camera device (v4l2loopback fed by GStreamer's test pattern) recorded as the webcam.
# Needs the v4l2loopback kernel module, which not every runner image can load.
set -euo pipefail
sudo modprobe v4l2loopback devices=1 video_nr=10 card_label="SnapEye Test Camera" exclusive_caps=1
for _ in $(seq 1 25); do [ -e /dev/video10 ] && break; sleep 0.2; done
sudo udevadm settle || true
sudo chmod 666 /dev/video10 || { ls -l /dev/video* || true; dmesg 2>/dev/null | tail -n 20 || true; exit 1; }

cargo build --locked -p snapeye-cli -p snapeye-gst-record
cli=$PWD/target/debug/snapeye-cli
out=$(mktemp -d)
gst-launch-1.0 -q videotestsrc is-live=true pattern=smpte ! video/x-raw,width=640,height=480,framerate=30/1 ! v4l2sink device=/dev/video10 > /dev/null 2>&1 &
# Wait for the feeder to open the device (udev may reset its permissions once it does).
for _ in $(seq 1 25); do v4l2-ctl -d /dev/video10 --all > /dev/null 2>&1 && break; sleep 0.2; done
sudo chmod 666 /dev/video10 || true
ls -l /dev/video10
sleep 1
"$cli" cameras | tee "$out/cameras.txt"
grep -q "SnapEye Test Camera" "$out/cameras.txt"
xvfb-run -a -s "-screen 0 1280x720x24" "$cli" record --seconds 5 --fps 30 --audio none --webcam "SnapEye Test" --webcam-file "$out/cam.mp4" -o "$out/o.mp4" | tee "$out/rec.txt"
grep -q "webcam: SnapEye Test Camera" "$out/rec.txt"
python3 -I scripts/ci/check_media.py "$out/o.mp4" --frames 110-190 --audio 0
python3 -I scripts/ci/check_media.py "$out/cam.mp4" --audio 0
# Studio's camera provider reads the same device and gets frames of the size it asked for.
STUDIO_V4L2_DEVICE=/dev/video10 STUDIO_REQUIRE_GST=1 cargo test --locked -p studio-video --test gstcamera a_real_v4l2_device -- --nocapture
echo ok
