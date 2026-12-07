#!/usr/bin/env bash
# Run the five-minute Windows/Linux compile check (compile-check.yml) and wait for it:
#   scripts/ci/check.sh [ref]
# Use it before starting a wave; it catches "the app no longer builds off the Mac" in minutes.
set -euo pipefail
REF="${1:-main}"
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
gh workflow run compile-check.yml --ref "$REF" >/dev/null
id=""
for _ in 1 2 3 4 5 6; do sleep 8
  id=$(gh run list --workflow compile-check.yml --event workflow_dispatch --limit 5 --json databaseId,createdAt --jq "[.[]|select(.createdAt >= \"$now\")][0].databaseId")
  [ -n "$id" ] && [ "$id" != null ] && break; done
echo "compile check run $id"
gh run watch "$id" --exit-status --interval 90 >/dev/null 2>&1 && echo "compile check: PASS" || { echo "compile check: FAIL"; gh run view "$id" --json jobs --jq '.jobs[]|select(.conclusion=="failure")|"  failed: \(.name) \(.databaseId)"'; exit 1; }
