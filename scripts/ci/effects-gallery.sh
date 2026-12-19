#!/usr/bin/env bash
# Collect the Effects panel screenshots (XCTAttachments named effects-…) from every .xcresult under <logdir> into <out>,
# one PNG per name, for the always-uploaded effects-gallery-<device> artifact. Never fails the job.
#   scripts/ci/effects-gallery.sh <logdir> <out>
set -uo pipefail
logdir=$1 out=$2
mkdir -p "$out"
tmp=$(mktemp -d)
for r in "$logdir"/*.xcresult; do
  [ -d "$r" ] || continue
  dest="$tmp/$(basename "$r" .xcresult)"
  xcrun xcresulttool export attachments --path "$r" --output-path "$dest" >/dev/null 2>&1 || continue
  [ -f "$dest/manifest.json" ] || continue
  python3 - "$dest" "$out" <<'PY'
import json, os, shutil, sys
src, out = sys.argv[1], sys.argv[2]
for test in json.load(open(os.path.join(src, "manifest.json"))):
    for a in test.get("attachments", []):
        name = a.get("suggestedHumanReadableName", "")
        stem = name.split("_")[0]
        if (stem.startswith("effects-") or stem.startswith("failure-")) and a["exportedFileName"].endswith(".png"):
            shutil.copyfile(os.path.join(src, a["exportedFileName"]), os.path.join(out, stem + ".png"))
            print("gallery:", stem)
PY
done
rm -rf "$tmp"
ls -1 "$out" 2>/dev/null | sed 's/^/EFFECTS-GALLERY /'
exit 0
