#!/usr/bin/env bash
# The single place a SnapEye version is read, bumped and checked. VERSION is the source of truth.
#   scripts/version.sh get            print VERSION
#   scripts/version.sh code           the monotonic integer build number derived from VERSION
#   scripts/version.sh set X.Y.Z[-beta.N|-rc.N]   write VERSION and every consumer
#   scripts/version.sh bump major|minor|patch
#   scripts/version.sh check          exit 1 if any consumer disagrees with VERSION
# See design/RELEASE-PIPELINE.md.
set -euo pipefail
exec python3 -I "$(dirname "$0")/release/version.py" "$@"
