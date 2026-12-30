#!/bin/zsh
# Runs the native Mac app's unit and UI suites in a macOS guest (Tart), not on the owner's host Mac: the build happens on the host
# (warm caches, `build-for-testing`), the guest only runs `xcodebuild test-without-building`, like the QA VM does for macOS suites.
# The UI tests use the fake capture source (--fake-capture): Screen Recording, camera and microphone prompts cannot be answered in a guest.
#
#   scripts/fast/mac-ci.sh [unit|ui|both] [-only-testing:Target/Class/test ...]
#
# Needs the Tart guest "snapeye-ci" (shared with scripts/fast/ios-ci.sh; made on first use from soren27: 3 CPUs, 8 GB, user admin,
# key ~/.ssh/soren_vm_ed25519). Run one lane at a time: both scripts use the same guest.
set -u
cd "${0:A:h}/../.."
export PATH="$HOME/.cargo/bin:$PATH"
what="${1:-both}"; shift 2>/dev/null
extra=("$@")
VM=snapeye-ci; DD=/tmp/snapeye-mac-dd
KEY="$HOME/.ssh/soren_vm_ed25519"
DEVDIR=/Applications/Xcode.app/Contents/Developer

tart list 2>/dev/null | grep -q " $VM " || { tart clone soren27 $VM && tart set $VM --cpu 3 --memory 8192; }
tart list | grep " $VM " | grep -q running || { (nohup tart run --no-graphics $VM >/tmp/snapeye-ci-vm.log 2>&1 &); }
ip=""; for _ in {1..60}; do ip=$(tart ip $VM 2>/dev/null) && [ -n "$ip" ] && break; sleep 3; done
g() { ssh -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o ConnectTimeout=10 -o BatchMode=yes -i "$KEY" admin@"$ip" "$@"; }
for _ in {1..40}; do g true 2>/dev/null && break; sleep 3; done
g true || { echo "guest $VM unreachable at $ip" >&2; exit 75; }
echo "guest $ip: $(g sysctl -n hw.ncpu) cpus"

# build on the host: the Rust libraries, the project, then the test products
export CARGO_TARGET_DIR="$PWD/target"
apple/macOS/scripts/build-studio-lib.sh >/tmp/mac-ci-libs.log 2>&1 || { tail -5 /tmp/mac-ci-libs.log; echo "studio lib build failed"; exit 2; }
apple/macOS/scripts/build-clean-lib.sh >>/tmp/mac-ci-libs.log 2>&1 || { tail -5 /tmp/mac-ci-libs.log; echo "clean lib build failed"; exit 2; }
(cd apple/macOS && xcodegen generate >/dev/null) || exit 1
(cd apple/macOS && nice xcodebuild build-for-testing -project SnapEye.xcodeproj -scheme SnapEye -destination 'platform=macOS' -derivedDataPath $DD \
   CODE_SIGN_IDENTITY=- CODE_SIGNING_REQUIRED=YES 2>&1 | tee /tmp/mac-ci-build.log | grep -E "error:|TEST BUILD") || true
grep -q "TEST BUILD SUCCEEDED" /tmp/mac-ci-build.log || { echo "BUILD FAILED: not running stale products"; exit 2; }
g "mkdir -p $DD" && rsync -a --delete -e "ssh -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -i $KEY" $DD/Build/Products/ admin@"$ip":$DD/Build/Products/ || exit 1
# the tests read shared fixtures from the source tree (their #filePath): same absolute path in the guest
src="$PWD"; g "sudo -n mkdir -p '$src' && sudo -n chown -R admin '$src'" && rsync -aR -e "ssh -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -i $KEY" --include='*/' --include='*.json' --include='*.pptx' --include='*.pdf' --include='*.mp4' --include='*.png' --include='*.jpg' --include='*.md' --include='*.txt' --exclude='*' design/demo-studio apple/macOS/AppTests apple/macOS/UITests crates/studio-slides/tests/decks admin@"$ip":"$src"/ 2>/dev/null

# the hardened-runtime ad hoc runner cannot load the ad hoc test bundle in the guest (library validation: "different Team IDs"): sign the runner without it
g "cd $DD/Build/Products/Debug && codesign --force --deep --sign - SnapEyeUITests-Runner.app" >/dev/null 2>&1 || true
# a permission prompt left from an earlier run covers the app window and makes its controls "not hittable": clear it first
g "killall UserNotificationCenter" >/dev/null 2>&1 || true
only=()
case "$what" in unit) only=(-only-testing:SnapEyeAppTests);; ui) only=(-only-testing:SnapEyeUITests);; esac
xr=$(g "ls $DD/Build/Products/SnapEye_*.xctestrun | head -1")
echo "=== mac $what ($xr)"
g "export DEVELOPER_DIR=$DEVDIR; xcodebuild test-without-building -xctestrun '$xr' -destination 'platform=macOS' ${only[*]} ${extra[*]} > /tmp/mac-ci.log 2>&1; rc=\$?; grep -E 'error:|Test Case.*(failed)|Failing tests|Executed [0-9]+ tests|TEST (SUCCEEDED|FAILED)' /tmp/mac-ci.log | grep -v linkd | cut -c1-400 | tail -80; exit \$rc"
rc=$?
echo "(the full log stays in the guest at /tmp/mac-ci.log)"
exit $rc
