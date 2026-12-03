#!/usr/bin/env bash
# The PipeWire video node: a Video/Source node named SnapEye Camera appears while the feeder runs and
# frames read back from it carry the test pattern.
set -euo pipefail
cargo build --locked -p studio-vcam --bins
bin=$PWD/target/debug
out=$(mktemp -d)
source scripts/ci/linux-sound.sh
"$bin/vcam-feed" --pipewire --seconds 12 --width 640 --height 360 --fps 30 > "$out/feed.txt" 2>&1 &
feed=$!
for _ in $(seq 1 40); do pw-cli ls Node 2>/dev/null | grep -q "snapeye-camera" && break; sleep 0.3; done
pw-cli ls Node | grep -B2 -A8 "snapeye-camera" || true
echo "--- feeder output"; cat "$out/feed.txt" || true
echo "--- gst pipewire plugin"; gst-inspect-1.0 pipewiresink 2>&1 | head -5 || true
echo "--- nodes"; pw-cli ls Node | grep -E "node.name|media.class" || true
pw-dump | python3 -I -c '
import json, sys
nodes = [o for o in json.load(sys.stdin) if o.get("type") == "PipeWire:Interface:Node"]
props = [o["info"]["props"] for o in nodes]
cams = [p for p in props if p.get("media.class") == "Video/Source" and "snapeye" in p.get("node.name", "")]
print(cams)
assert cams, "no SnapEye Video/Source node"
'
timeout 20 gst-launch-1.0 -q pipewiresrc target-object=snapeye-camera num-buffers=45 ! videoconvert ! video/x-raw,format=BGRA,width=640,height=360 ! filesink location="$out/pw.bgra"
"$bin/vcam-verify" "$out/pw.bgra" 640 360 pattern --min-frames 30
wait $feed
! pw-cli ls Node | grep -q "snapeye-camera"
echo ok
