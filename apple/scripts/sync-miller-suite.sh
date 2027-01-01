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
# The copy carries checks on purchases that were added to it before ark had them (README.md). Never go back to a commit without them.
git -C "$ARK" cat-file -e "$FULL:MillerSuite/Sources/MillerSuite/CertificateMarker.swift" 2>/dev/null || {
  echo "ark $FULL does not have the purchase checks this copy has (CertificateMarker.swift): use a later commit" >&2; exit 1; }
rm -rf "$DST"
git -C "$ARK" archive "$FULL" MillerSuite/Sources MillerSuite/Package.swift | tar -x -C "$(dirname "$DST")"
grep -v 'testTarget' "$DST/Package.swift" > "$DST/Package.swift.tmp" && mv "$DST/Package.swift.tmp" "$DST/Package.swift"
# The one change to the copy: the package has a guard for another app, by name. SnapEye only ever asks about itself, and no name of
# another app belongs in its sources (WordsLintTests), so here the guard answers no. Stops if the package's own lines have changed.
python3 - "$DST/Sources/MillerSuite/Tier.swift" <<'PY'
import re, sys
path = sys.argv[1]; text = open(path, encoding="utf-8").read()
text, a = re.subn(r"(/// Maps bundle ids to families\.)[^\n]*", r"\1", text)
text, b = re.subn(r"(static func isForeverFree\(_ bundleID: String\) -> Bool \{\n)[^\n]*\n", r"\1        false // changed in this copy, see README.md\n", text)
if (a, b) != (1, 1): sys.exit("Tier.swift has changed: look at isForeverFree again")
open(path, "w", encoding="utf-8").write(text)
PY
cat > "$DST/README.md" <<TXT
# MillerSuite (copy)

Sources of the shared MillerSuite package from github.com/blaineam/ark at commit
\`$FULL\`.

One change, made by the script: \`SuiteCatalog.isForeverFree\` answers no. In ark it is a guard for another app, which SnapEye never
asks about.

Do not edit here: change it in ark, where its tests run, then refresh this copy with
\`apple/scripts/sync-miller-suite.sh <ark commit>\`.
TXT
echo "MillerSuite synced to ark $FULL"
