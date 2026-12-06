#!/usr/bin/env bash
# Studio's capture and monitoring against a real sound server (PipeWire with its PulseAudio
# interface): crates/studio-host/tests/real_audio.rs makes its own virtual microphone and
# headphones. Run inside dbus-run-session.
set -euo pipefail
# shellcheck source=scripts/ci/linux-sound.sh
source scripts/ci/linux-sound.sh
SNAPEYE_REAL_PULSE=1 cargo test --locked -p studio-host --test real_audio -- --nocapture
