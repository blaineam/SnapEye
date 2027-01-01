#!/bin/zsh
# Mounts the DMG and checks what a user would see; with SNAPEYE_EXPECT_NOTARIZED=1 also the notarisation ticket.
set -euo pipefail
dmg="$1"; mnt=$(mktemp -d)
hdiutil attach "$dmg" -mountpoint "$mnt" -nobrowse -readonly >/dev/null
trap 'hdiutil detach "$mnt" >/dev/null 2>&1 || true' EXIT
app="$mnt/SnapEye.app"
[ -d "$app" ] && [ -L "$mnt/Applications" ] || { echo "FAIL: DMG layout"; exit 1; }
codesign --verify --strict --deep "$app"
ent=$(codesign -d --entitlements - --xml "$app" 2>/dev/null | plutil -convert xml1 -o - -)
echo "$ent" | grep -q "com.apple.security.app-sandbox" && { echo "FAIL: direct build must not be sandboxed"; exit 1; }
echo "$ent" | grep -q "com.apple.security.device.camera" || { echo "FAIL: camera entitlement"; exit 1; }
info=$(codesign -dv "$app" 2>&1); echo "$info" | grep -q "flags=.*runtime" || { echo "FAIL: hardened runtime off"; exit 1; }
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")" = com.blainemiller.snapeye ] || { echo "FAIL: bundle id"; exit 1; }
"${0:A:h}/../../../scripts/ci/no-test-plan.sh" "$app/Contents/MacOS/SnapEye"
if [ "${SNAPEYE_EXPECT_NOTARIZED:-0}" = 1 ]; then xcrun stapler validate "$dmg"; spctl -a -t open --context context:primary-signature -v "$dmg"; fi
# The styled window: the background image, and the Finder layout file that points at it and places the icons
if [ "${SNAPEYE_ALLOW_UNSTYLED_DMG:-0}" != 1 ]; then
    [ -f "$mnt/.background/background.png" ] || { echo "FAIL: no DMG background image"; exit 1; }
    [ -s "$mnt/.DS_Store" ] || { echo "FAIL: no Finder layout (.DS_Store); the DMG window is not styled"; exit 1; }
    grep -qa "background.png" "$mnt/.DS_Store" || { echo "FAIL: the Finder layout does not use the background image"; exit 1; }
fi
echo "DMG ok"
