#!/bin/bash
# Builds the Rust microphone clean-up as a static library for the macOS app (apple/macOS/Package.swift
# links it when it exists). Run it before `swift test`, xcodegen or an archive build.
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/../../.."
cargo build --release --locked -p snapeye-micclean-ffi --target aarch64-apple-darwin
test -f target/aarch64-apple-darwin/release/libsnapeye_micclean_ffi.a
echo "built target/aarch64-apple-darwin/release/libsnapeye_micclean_ffi.a"
echo "If SwiftPM still builds without it, run: swift package purge-cache (it caches the manifest, which looks for this file)."
