#!/bin/bash
set -euo pipefail

# SnapEye: build, sign, (optionally) notarise and package the non-App-Store DMG (ReleaseDirect configuration).
# Same flags and layout as Glint/Blip's build-dmg.sh.
#
#   scripts/build-dmg.sh                  # build + sign + notarise when credentials exist
#   scripts/build-dmg.sh --skip-notarize  # build + sign only
#   scripts/build-dmg.sh --setup          # store notarytool credentials in the keychain
#   scripts/build-dmg.sh --out DIR        # output directory (default apple/macOS/dist)
#
# Signing: SIGN_IDENTITY env if set, otherwise the first "Developer ID Application" certificate in the keychain,
# otherwise ad hoc. An ad hoc DMG is labelled in its file name (SnapEye-adhoc.dmg) and can not be notarised.
# Notarisation uses the notarytool keychain profile "SnapEye" (created by --setup) and is skipped, with a
# message, when that profile does not exist.

cd "$(dirname "$0")/.."

APP_NAME="SnapEye"
VOLNAME="SnapEye"
CREDENTIALS_PROFILE="SnapEye"
OUT_DIR="dist"
SKIP_NOTARIZE=false
RUN_SETUP=false
while [ $# -gt 0 ]; do
    case $1 in
        --skip-notarize) SKIP_NOTARIZE=true ;;
        --setup) RUN_SETUP=true ;;
        --out) OUT_DIR="$2"; shift ;;
        *) echo "unknown argument: $1"; exit 2 ;;
    esac
    shift
done
mkdir -p "$OUT_DIR"; OUT_DIR=$(cd "$OUT_DIR" && pwd)
ASSETS_DIR="$OUT_DIR/assets"

# The keychain can hold several certificates with the same name, so sign by the SHA-1 of the first one.
detect_identity() {
    security find-identity -v -p codesigning | grep "Developer ID Application" | head -1 | awk '{print $2}' || true
}
DEVELOPER_ID_APP="${SIGN_IDENTITY:-$(detect_identity)}"
IDENTITY_LABEL="$DEVELOPER_ID_APP"
if [ -n "$DEVELOPER_ID_APP" ] && [ "$DEVELOPER_ID_APP" != "-" ] && [[ "$DEVELOPER_ID_APP" =~ ^[0-9A-F]{40}$ ]]; then
    IDENTITY_LABEL=$(security find-identity -v -p codesigning | grep "$DEVELOPER_ID_APP" | sed 's/.*"\(.*\)".*/\1/' | head -1)
fi
TEAM_ID=""
if [ -n "$DEVELOPER_ID_APP" ] && [ "$DEVELOPER_ID_APP" != "-" ]; then
    TEAM_ID=$(echo "$IDENTITY_LABEL" | grep -oE '\([A-Z0-9]+\)$' | tr -d '()' || true)
    echo "Developer ID: $IDENTITY_LABEL ($DEVELOPER_ID_APP)"
else
    echo "WARNING: no Developer ID Application certificate: building AD HOC signed (not notarisable, Gatekeeper will refuse it)."
    DEVELOPER_ID_APP="-"
fi

if [ "$RUN_SETUP" = true ]; then
    echo "=== Notarytool credential setup ==="
    if [ -z "$TEAM_ID" ]; then echo "Enter your Apple Developer Team ID:"; read -r TEAM_ID; else echo "Team ID: $TEAM_ID"; fi
    echo "You need an app-specific password from appleid.apple.com."
    xcrun notarytool store-credentials "$CREDENTIALS_PROFILE" --team-id "$TEAM_ID"
    echo "Stored as \"$CREDENTIALS_PROFILE\". Run scripts/build-dmg.sh to build and notarise."
    exit 0
fi

if [ "$SKIP_NOTARIZE" = false ] && [ "$DEVELOPER_ID_APP" != "-" ]; then
    if ! xcrun notarytool history --keychain-profile "$CREDENTIALS_PROFILE" >/dev/null 2>&1; then
        echo "WARNING: no notarytool profile \"$CREDENTIALS_PROFILE\" (run --setup). Continuing without notarisation."
        SKIP_NOTARIZE=true
    fi
fi

# --- brand assets: DMG background from the icon master -------------------------------------------------
mkdir -p "$ASSETS_DIR"
REPO_ROOT=$(cd ../.. && pwd)
swift scripts/generate-dmg-background.swift "$REPO_ROOT/docs/assets/icon-512.png" "$ASSETS_DIR/dmg-background.png"

# --- build ---------------------------------------------------------------------------------------------
echo "=== Building $APP_NAME (ReleaseDirect) ==="
xcodegen generate >/dev/null
TS_FLAG="--timestamp"; [ "$DEVELOPER_ID_APP" = "-" ] && TS_FLAG="--timestamp=none"
xcodebuild -project SnapEye.xcodeproj -scheme SnapEye -configuration ReleaseDirect \
    -derivedDataPath "$OUT_DIR/dd" CODE_SIGN_IDENTITY="$DEVELOPER_ID_APP" CODE_SIGNING_REQUIRED=YES \
    CODE_SIGN_STYLE=Manual CODE_SIGN_INJECT_BASE_ENTITLEMENTS=NO OTHER_CODE_SIGN_FLAGS="$TS_FLAG" build >"$OUT_DIR/xcodebuild.log" 2>&1 \
    || { tail -30 "$OUT_DIR/xcodebuild.log"; exit 1; }
SRC_APP="$OUT_DIR/dd/Build/Products/ReleaseDirect/$APP_NAME.app"
[ -d "$SRC_APP" ] || { echo "could not find $APP_NAME.app"; exit 1; }
STAGE_DIR=$(mktemp -d /tmp/snapeye-build.XXXXXX)
APP_PATH="$STAGE_DIR/$APP_NAME.app"
cp -R "$SRC_APP" "$APP_PATH"
xattr -cr "$APP_PATH" 2>/dev/null || true
codesign --verify --strict --deep "$APP_PATH"
echo "  Signed: $([ "$DEVELOPER_ID_APP" = "-" ] && echo ad hoc || echo "$IDENTITY_LABEL")"

# --- styled DMG ----------------------------------------------------------------------------------------
echo "=== Creating DMG ==="
DMG_NAME="$APP_NAME.dmg"; [ "$DEVELOPER_ID_APP" = "-" ] && DMG_NAME="$APP_NAME-adhoc.dmg"
DMG_PATH="$OUT_DIR/$DMG_NAME"
DMG_TEMP="$STAGE_DIR/snapeye-temp.dmg"
rm -f "$DMG_PATH"
SIZE_MB=$(( $(du -sm "$APP_PATH" | cut -f1) + 40 ))
hdiutil detach "/Volumes/$VOLNAME" -force >/dev/null 2>&1 || true
hdiutil create -volname "$VOLNAME" -fs HFS+ -size "${SIZE_MB}m" "$DMG_TEMP" -quiet
ATTACH_OUT=$(hdiutil attach -readwrite -noverify "$DMG_TEMP")
DEVICE=$(echo "$ATTACH_OUT" | head -1 | awk '{print $1}')
VOLUME="/Volumes/$VOLNAME"
cp -R "$APP_PATH" "$VOLUME/"
rm -f "$VOLUME/Applications"
ln -s /Applications "$VOLUME/Applications"
mkdir -p "$VOLUME/.background"
COPYFILE_DISABLE=1 cp "$ASSETS_DIR/dmg-background.png" "$VOLUME/.background/background.png"
SetFile -a V "$VOLUME/.background" 2>/dev/null || true
sleep 2
# Finder lays the window out. This step must succeed: an unstyled DMG is a broken release, so a failure here fails
# the build (it needs a GUI session; set SNAPEYE_ALLOW_UNSTYLED_DMG=1 to build without one on purpose, e.g. over ssh).
style_window() { osascript <<APPLESCRIPT
tell application "Finder"
    tell disk "$VOLNAME"
        open
        delay 2
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set bounds of container window to {200, 200, 860, 600}
        set viewOptions to icon view options of container window
        set arrangement of viewOptions to not arranged
        set icon size of viewOptions to 100
        set background picture of viewOptions to file ".background:background.png"
        set position of item "$APP_NAME.app" of container window to {165, 185}
        set position of item "Applications" of container window to {495, 185}
        close
        delay 1
        open
        delay 2
        close
    end tell
end tell
APPLESCRIPT
}
if ! style_window && { echo "Finder layout failed; trying once more"; sleep 5; ! style_window; }; then
    if [ "${SNAPEYE_ALLOW_UNSTYLED_DMG:-0}" = 1 ]; then
        echo "WARNING: Finder layout failed; building an UNSTYLED DMG (SNAPEYE_ALLOW_UNSTYLED_DMG=1)"
    else
        echo "FAIL: the Finder layout step failed, so the DMG would have no styled window" >&2
        hdiutil detach "$DEVICE" -force -quiet 2>/dev/null || true
        exit 1
    fi
fi
sync; sleep 2
hdiutil detach "$DEVICE" -quiet 2>/dev/null || hdiutil detach "$DEVICE" -force -quiet 2>/dev/null || true
hdiutil convert "$DMG_TEMP" -format UDZO -imagekey zlib-level=9 -o "$DMG_PATH" -quiet
[ "$DEVELOPER_ID_APP" != "-" ] && codesign --force --sign "$DEVELOPER_ID_APP" --timestamp "$DMG_PATH"
rm -rf "$STAGE_DIR"
echo "  DMG: $DMG_PATH ($(du -h "$DMG_PATH" | cut -f1))"

# --- notarise ------------------------------------------------------------------------------------------
if [ "$SKIP_NOTARIZE" = true ] || [ "$DEVELOPER_ID_APP" = "-" ]; then
    [ "$DEVELOPER_ID_APP" = "-" ] && echo "Skipping notarisation (ad hoc)"
    [ "$SKIP_NOTARIZE" = true ] && echo "Skipping notarisation (--skip-notarize or no credentials)"
    echo "Done (NOT notarised): $DMG_PATH"
    exit 0
fi
echo "=== Notarising ==="
xcrun notarytool submit "$DMG_PATH" --keychain-profile "$CREDENTIALS_PROFILE" --wait
xcrun stapler staple "$DMG_PATH"
echo "Done (notarised): $DMG_PATH"
