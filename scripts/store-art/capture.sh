#!/usr/bin/env bash
# The captures inside the App Store pictures, in every listing language, from the sample studio only (demo data, no accounts).
#
#   scripts/store-art/capture.sh iphone|ipad|mac      CAP_LOCALES="" takes English alone
#
# Writes design/screens/store-capture/<lang>/<device>-<scene>.jpg, which render.py frames, and the same pictures as
# store-shots/<device>/[<locale>/]NN-<scene>.png for the checks in blaineam/ark (screenshots/ci).
set -euo pipefail
cd "$(dirname "$0")/../.."; root="$PWD"
leg="${1:?iphone, ipad or mac}"
raw="$(mktemp -d)"; dd="${TMPDIR:-/tmp}/snapeye-store-$leg"; log="${SHOTS_LOG:-$dd.log}"
langs="en de es fr it ja ko pt-BR zh-Hans"; [ -n "${CAP_LOCALES-all}" ] || langs=en
locale() { case "$1" in de) echo de-DE ;; es) echo es-ES ;; fr) echo fr-FR ;; *) echo "$1" ;; esac; }
if [ "$leg" = mac ]; then
  apple/macOS/scripts/build-clean-lib.sh >>"$log" 2>&1
  # Unsigned, so without the sandbox: the app writes its pictures straight into this script's folder.
  (cd apple/macOS && xcodegen generate >/dev/null && xcodebuild -project SnapEye.xcodeproj -scheme SnapEye -configuration Release \
    -derivedDataPath "$dd" CODE_SIGNING_ALLOWED=NO build >>"$log" 2>&1)
  app="$dd/Build/Products/Release/SnapEye.app/Contents/MacOS/SnapEye"
  for l in $langs; do "$app" --store-art "$raw" -AppleLanguages "($l)" -AppleLocale "$l"; done
  scenes="studio:mac-3-studio mixer:mac-4-mixer title-designer:mac-5-title-designer presenter:mac-6-presenter recording-review:mac-7-recording-review"
  key=mac
else
  name="iPhone 17 Pro Max"; key=iphone-6.9; [ "$leg" = ipad ] && { name="iPad Pro 13-inch (M5)"; key=ipad-13; }
  udid="$(xcrun simctl list devices available -j | python3 -I -c 'import json,sys
d = json.load(sys.stdin)["devices"]
v = lambda r: [int(n) for n in r.rsplit("iOS-", 1)[-1].split("-")]
print([x["udid"] for r in sorted((r for r in d if "iOS-" in r), key=v) for x in d[r] if x["name"] == sys.argv[1]][-1])' "$name")"
  xcrun simctl boot "$udid" 2>/dev/null || true; xcrun simctl bootstatus "$udid" -b >/dev/null
  xcrun simctl status_bar "$udid" override --time 9:41 --batteryState charged --batteryLevel 100 --wifiBars 3 --cellularBars 4 --cellularMode active
  xcrun simctl ui "$udid" appearance dark
  if [ ! -d apple/build/StudioHost.xcframework ]; then
    rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim; apple/scripts/build-studio-xcframework.sh >>"$log" 2>&1
  fi
  cd apple/iOS; xcodegen generate >/dev/null
  run() { xcodebuild "$@" -project SnapEye.xcodeproj -scheme SnapEyeUI -destination "id=$udid" -derivedDataPath "$dd" \
    CODE_SIGNING_ALLOWED=YES CODE_SIGN_IDENTITY=- GCC_TREAT_WARNINGS_AS_ERRORS=NO >>"$log" 2>&1; }
  run build-for-testing
  for l in $langs; do
    ok=; for try in 1 2; do
      TEST_RUNNER_SNAPEYE_STORE_SHOTS="$raw" TEST_RUNNER_SNAPEYE_LANG="$l" \
        run test-without-building -only-testing:SnapEyeUITests/StoreCaptureTests/testStudioStoreSet && { ok=1; break; }
      echo "$leg $l: try $try failed"; grep -E "error:|XCTAssert" "$log" | tail -5
    done
    [ -n "$ok" ] || exit 1
    echo "$leg $l: done"
  done
  cd "$root"
  scenes="studio:$leg-studio titles:$leg-titles audio:$leg-audio stills:$leg-stills remote-control:$leg-remote-control"
fi

for l in $langs; do
  to="store-shots/$key"; [ "$l" = en ] || to="$to/$(locale "$l")"; mkdir -p "$to" "design/screens/store-capture/$l"; n=0
  for s in $scenes; do
    n=$((n + 1)); f="${s#*:}"
    src="$raw/$l/$f.png"; [ -f "$src" ] || src="$raw/$l/$f.jpg"
    [ -f "$src" ] || { echo "missing: $l $f"; exit 1; }
    sips -s format png "$src" --out "$to/$(printf '%02d' $n)-${s%%:*}.png" >/dev/null
    sips -s format jpeg -s formatOptions 90 "$src" --out "design/screens/store-capture/$l/$f.jpg" >/dev/null
  done
done
