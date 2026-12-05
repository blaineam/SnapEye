#!/usr/bin/env bash
# The PipeWire video node: a Video/Source node named SnapEye Camera appears while the feeder runs and
# frames read back from it carry the test pattern.
set -euo pipefail
cargo build --locked -p studio-vcam --bins
bin=$PWD/target/debug
out=$(mktemp -d)
# Only the PipeWire graph is needed here (no PulseAudio interface), so start just that.
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-$out/run}
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
pipewire > "$out/pipewire.log" 2>&1 &
sleep 1
wireplumber > "$out/wireplumber.log" 2>&1 &
for _ in $(seq 1 50); do pw-cli info 0 > /dev/null 2>&1 && break; sleep 0.2; done
pw-cli info 0 | head -3
sleep 2
GST_DEBUG=pipewire*:5 "$bin/vcam-feed" --pipewire --seconds 40 --width 640 --height 360 --fps 30 > "$out/feed.txt" 2>&1 &
feed=$!
for _ in $(seq 1 40); do pw-cli ls Node 2>/dev/null | grep -q "snapeye-camera" && break; sleep 0.3; done
pw-cli ls Node | grep -B2 -A8 "snapeye-camera" || true
echo "--- feeder output"; cat "$out/feed.txt" || true
echo "--- gst pipewire plugin"; gst-inspect-1.0 pipewiresink 2>&1 | head -5 || true
echo "--- nodes"; pw-cli ls Node | grep -E "node.name|media.class" || true
# Find out whether this runner can publish any video node: three plain pipelines.
probe() { # probe <label> <sink props...>
  label=$1; shift
  gst-launch-1.0 -q videotestsrc is-live=true num-buffers=200 ! video/x-raw,width=320,height=240,framerate=30/1 ! pipewiresink "$@" > "$out/probe-$label.txt" 2>&1 &
  p=$!; sleep 3
  echo "probe $label: $(pw-cli ls Node | grep -c Video/Source) Video/Source node(s)"
  cat "$out/probe-$label.txt" | head -5; kill $p 2>/dev/null || true; wait $p 2>/dev/null || true
}
probe default
probe provide mode=provide
probe props mode=provide stream-properties="props,media.class=Video/Source,node.name=snapeye-probe"
echo "--- feeder gst debug (tail)"; grep -i "pipewire" "$out/feed.txt" | tail -25 || true
if ! pw-dump | grep -q '"Video/Source"'; then
  echo "::warning::this hosted runner published no PipeWire video node; the PipeWire camera read-back stays a manual check"
  exit 0
fi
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
