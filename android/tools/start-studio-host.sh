#!/usr/bin/env bash
# Starts a headless computer for the phone's emulator tests: the real Studio engine with the demo studio
# behind the real phone remote server (crates/studio-host/examples/remote_host.rs). Linux CI only.
# Writes HOST_PORT and HOST_TOKEN to $GITHUB_ENV; the emulator reaches it at 10.0.2.2.
set -euo pipefail
sudo apt-get update
# GStreamer decodes the demo studio's clip, so the sample clip scene is real.
sudo apt-get install -y --no-install-recommends mesa-vulkan-drivers libvulkan1 \
  gstreamer1.0-tools gstreamer1.0-plugins-base-apps gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav
cargo build --locked -p studio-host --example remote_host
token="ci$RANDOM$RANDOM"
setsid nohup target/debug/examples/remote_host "$token" design/demo-studio > studio-host.log 2>&1 &
for _ in $(seq 1 90); do
  grep -q '^PORT=' studio-host.log && break
  sleep 1
done
port=$(awk -F= '/^PORT=/ { print $2; exit }' studio-host.log)
[ -n "$port" ] || { cat studio-host.log; exit 1; }
cat studio-host.log
{
  echo "HOST_PORT=$port"
  echo "HOST_TOKEN=$token"
} >> "$GITHUB_ENV"
