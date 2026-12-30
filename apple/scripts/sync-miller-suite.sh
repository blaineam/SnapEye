#!/bin/sh
# Refresh the in-repo copy of the shared MillerSuite package (apple/MillerSuite) from a commit of github.com/blaineam/ark.
# SnapEyeKit links the copy by a relative path, so every checkout and every CI runner builds the same code.
# Usage: apple/scripts/sync-miller-suite.sh <ark commit> [path to an ark checkout]
set -eu
REV="${1:?usage: sync-miller-suite.sh <ark commit> [ark checkout]}"
DST="$(cd "$(dirname "$0")/.." && pwd)/MillerSuite"
ARK="${2:-}"
if [ -z "$ARK" ]; then
  ARK="$(mktemp -d)"; trap 'rm -rf "$ARK"' EXIT
  git clone -q https://github.com/blaineam/ark.git "$ARK"
fi
FULL="$(git -C "$ARK" rev-parse "$REV^{commit}")"
rm -rf "$DST"
git -C "$ARK" archive "$FULL" MillerSuite/Sources MillerSuite/Package.swift | tar -x -C "$(dirname "$DST")"
grep -v 'testTarget' "$DST/Package.swift" > "$DST/Package.swift.tmp" && mv "$DST/Package.swift.tmp" "$DST/Package.swift"
cat > "$DST/README.md" <<TXT
# MillerSuite (copy)

Sources of the shared MillerSuite package from github.com/blaineam/ark at commit
\`$FULL\`.

Do not edit here: change it in ark, where its tests run, then refresh this copy with
\`apple/scripts/sync-miller-suite.sh <ark commit>\`.
TXT
echo "MillerSuite synced to ark $FULL"
