#!/usr/bin/env bash
# Fast fix loop: run ONE workflow on your current commit without a full wave and without cancelling anyone.
#   scripts/ci/try.sh <workflow.yml> [name]   e.g. scripts/ci/try.sh linux.yml se-linux
# Pushes HEAD to the scratch branch ci/try-<name>-<workflow> (concurrency is per branch, so other
# workers' runs are never cancelled), dispatches the workflow there and waits. Exit 0 = all jobs passed.
# When it passes, push the same commit to main as usual; the scratch branch is deleted at the end.
set -euo pipefail
wf="${1:?workflow file, e.g. linux.yml}"; who="${2:-$(whoami)}"
br="ci/try-${who}-${wf%.yml}"
git push -q -f origin "HEAD:refs/heads/$br"
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
gh workflow run "$wf" --ref "$br" >/dev/null
id=""; for _ in 1 2 3 4 5 6 7 8; do sleep 8
  id=$(gh run list --workflow "$wf" --branch "$br" --event workflow_dispatch --limit 3 --json databaseId,createdAt --jq "[.[]|select(.createdAt >= \"$now\")][0].databaseId")
  [ -n "$id" ] && [ "$id" != null ] && break; done
[ -n "$id" ] && [ "$id" != null ] || { echo "no run started for $wf on $br"; exit 1; }
echo "run $id ($wf on $br); waiting"
gh run watch "$id" --interval 180 >/dev/null 2>&1 || true
gh run view "$id" --json conclusion,jobs --jq '"conclusion: " + (.conclusion//"?"), (.jobs[]|select(.conclusion=="failure")|"  FAILED " + (.databaseId|tostring) + "\t" + .name)'
ok=$(gh run view "$id" --json conclusion --jq .conclusion)
git push -q origin ":refs/heads/$br" || true
[ "$ok" = success ]
