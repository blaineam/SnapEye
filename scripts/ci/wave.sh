#!/usr/bin/env bash
# CI "waves": build and test workflows no longer run on every push. Start one after a batch of work:
#   scripts/ci/wave.sh start [ref]     dispatch wave.yml (one run that calls every build/test workflow)
#   scripts/ci/wave.sh report          one table of the newest dispatched run per workflow
# Waves use the GitHub API sparingly: one dispatch per workflow, one list call per workflow for the report.
set -euo pipefail
REF="${2:-main}"
DIR="${SNAPEYE_WAVE_DIR:-${TMPDIR:-/tmp}/snapeye-waves}"; mkdir -p "$DIR"
case "${1:-}" in
  start)
    sha=$(git rev-parse "origin/$REF" 2>/dev/null || git rev-parse "$REF")
    n=$(( $(ls "$DIR"/wave-*.json 2>/dev/null | sed 's/.*wave-\([0-9]*\).json/\1/' | sort -n | tail -1) + 1 ))
    now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    gh workflow run wave.yml --ref "$REF" >/dev/null || { echo "FAILED to dispatch wave.yml"; exit 1; }
    id=""
    for _ in 1 2 3 4 5 6; do sleep 8
      id=$(gh run list --workflow wave.yml --event workflow_dispatch --limit 5 --json databaseId,createdAt --jq "[.[]|select(.createdAt >= \"$now\")][0].databaseId")
      [ -n "$id" ] && [ "$id" != null ] && break; done
    printf '{"wave":%s,"sha":"%s","ref":"%s","started":"%s","run":"%s"}\n' "$n" "$sha" "$REF" "$now" "${id:-}" > "$DIR/wave-$n.json"
    echo "wave $n started on ${sha:0:9} at $now (run ${id:-unknown}); read it with: scripts/ci/wave.sh report $n" ;;
  report)
    n="${2:-$(ls "$DIR"/wave-*.json | sed 's/.*wave-\([0-9]*\).json/\1/' | sort -n | tail -1)}"
    f="$DIR/wave-$n.json"; [ -f "$f" ] || { echo "no wave $n"; exit 1; }
    id=$(python3 -c "import json;print(json.load(open('$f'))['run'])"); sha=$(python3 -c "import json;print(json.load(open('$f'))['sha'])")
    echo "wave $n on ${sha:0:9}, run $id"
    gh run view "$id" --json status,conclusion,jobs --jq '"status: " + .status + " " + (.conclusion // "-"),
      (.jobs | group_by(.conclusion // .status) | map("  " + (.[0].conclusion // .[0].status) + ": " + (length|tostring)) | .[]),
      "--- failed jobs",
      (.jobs[] | select(.conclusion=="failure") | "  " + (.databaseId|tostring) + "\t" + .name)' ;;
  *) sed -n '2,7p' "$0"; exit 2 ;;
esac
