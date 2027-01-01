#!/bin/zsh
# Runs the iOS unit and UI suites the way the GitHub macOS runner does: in a macOS guest (Tart) with 3 CPUs and 8 GB, so the
# simulator's software encoders compete for the same cores. The build happens on the host (warm caches); the guest only runs
# `xcodebuild test-without-building`, like the QA VM does for macOS suites.
#
#   scripts/fast/ios-ci.sh [unit|ui|both] [-only-testing:Target/Class/test ...]
#
# Needs: Tart guest "snapeye-ci" (made on first use from soren27: `tart clone soren27 snapeye-ci`, 3 CPUs, 8 GB, user admin,
# key ~/.ssh/soren_vm_ed25519), Xcode and the iOS simulator runtime in it (installed on first use).
set -u
cd "${0:A:h}/../.."
export PATH="$HOME/.cargo/bin:$PATH"
DEVICE="${IOS_CI_DEVICE:-iPhone 17}"   # e.g. IOS_CI_DEVICE='iPad mini (A17 Pro)' for the iPad run
what="${1:-both}"; shift 2>/dev/null
extra=("$@")
VM=snapeye-ci; DD=/tmp/snapeye-dd
KEY="$HOME/.ssh/soren_vm_ed25519"
DEVDIR=/Applications/Xcode.app/Contents/Developer

tart list 2>/dev/null | grep -q " $VM " || { tart clone soren27 $VM && tart set $VM --cpu 3 --memory 8192; }
tart list | grep " $VM " | grep -q running || { (nohup tart run --no-graphics $VM >/tmp/snapeye-ci-vm.log 2>&1 &); }
ip=""; for _ in {1..60}; do ip=$(tart ip $VM 2>/dev/null) && [ -n "$ip" ] && break; sleep 3; done
g() { ssh -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o ConnectTimeout=10 -o BatchMode=yes -i "$KEY" admin@"$ip" "$@"; }
for _ in {1..40}; do g true 2>/dev/null && break; sleep 3; done
g true || { echo "guest $VM unreachable at $ip" >&2; exit 75; }
echo "guest $ip: $(g sysctl -n hw.ncpu) cpus"

# runtime (once)
g "export DEVELOPER_DIR=$DEVDIR; xcrun simctl list runtimes | grep -q 'iOS 27'" || g "export DEVELOPER_DIR=$DEVDIR; xcodebuild -downloadPlatform iOS" || exit 1

# build on the host
[ -d apple/build/StudioHost.xcframework ] || apple/scripts/build-studio-xcframework.sh || exit 1
(cd apple/iOS && xcodegen generate >/dev/null) || exit 1
schemes=(); case "$what" in unit) schemes=(SnapEye);; ui) schemes=(SnapEyeUI);; *) schemes=(SnapEye SnapEyeUI);; esac
for s in $schemes; do
  (cd apple/iOS && nice xcodebuild build-for-testing -project SnapEye.xcodeproj -scheme $s -destination 'platform=iOS Simulator,id=9144D0F1-A017-4FBA-947E-E50A2A308E2A' -derivedDataPath $DD CODE_SIGNING_ALLOWED=YES CODE_SIGN_IDENTITY=- 2>&1 | tee /tmp/ios-ci-build-$s.log | grep -E "error:|TEST BUILD") || true
  grep -q "TEST BUILD SUCCEEDED" /tmp/ios-ci-build-$s.log || { echo "BUILD FAILED for $s: not running stale products"; exit 2; }
done
g "mkdir -p $DD" && rsync -a --delete -e "ssh -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -i $KEY" $DD/Build/Products/ admin@"$ip":$DD/Build/Products/ || exit 1
# UI tests read shared fixtures from the source tree (their #filePath): same absolute path in the guest
src="$PWD"; g "sudo -n mkdir -p '$src' && sudo -n chown -R admin '$src'" && rsync -aR -e "ssh -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -i $KEY" --include='*/' --include='*.json' --include='*.pptx' --include='*.pdf' --include='*.mjs' --include='*.h264' --include='*.mp4' --exclude='*' web-tests crates/studio-slides/tests/decks apple/iOS/UITests apple/iOS/Tests apple/SnapEyeKit/Tests admin@"$ip":"$src"/ 2>/dev/null   # rsync keeps each given path relative, so apple/... lands under $src/apple/...

# one simulator in the guest
udid=$(g "export DEVELOPER_DIR=$DEVDIR; xcrun simctl list devices available | grep -F \"$DEVICE (\" | head -1 | grep -oE '[0-9A-F-]{36}'")
[ -n "$udid" ] || udid=$(g "export DEVELOPER_DIR=$DEVDIR; xcrun simctl create \"ci-$DEVICE\" \"$DEVICE\" | tail -1")
rc=0
for s in $schemes; do
  xr=$(g "ls $DD/Build/Products/${s}_*.xctestrun | head -1")
  echo "=== $s ($xr)"
  g "export DEVELOPER_DIR=$DEVDIR; xcrun simctl erase $udid 2>/dev/null; xcrun simctl boot $udid 2>/dev/null; xcrun simctl bootstatus $udid -b >/dev/null 2>&1; ${IOS_CI_GALLERY:+TEST_RUNNER_SNAPEYE_GALLERY=$IOS_CI_GALLERY }xcodebuild test-without-building -xctestrun '$xr' -destination 'id=$udid' ${extra[*]} > /tmp/ios-ci-$s.log 2>&1; grep -E 'RECDIAG|CLIPDIAG|UITREE|error:|Test Case.*(passed|failed)|Failing tests|TEST (SUCCEEDED|FAILED)' /tmp/ios-ci-$s.log | cut -c1-400 | tail -300"   # the full log stays in the guest at /tmp/ios-ci-<scheme>.log
  g "export DEVELOPER_DIR=$DEVDIR; xcrun simctl shutdown all"
done
g 'cat /tmp/snapeye-diag.log 2>/dev/null | grep -E "WATCHDOG|launch|clip state|toggleCamera|source_add" | tail -40'
exit $rc
