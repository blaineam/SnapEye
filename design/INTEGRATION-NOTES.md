# Integration notes

Merge order: camera screen (main), recording-viewer, studio-multicam, studio-effects, studio-samples,
studio-phone-panels, mac-paid-outputs, studio-help. One note per conflict, written as the merges went in.

## recording-viewer
- `.github/workflows/android.yml`: both sides changed the same failure line (crash log first or pull first); kept the
  recording-viewer order (logcat dumped before the pull, so a slow pull cannot lose it). Same behaviour otherwise.
- `.github/workflows/apple.yml`: both lanes add an env var to the UI test step (camera `SNAPEYE_GALLERY`, viewer
  `SNAPEYE_VIEWER_SHOTS`); kept both, and both gallery uploads are present.
- `CHANGELOG.md`: kept the camera lines and the recording viewer line.
- `Localizable.xcstrings`: regenerated from the fragments (`l10n.py merge`), never hand-merged.
