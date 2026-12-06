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
pulse_pid=$!
# The pulse socket can refuse connections for a while (or for good, when pipewire-pulse started
# before the graph was ready): wait up to 30 s, start pipewire-pulse again once after 12 s, and
# say what its log holds when it never answers.
pulse_up=0
for i in $(seq 1 150); do
  if pactl info > /dev/null 2>&1; then pulse_up=1; break; fi
  if [ "$i" = 60 ]; then
    echo "pipewire-pulse did not answer in 12 s; starting it again"
    kill "$pulse_pid" 2> /dev/null || true
    sleep 0.5
    pipewire-pulse >> "$out/pipewire-pulse.log" 2>&1 &
  fi
  sleep 0.2
done
if [ "$pulse_up" != 1 ]; then
  echo "FAIL: the PulseAudio interface never accepted a connection"
  pactl info 2>&1 | head -n 3 || true
  tail -n 30 "$out/pipewire.log" "$out/wireplumber.log" "$out/pipewire-pulse.log" 2> /dev/null || true
  ls -la "$XDG_RUNTIME_DIR" || true
  false
fi
pactl info | grep -E "Server Name|Default Sink"
# WirePlumber may still be starting (PipeWire 1.0 answers "Not supported" until it is): retry.
retry() { for _ in $(seq 1 20); do "$@" > /dev/null 2>&1 && return 0; sleep 1; done; "$@"; }
retry pactl load-module module-null-sink sink_name=snapeye_out sink_properties=device.description=snapeye_out
retry pactl load-module module-null-sink sink_name=snapeye_mic sink_properties=device.description=snapeye_mic
retry pactl set-default-sink snapeye_out
retry pactl set-default-source snapeye_mic.monitor
sleep 1
