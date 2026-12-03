#!/bin/zsh
# Builds SnapEye.dmg from the ReleaseDirect configuration.
#   make-dmg.sh [out-dir]        ad hoc signed (dry run, no secrets): proves the whole pipeline
#   SIGN_IDENTITY="Developer ID Application: ..." make-dmg.sh   signed for real (used by release-macos.yml)
set -euo pipefail
here=${0:A:h}/..; out=${1:-$here/dist}; mkdir -p "$out"; cd "$here"
identity=${SIGN_IDENTITY:--}
xcodegen generate >/dev/null
xcodebuild -project SnapEye.xcodeproj -scheme SnapEye -configuration ReleaseDirect -derivedDataPath "$out/dd" \
  CODE_SIGN_IDENTITY="$identity" CODE_SIGNING_REQUIRED=YES CODE_SIGN_STYLE=Manual OTHER_CODE_SIGN_FLAGS="--timestamp=none" build >/dev/null
app="$out/dd/Build/Products/ReleaseDirect/SnapEye.app"
codesign --verify --strict --deep "$app"
rm -rf "$out/stage" "$out/SnapEye.dmg"; mkdir "$out/stage"
cp -R "$app" "$out/stage/"; ln -s /Applications "$out/stage/Applications"
hdiutil create -volname SnapEye -srcfolder "$out/stage" -ov -format UDZO "$out/SnapEye.dmg" >/dev/null
echo "$out/SnapEye.dmg"
