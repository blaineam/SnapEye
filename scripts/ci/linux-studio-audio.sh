#!/usr/bin/env bash
# Studio's capture and monitoring against a real sound server (PipeWire with its PulseAudio
# interface): crates/studio-host/tests/real_audio.rs makes its own virtual microphone and
# headphones. Run inside dbus-run-session.
set -euo pipefail
# A sound server of its own: an earlier step of the job may have left one behind in the runner's
# runtime folder, and two servers there make every pactl call time out.
pkill -x wireplumber || true
pkill -x pipewire-pulse || true
pkill -x pipewire || true
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR
chmod 700 "$XDG_RUNTIME_DIR"
# shellcheck source=scripts/ci/linux-sound.sh
source scripts/ci/linux-sound.sh
SNAPEYE_REAL_PULSE=1 cargo test --locked -p studio-host --test real_audio -- --nocapture
