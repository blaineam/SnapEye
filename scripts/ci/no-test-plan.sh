#!/usr/bin/env bash
# A program that ships must not know the scripted tests' stand-in for a paid plan
# (`SNAPEYE_TEST_PLAN`, debug builds only: crates/snapeye-app/src/plan.rs). Looks for the variable's
# name in each program given. It must find a plan's name there first, so a file it cannot read into
# (packed, or not the app at all) fails instead of passing.
# usage: no-test-plan.sh program...
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: $0 program..."; exit 2; }
for f in "$@"; do
  [ -f "$f" ] || { echo "$f: no such file"; exit 1; }
  LC_ALL=C grep -aq "snapeye-studio-yearly" "$f" || { echo "$f: not the app, or it cannot be searched"; exit 1; }
  if LC_ALL=C grep -aq "SNAPEYE_TEST_PLAN" "$f"; then
    echo "$f: takes a plan from SNAPEYE_TEST_PLAN; only a debug build may"; exit 1
  fi
  echo "$f: takes no plan from the environment"
done
