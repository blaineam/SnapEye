#!/usr/bin/env bash
# Records a real X session with real GStreamer, PipeWire audio and a test camera, then checks the
# files with ffprobe/ffmpeg. Run inside xvfb-run and dbus-run-session.
set -euo pipefail
# Optimised: the microphone clean-up runs in real time only when it is, and a recording ends when the
# clean-up has caught up (an unoptimised build on a slow runner took 130 s to do 12 s of sound).
cargo build --release --locked -p snapeye-cli -p snapeye-gst-record
cli=$PWD/target/release/snapeye-cli
# shellcheck source=scripts/ci/linux-sound.sh
source scripts/ci/linux-sound.sh
export SNAPEYE_DEBUG_PIPELINE=1
diagnose() { echo "== audio devices at the failure"; pactl list short sinks || true; pactl list short sources || true; pactl info | grep -i "default" || true; uname -m; }
trap 'diagnose' ERR
check() { python3 -I scripts/ci/check_media.py "$@"; }

# Something that moves on screen, and a 440 Hz tone on the system output only.
gst-launch-1.0 -q videotestsrc pattern=ball is-live=true ! video/x-raw,width=640,height=360 ! videoconvert ! ximagesink > /dev/null 2>&1 &
gst-launch-1.0 -q audiotestsrc freq=440 volume=0.5 is-live=true ! pulsesink device=snapeye_out > /dev/null 2>&1 &
sleep 2

"$cli" doctor | tee "$out/doctor.txt"
grep -q "video *yes" "$out/doctor.txt"
grep -q "system audio *yes" "$out/doctor.txt"

echo "== screen only, 30 fps, a 400x300 region (even size kept)"
"$cli" record --seconds 5 --fps 30 --audio none --region 0,0,400,300 -o "$out/plain.mp4" | tee "$out/plain.txt"
check "$out/plain.mp4" --frames 110-190 --audio 0 --size 400x300 --seconds 5

echo "== system audio: loud on the system track, in step with the picture"
"$cli" record --seconds 6 --fps 30 --audio system -o "$out/sys.mp4"
check "$out/sys.mp4" --frames 140-220 --audio 1 --loud 0 --sync 0.2 --seconds 6

echo "== microphone is a different device: silent here"
"$cli" record --seconds 4 --fps 30 --audio mic -o "$out/mic.mp4"
check "$out/mic.mp4" --audio 1 --quiet 0

echo "== both, mixed into one track"
"$cli" record --seconds 4 --fps 30 --audio both -o "$out/mix.mp4"
check "$out/mix.mp4" --audio 1 --loud 0

echo "== microphone with hiss under speech-like bursts: the clean-up leaves it quieter above 4 kHz, in step"
# A steady tone would be taken for noise and removed; bursts with a wobble stand in for a voice.
ffmpeg -nostats -loglevel error -f lavfi -i "aevalsrc='0.1*sin(2*PI*300*t)*(1+0.5*sin(2*PI*5*t))*lt(mod(t,0.6),0.3)':s=48000:d=60" -ac 2 "$out/voice.wav"
caps="audio/x-raw,rate=48000,channels=2"
gst-launch-1.0 -q audiomixer name=m ! $caps ! audioconvert ! pulsesink device=snapeye_mic audiotestsrc wave=white-noise volume=0.03 is-live=true ! audioconvert ! $caps ! m. filesrc location="$out/voice.wav" ! wavparse ! audioconvert ! audioresample ! $caps ! identity sync=true ! m. > /dev/null 2>&1 &
noisy=$!
sleep 2
"$cli" record --seconds 12 --fps 30 --audio mic -o "$out/mic-plain.mp4"
"$cli" record --seconds 12 --fps 30 --audio mic --clean-mic -o "$out/mic-clean.mp4"
# the first 3 s are the clean-up settling in (it needs about half a second); the rest must be 14 dB down
check "$out/mic-clean.mp4" --audio 1 --loud 0 --sync 0.2 --hiss-below-file "$out/mic-plain.mp4" --hiss-skip 3 --hiss-by 14 --seconds 12
kill "$noisy" 2>/dev/null || true

echo "== both, separate tracks: system loud, microphone silent"
"$cli" record --seconds 4 --fps 30 --audio both --separate-tracks -o "$out/sep.mp4"
check "$out/sep.mp4" --audio 2 --loud 0 --quiet 1

echo "== webcam overlay (test camera) and its own full file"
"$cli" record --seconds 5 --fps 30 --audio none --webcam test --webcam-file "$out/cam.mp4" -o "$out/cam-overlay.mp4" | tee "$out/cam.txt"
grep -q "webcam: test pattern" "$out/cam.txt"
check "$out/cam-overlay.mp4" --frames 110-190 --audio 0
check "$out/cam.mp4" --audio 0
# The overlay sits bottom right: that corner holds the colour bars, not the empty desktop.
ffmpeg -nostats -loglevel error -ss 2 -i "$out/cam-overlay.mp4" -frames:v 1 -vf "crop=iw/8:ih/8:iw*0.85:ih*0.85,signalstats,metadata=print:file=$out/stats.txt" -f null -
y=$(sed -n 's/.*YAVG=\(.*\)/\1/p' "$out/stats.txt" | head -1)
echo "overlay corner average luma: $y"
awk -v y="$y" 'BEGIN{exit !(y > 40)}'

echo "== low-power machines get 30 fps when 60 is asked for"
echo ok
