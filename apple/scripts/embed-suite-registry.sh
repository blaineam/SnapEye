#!/bin/sh
# Xcode build phase: puts the registry of the Miller Suite (which apps each bundle covers) into the app, for the pictures on the
# paywall's bundle cards. The list is the owner's and is not in this public repository. A build without it works: those two pictures
# then show SnapEye's icon alone. Nothing that is sold or unlocked depends on it.
# Looked for in: $MILLER_SUITE_REGISTRY (a path), $MILLER_SUITE_REGISTRY_B64 (the file itself, base64, for CI), and beside the checkout.
set -eu
OUT="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/miller-suite-registry.json"
rm -f "$OUT"; mkdir -p "$(dirname "$OUT")"
if [ -n "${MILLER_SUITE_REGISTRY_B64:-}" ]; then
  printf '%s' "$MILLER_SUITE_REGISTRY_B64" | base64 --decode > "$OUT"
else
  for SOURCE in "${MILLER_SUITE_REGISTRY:-}" "$SRCROOT/../../../_private/miller-suite-registry.json"; do
    if [ -n "$SOURCE" ] && [ -f "$SOURCE" ]; then cp "$SOURCE" "$OUT"; break; fi
  done
fi
if [ -f "$OUT" ]; then
  plutil -convert json -o /dev/null "$OUT" || { echo "error: the Suite registry is not valid JSON" >&2; exit 1; }
  echo "Embedded the Suite registry"
elif [ "${ACTION:-}" = install ]; then
  echo "warning: no Suite registry for this archive; the paywall's bundle pictures show SnapEye's icon alone (set MILLER_SUITE_REGISTRY or MILLER_SUITE_REGISTRY_B64)"
fi
