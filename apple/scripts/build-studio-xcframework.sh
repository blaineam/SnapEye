#!/bin/bash
# Builds the Studio engine host (crates/studio-host-ffi) for every Apple slice and packs it as an xcframework.
#   apple/scripts/build-studio-xcframework.sh [out-dir]    (default: apple/build/StudioHost.xcframework)
# Slices: macOS arm64, iOS device arm64, iOS simulator arm64. Intel is not built (the Mac app is arm64 only).
# The header and module map are crates/studio-host-ffi/include (module name: StudioHostC).
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
root="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$root"
out="${1:-apple/build}"; mkdir -p "$out"; xc="$out/StudioHost.xcframework"; rm -rf "$xc"
tgt="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys;print(json.load(sys.stdin)["target_directory"])')"
args=()
for t in aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim; do
  # Match the apps' deployment targets so the linker does not warn about objects built for the SDK's newest OS.
  case "$t" in *ios*) export IPHONEOS_DEPLOYMENT_TARGET=18.0;; *) export MACOSX_DEPLOYMENT_TARGET=14.0;; esac
  nice cargo build --release --locked -p studio-host-ffi --target "$t"
  args+=(-library "$tgt/$t/release/libstudio_host_ffi.a" -headers crates/studio-host-ffi/include)
done
xcodebuild -create-xcframework "${args[@]}" -output "$xc"
echo "$xc"
