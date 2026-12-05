#!/bin/bash
# Real full-screen simulator captures for the store listings (demo data only), one simulator at a time, shut down after.
#   apple/scripts/store-captures.sh [out-dir]    (default: design/screens/store-raw)
# iPhone 17 Pro Max = 1320x2868 (6.9"), iPad Pro 13" (M5) = 2064x2752. Runs apple/iOS StoreCaptureTests with a clean status bar.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"; out="${1:-$root/design/screens/store-raw}"; mkdir -p "$out"
cd "$root/apple/iOS"
run() { # name udid
  xcrun simctl shutdown all >/dev/null 2>&1 || true
  xcrun simctl boot "$2"; xcrun simctl bootstatus "$2" -b >/dev/null
  xcrun simctl status_bar "$2" override --time 9:41 --batteryState charged --batteryLevel 100 --wifiBars 3 --cellularBars 4 --cellularMode active
  xcrun simctl ui "$2" appearance dark
  TEST_RUNNER_SNAPEYE_STORE_SHOTS="$out" nice xcodebuild test -scheme SnapEyeUI -destination "id=$2" -only-testing:SnapEyeUITests/StoreCaptureTests >"${TMPDIR:-/tmp}/store-$1.log" 2>&1 || { tail -30 "${TMPDIR:-/tmp}/store-$1.log"; xcrun simctl shutdown all; exit 1; }
  xcrun simctl shutdown all
}
run iphone "${IPHONE_UDID:-74EE8110-78B0-4F90-BF78-3A4321BEF1E1}"
run ipad "${IPAD_UDID:-CA5BC637-54E1-4DCF-80D9-61DCBF55A37C}"
ls -l "$out"
