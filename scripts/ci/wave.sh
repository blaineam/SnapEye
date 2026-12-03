#!/usr/bin/env bash
# CI "waves": build and test workflows no longer run on every push. Start one after a batch of work:
#   scripts/ci/wave.sh start [ref]     dispatch every build/test workflow on a ref (default: main)
#   scripts/ci/wave.sh report          one table of the newest dispatched run per workflow
# Waves use the GitHub API sparingly: one dispatch per workflow, one list call per workflow for the report.
set -euo pipefail
REF="${2:-main}"
STATE="${TMPDIR:-/tmp}/snapeye-wave.json"
# Workflows that make up a wave (release and security workflows are not part of it).
WORKFLOWS=(ci.yml windows-displays.yml windows-game-capture.yml linux.yml linux-packages.yml
  studio-audio.yml studio-speech.yml studio-clean.yml studio-video.yml studio-camera.yml studio-propresenter.yml vcam.yml studio-slides.yml studio-follow.yml
  android.yml apple.yml macos.yml)
case "${1:-}" in
  start)
    sha=$(git rev-parse "origin/$REF" 2>/dev/null || git rev-parse "$REF")
    now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    printf '{"sha":"%s","ref":"%s","started":"%s"}\n' "$sha" "$REF" "$now" > "$STATE"
    for w in "${WORKFLOWS[@]}"; do
      if [ -f ".github/workflows/$w" ]; then
        gh workflow run "$w" --ref "$REF" >/dev/null && echo "dispatched $w" || echo "FAILED to dispatch $w"
        sleep 2
      fi
    done
    echo "wave started on ${sha:0:9} at $now; read it with: scripts/ci/wave.sh report" ;;
  report)
    started=$(python3 -c "import json,sys;print(json.load(open('$STATE'))['started'])")
    sha=$(python3 -c "import json;print(json.load(open('$STATE'))['sha'])")
    echo "wave on ${sha:0:9}, started $started"
    for w in "${WORKFLOWS[@]}"; do
      [ -f ".github/workflows/$w" ] || continue
      gh run list --workflow "$w" --event workflow_dispatch --limit 3 --json databaseId,status,conclusion,createdAt,headSha \
        --jq "[.[]|select(.createdAt >= \"$started\")][0] | \"$w: \" + (if . == null then \"not started\" else (.status + \" \" + (.conclusion // \"-\") + \" run \" + (.databaseId|tostring)) end)"
    done ;;
  *) sed -n '2,7p' "$0"; exit 2 ;;
esac
