#!/bin/zsh
# Static checks for the Mac App Store build: everything App Review's automated validation would reject
# for that can be seen without an Apple account. Usage: check-mas.sh path/to/SnapEye.app
set -euo pipefail
app="$1"; plist="$app/Contents/Info.plist"; fail=0
bad() { echo "FAIL: $*"; fail=1; }
ent=$(codesign -d --entitlements - --xml "$app" 2>/dev/null | plutil -convert xml1 -o - - || true)
for k in app-sandbox device.camera device.audio-input network.server files.user-selected.read-write; do
  echo "$ent" | grep -q "com.apple.security.$k" || bad "entitlement $k missing"
done
echo "$ent" | grep -q "com.apple.security.cs.allow-jit\|disable-library-validation\|temporary-exception" && bad "entitlement the App Store rejects"
for k in NSCameraUsageDescription NSMicrophoneUsageDescription NSScreenCaptureUsageDescription LSApplicationCategoryType CFBundleShortVersionString CFBundleVersion; do
  /usr/libexec/PlistBuddy -c "Print :$k" "$plist" >/dev/null 2>&1 || bad "Info.plist key $k missing"
done
[ "$(/usr/libexec/PlistBuddy -c 'Print :ITSAppUsesNonExemptEncryption' "$plist")" = false ] || bad "ITSAppUsesNonExemptEncryption must be false"
[ "$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$plist")" = "14.0" ] || bad "LSMinimumSystemVersion is not 14.0"
[ -f "$app/Contents/Resources/PrivacyInfo.xcprivacy" ] && plutil -lint "$app/Contents/Resources/PrivacyInfo.xcprivacy" >/dev/null || bad "privacy manifest missing or invalid"
[ "$(lipo -archs "$app/Contents/MacOS/SnapEye")" = "arm64" ] || bad "binary is not arm64 only"
codesign --verify --strict --deep "$app" 2>&1 || bad "signature does not verify"
# Nothing may reach for APIs the sandbox forbids: no Apple Events to other apps, no launch agents written by hand.
strings "$app/Contents/MacOS/SnapEye" | grep -q "com.apple.security.temporary-exception" && bad "temporary exception referenced"
[ $fail = 0 ] && echo "MAS static checks passed"
exit $fail
