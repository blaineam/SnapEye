#!/bin/bash
# Builds the Studio engine host (crates/studio-host-ffi) as a static library for the Mac app.
# Output: <repo>/target/aarch64-apple-darwin/release/libstudio_host_ffi.a (arm64 only, like the app).
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/../../.."
nice cargo build --release --locked -p studio-host-ffi --target aarch64-apple-darwin
