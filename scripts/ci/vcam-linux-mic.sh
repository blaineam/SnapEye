#!/usr/bin/env bash
# The virtual microphone on a real sound server (PipeWire with its PulseAudio interface): the device
# appears as a source, a tone played into it is recorded back from it, and it is gone afterwards.
set -euo pipefail
cargo build --locked -p studio-vcam --bins
bin=$PWD/target/debug
out=$(mktemp -d)
source scripts/ci/linux-sound.sh
"$bin/vcam-mic" --seconds 14 > "$out/mic.txt" &
mic=$!
for _ in $(seq 1 30); do pactl list short sources | grep -q snapeye_microphone && break; sleep 0.3; done
pactl list short sources | grep snapeye_microphone
pactl list sources | grep -A3 "Name: snapeye_microphone" | head -6
ffmpeg -loglevel error -y -f lavfi -i "sine=frequency=1000:sample_rate=48000:duration=6" -f pulse -device snapeye_microphone_sink "snapeye" &
play=$!
sleep 1.5
ffmpeg -loglevel error -y -f pulse -i snapeye_microphone -t 3 -ac 1 -ar 48000 "$out/rec.wav"
wait $play || true
python3 -I - "$out/rec.wav" <<'PY'
import sys, wave, struct, math
w = wave.open(sys.argv[1]); n = w.getnframes(); sr = w.getframerate()
x = struct.unpack('<%dh' % n, w.readframes(n))
x = [v / 32768 for v in x]
def power(f):
    re = sum(v * math.cos(2 * math.pi * f * i / sr) for i, v in enumerate(x)); im = sum(v * math.sin(2 * math.pi * f * i / sr) for i, v in enumerate(x))
    return (re * re + im * im) / (len(x) ** 2)
p1k, p2k = power(1000), power(2300)
rms = math.sqrt(sum(v * v for v in x) / len(x))
print(f"rms {rms:.3f}, 1 kHz {p1k:.5f}, 2.3 kHz {p2k:.7f}")
assert rms > 0.05, "silence came back"
assert p1k > 50 * p2k, "the tone is not what was played"
PY
wait $mic
grep -q removed "$out/mic.txt"
! pactl list short sources | grep -q snapeye_microphone
! pactl list short sinks | grep -q snapeye_microphone_sink
echo ok
