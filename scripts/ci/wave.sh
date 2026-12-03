#!/usr/bin/env bash
# CI "waves": build and test workflows no longer run on every push. Start one after a batch of work:
#   scripts/ci/wave.sh start [ref]     dispatch wave.yml (one run that calls every build/test workflow)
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
    gh workflow run wave.yml --ref "$REF" >/dev/null && echo "dispatched wave.yml (all workflows in one run)" || { echo "FAILED to dispatch wave.yml"; exit 1; }
    echo "wave started on ${sha:0:9} at $now; read it with: scripts/ci/wave.sh report" ;;
  report)
    started=$(python3 -c "import json;print(json.load(open('$STATE'))['started'])")
    sha=$(python3 -c "import json;print(json.load(open('$STATE'))['sha'])")
    echo "wave on ${sha:0:9}, started $started"
    id=$(gh run list --workflow wave.yml --event workflow_dispatch --limit 3 --json databaseId,createdAt --jq "[.[]|select(.createdAt >= \"$started\")][0].databaseId")
    [ -n "$id" ] && [ "$id" != null ] || { echo "wave run not started yet"; exit 0; }
    gh run view "$id" --json status,conclusion,jobs --jq '"run '"$id"': " + .status + " " + (.conclusion // "-"),
      (.jobs | group_by(.conclusion // .status) | map("  " + (.[0].conclusion // .[0].status) + ": " + (length|tostring)) | .[]),
      "--- failed jobs",
      (.jobs[] | select(.conclusion=="failure") | "  " + .name)' ;;
  *) sed -n '2,7p' "$0"; exit 2 ;;
esac
