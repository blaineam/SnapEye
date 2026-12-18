#!/usr/bin/env bash
# One xcodebuild UI-test step that can tell "the runner did not start" from a real failure.
#
#   scripts/ci/xcuitest.sh <label> <logdir> <simulator udid or -> -- <xcodebuild arguments, without -resultBundlePath>
#
# The full output and the .xcresult of every attempt stay in <logdir>. If the step fails and not one test started (no
# "Test Case" line) and it was not a build failure, it is retried ONCE (after shutting down and erasing the simulator).
# A run in which any test started is never retried. A retry is written to the job summary.
# The app's own diary (/tmp/snapeye-diag.log: start steps, main-thread watchdog, engine call timings) is copied into
# <logdir> whenever the step does not pass at once, so it is in the uploaded artifact whole, not only as the filtered lines
# the workflow prints.
set -uo pipefail
label=$1 logdir=$2 udid=$3; shift 3; [ "${1:-}" = "--" ] && shift
mkdir -p "$logdir"
filter='CLIPDIAG|RECDIAG|COLDOPEN|UITREE-ON-FAILURE|ids found|error:|Test Case.*(passed|failed)|Failing tests|TEST (SUCCEEDED|FAILED)|^[[:space:]]+SnapEye'
keep_diary() { if [ -f /tmp/snapeye-diag.log ]; then cp /tmp/snapeye-diag.log "$logdir/$label-app-diary.log" 2>/dev/null || true; fi; }
trap keep_diary EXIT
summary() { if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$1" >> "$GITHUB_STEP_SUMMARY"; fi; echo "$1"; }

attempt() {
  local n=$1; shift
  rm -rf "$logdir/$label-$n.xcresult"
  xcodebuild "$@" -resultBundlePath "$logdir/$label-$n.xcresult" > "$logdir/$label-$n.log" 2>&1
  local rc=$?
  grep -E "$filter" "$logdir/$label-$n.log" | cut -c1-1500 | tail -200
  return $rc
}

attempt 1 "$@" && { trap - EXIT; exit 0; }
rc=$?
log="$logdir/$label-1.log"
if grep -q "Test Case '" "$log"; then
  summary "UI tests ($label): failed after tests started; not retried."
  exit "$rc"
fi
if grep -qE "BUILD FAILED|\.swift:[0-9]+:[0-9]+: error:" "$log"; then
  summary "UI tests ($label): the build failed; not retried."
  exit "$rc"
fi
summary "UI tests ($label): THE RUNNER DID NOT START (no test began, exit $rc). Retrying once."
echo "---- last 80 lines of the first attempt ----"; tail -80 "$log" | cut -c1-600
if [ -n "${GITHUB_ENV:-}" ]; then echo "XCUITEST_RETRIED=1" >> "$GITHUB_ENV"; fi
if [ "$udid" != "-" ]; then
  xcrun simctl shutdown all || true
  xcrun simctl erase "$udid" || true
  xcrun simctl boot "$udid" || true
  xcrun simctl bootstatus "$udid" -b || true
fi
attempt 2 "$@"; rc=$?
if [ "$rc" = 0 ]; then summary "UI tests ($label): passed on the retry."; exit 0; fi
summary "UI tests ($label): failed again on the retry (exit $rc)."
exit "$rc"
