# shellcheck shell=bash
# Sourced by the Linux recording scripts: a real sound server (PipeWire with its PulseAudio
# interface and WirePlumber) with two virtual cards, so system audio and the microphone are
# different devices. Sets $out and exports XDG_RUNTIME_DIR.
out=${out:-$(mktemp -d)}
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-$out/run}
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
pipewire > "$out/pipewire.log" 2>&1 &
sleep 1
wireplumber > "$out/wireplumber.log" 2>&1 &
pipewire-pulse > "$out/pipewire-pulse.log" 2>&1 &
for _ in $(seq 1 50); do pactl info > /dev/null 2>&1 && break; sleep 0.2; done
pactl info | grep -E "Server Name|Default Sink"
# WirePlumber may still be starting (PipeWire 1.0 answers "Not supported" until it is): retry.
retry() { for _ in $(seq 1 20); do "$@" > /dev/null 2>&1 && return 0; sleep 1; done; "$@"; }
retry pactl load-module module-null-sink sink_name=snapeye_out sink_properties=device.description=snapeye_out
retry pactl load-module module-null-sink sink_name=snapeye_mic sink_properties=device.description=snapeye_mic
retry pactl set-default-sink snapeye_out
retry pactl set-default-source snapeye_mic.monitor
sleep 1
