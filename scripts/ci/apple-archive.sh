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
version=$(scripts/version.sh core); build=$(scripts/version.sh build)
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
# The archived app must not take a paid plan from a test option (no-test-plan.sh); stops before anything is exported.
no_test_plan() {
  local app="$archive/Products/Applications/SnapEye.app"
  if [ "$platform" = macos ]; then scripts/ci/no-test-plan.sh "$app/Contents/MacOS/SnapEye"; else scripts/ci/no-test-plan.sh "$app/SnapEye"; fi
}
if [ -n "${ASC_KEY_FILE:-}" ] && [ -n "${ASC_KEY_ID:-}" ] && [ -n "${ASC_ISSUER_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]; then
  auth=(-allowProvisioningUpdates -authenticationKeyPath "$ASC_KEY_FILE" -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
  xcodebuild archive -project "$dir/SnapEye.xcodeproj" -scheme SnapEye -configuration Release -destination "$dest" \
    -archivePath "$archive" DEVELOPMENT_TEAM="$APPLE_TEAM_ID" CODE_SIGN_IDENTITY="Apple Development" "${common[@]}" "${auth[@]}"
  no_test_plan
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
  # When Xcode may not renew its managed profiles (the key lacks cloud signing access), export with profiles made in the
  # portal: EXPORT_PROFILES_IOS / EXPORT_PROFILES_MACOS="bundle.id=Profile name;bundle.id=Profile name", installed in ~/Library/MobileDevice/Provisioning Profiles.
  profiles_var="EXPORT_PROFILES_$(echo "$platform" | tr a-z A-Z)"
  if [ -n "${!profiles_var:-}" ]; then
    python3 -I - "$plist" "${!profiles_var}" "$platform" <<'PY'
import plistlib, sys
path, spec, platform = sys.argv[1:4]
d = plistlib.load(open(path, "rb"))
d["signingStyle"] = "manual"
d["signingCertificate"] = "Apple Distribution"
d["provisioningProfiles"] = dict(item.split("=", 1) for item in spec.split(";") if item)
if platform == "macos":
    d["installerSigningCertificate"] = "3rd Party Mac Developer Installer"
plistlib.dump(d, open(path, "wb"))
PY
  fi
  # Swift package resource bundles (MillerKit_MillerKit.bundle) come out of the archive signed with the
  # development identity and the export leaves them alone, which App Store Connect rejects (ITMS-90284:
  # "must be signed with the certificate that is contained in the provisioning profile"). Sign every
  # nested bundle that is not already Apple Distribution with the app's own distribution identity first.
  dist_id=$(security find-identity -v -p codesigning | awk -F'"' '/Apple Distribution: .*\('"$APPLE_TEAM_ID"'\)/ {if(!d){print $2; d=1}}')
  app_in_archive=$(ls -d "$archive"/Products/Applications/*.app)
  while IFS= read -r nested; do
    authority=$(codesign -dvv "$nested" 2>&1 | awk -F= '/^Authority=/ {if(!d){print $2; d=1}}') || true
    case "$authority" in "Apple Distribution:"*) continue ;; esac
    if [ -n "$dist_id" ]; then
      codesign --force --sign "$dist_id" --timestamp=none "$nested"
    elif ! find "$nested" -type f -exec file {} + | grep -q 'Mach-O'; then
      # Cloud signing (CI) holds no distribution certificate on the runner. A resource-only bundle (no executable) needs no
      # signature of its own: the app's seal covers it as a resource. Remove the development one.
      codesign --remove-signature "$nested"
    else
      echo "::error::$nested has code, is signed by '$authority', and no Apple Distribution identity for team $APPLE_TEAM_ID is available"; exit 1
    fi
  done < <(find "$app_in_archive" -name '*.bundle' -type d)
  xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/export-$platform" -exportOptionsPlist "$plist" "${auth[@]}"
  src=$(ls "$out/export-$platform"/*."$ext")
  # Every piece of nested code must carry the same Apple Distribution authority and team as the app, or fail
  # before anything is uploaded.
  check=$(mktemp -d)
  if [ "$ext" = ipa ]; then unzip -q "$src" -d "$check"; root=$(ls -d "$check"/Payload/*.app)
  else pkgutil --expand-full "$src" "$check/pkg"; root=$(find "$check/pkg" -name '*.app' -maxdepth 4 | head -1); fi
  want=$(codesign -dvv "$root" 2>&1 | awk -F= '/^Authority=Apple Distribution/ {if(!d){print $2; d=1}}')
  [ -n "$want" ] || { echo "::error::the exported app is not signed by an Apple Distribution identity"; exit 1; }
  bad=0
  while IFS= read -r nested; do
    got=$(codesign -dvv "$nested" 2>&1 | awk -F= '/^Authority=/ {if(!d){print $2; d=1}}') || true
    team=$(codesign -dvv "$nested" 2>&1 | awk -F= '/^TeamIdentifier=/ {if(!d){print $2; d=1}}') || true
    case "$nested" in *.bundle) [ -n "$got" ] || continue ;; esac   # an unsigned resource-only bundle is covered by the app's seal
    if [ "$got" != "$want" ] || [ "$team" != "$APPLE_TEAM_ID" ]; then echo "::error::$nested is signed by '$got' (team $team), expected '$want' ($APPLE_TEAM_ID)"; bad=1; fi
  done < <(find "$root" \( -name '*.bundle' -o -name '*.framework' -o -name '*.appex' -o -name '*.systemextension' -o -name '*.xpc' -o -name '*.app' -o -name '*.dylib' \) -not -path "$root")
  # Sharing plans between the apps needs these in the signed app, and automatic signing can leave out what the App ID lacks.
  ent=$(codesign -d --entitlements - --xml "$root" 2>/dev/null | plutil -convert xml1 -o - -) || ent=""
  for need in iCloud.com.blainemiller.suite CloudKit "$APPLE_TEAM_ID.com.blainemiller.suite" "$APPLE_TEAM_ID.com.blainemiller.suite.entitlement"; do
    grep -qF "<string>$need</string>" <<<"$ent" || { echo "::error::the signed app lacks the entitlement $need (App ID com.blainemiller.snapeye: iCloud with that container)"; bad=1; }
  done
  rm -rf "$check"
  [ "$bad" = 0 ] || exit 1
  cp "$src" "$out/SnapEye-$version-$platform-appstore.$ext"
  echo "signed: $out/SnapEye-$version-$platform-appstore.$ext (build $build)"
else
  echo "::notice title=Unsigned dry run::no App Store Connect API key, so $platform is archived unsigned and not exported"
  xcodebuild archive -project "$dir/SnapEye.xcodeproj" -scheme SnapEye -configuration Release -destination "$dest" \
    -archivePath "$archive" CODE_SIGNING_ALLOWED=NO "${common[@]}"
  no_test_plan
  echo "unsigned archive: $archive (build $build)"
fi
