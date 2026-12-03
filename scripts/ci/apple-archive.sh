#!/usr/bin/env bash
# Archive and export the App Store builds. Used by .github/workflows/build-apple-stores.yml, and by hand:
#   scripts/ci/apple-archive.sh ios|macos OUTDIR           unsigned archive only (dry run: proves it builds)
#   ASC_KEY_FILE=... ASC_KEY_ID=... ASC_ISSUER_ID=... APPLE_TEAM_ID=... scripts/ci/apple-archive.sh ios|macos OUTDIR
#     signed with Xcode's cloud-managed signing (-allowProvisioningUpdates + the App Store Connect API key) and
#     exported as .ipa (iOS) or .pkg (macOS) for the App Store. Nothing is uploaded here.
# The build number is "<code>.<run>" (scripts/version.sh code, then GITHUB_RUN_NUMBER) so a re-run of the same
# version still uploads; the marketing version is X.Y.Z from VERSION. The camera extension and the broadcast
# extension take the same numbers from the command line, as App Store Connect requires.
set -euo pipefail
cd "$(dirname "$0")/../.."
platform=${1:?ios or macos}; out=${2:?output dir}
mkdir -p "$out"; out=$(cd "$out" && pwd)
version=$(scripts/version.sh core); build="$(scripts/version.sh code).${GITHUB_RUN_NUMBER:-0}"
case "$platform" in
  ios)   dir=apple/iOS;   dest='generic/platform=iOS';   export_method=app-store-connect; ext=ipa ;;
  macos) dir=apple/macOS; dest='generic/platform=macOS'; export_method=app-store-connect; ext=pkg ;;
  *) echo "unknown platform $platform" >&2; exit 2 ;;
esac
# The apps link the Studio engine host (a Rust xcframework): build it first, with its three Apple targets
export PATH="$HOME/.cargo/bin:$PATH"
rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
apple/scripts/build-studio-xcframework.sh
(cd "$dir" && xcodegen generate --quiet)
common=(MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$build")
archive="$out/SnapEye-$platform.xcarchive"
if [ -n "${ASC_KEY_FILE:-}" ] && [ -n "${ASC_KEY_ID:-}" ] && [ -n "${ASC_ISSUER_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
  auth=(-allowProvisioningUpdates -authenticationKeyPath "$ASC_KEY_FILE" -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
  xcodebuild archive -project "$dir/SnapEye.xcodeproj" -scheme SnapEye -configuration Release -destination "$dest" \
    -archivePath "$archive" DEVELOPMENT_TEAM="$APPLE_TEAM_ID" CODE_SIGN_IDENTITY="Apple Development" "${common[@]}" "${auth[@]}"
  plist="$out/ExportOptions-$platform.plist"
  cat > "$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>$export_method</string>
  <key>teamID</key><string>$APPLE_TEAM_ID</string>
  <key>signingStyle</key><string>automatic</string>
  <key>uploadSymbols</key><true/>
  <key>destination</key><string>export</string>
</dict></plist>
PLIST
  xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/export-$platform" -exportOptionsPlist "$plist" "${auth[@]}"
  src=$(ls "$out/export-$platform"/*."$ext")
  cp "$src" "$out/SnapEye-$version-$platform-appstore.$ext"
  echo "signed: $out/SnapEye-$version-$platform-appstore.$ext (build $build)"
else
  echo "::notice title=Unsigned dry run::no App Store Connect API key, so $platform is archived unsigned and not exported"
  xcodebuild archive -project "$dir/SnapEye.xcodeproj" -scheme SnapEye -configuration Release -destination "$dest" \
    -archivePath "$archive" CODE_SIGNING_ALLOWED=NO "${common[@]}"
  echo "unsigned archive: $archive (build $build)"
fi
