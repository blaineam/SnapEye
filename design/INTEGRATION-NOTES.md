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

## studio-multicam
- `apple/iOS/App/CameraSources.swift`: the camera screen lane moved the quarter-turn maths into `CameraUpright` and
  re-pointed `CaptureCameraSource.quarterTurns` at it; multicam deletes `CaptureCameraSource` (every Studio camera now goes
  through `StudioCameraRig`). Took the deletion; nothing else referenced the old class. The rig keeps its own
  `quarterTurns` for the upright angle of each frame, same result as `CameraUpright.quarterTurns`.
- `CHANGELOG.md`, catalog: kept every line; catalog regenerated.

## studio-effects
- `.github/workflows/apple.yml`: both lanes append a gallery upload after the UI-test log upload (camera screen gallery;
  Effects panel gallery with its collect step). Kept both steps, each with its own `retention-days: 14`.
- `CHANGELOG.md`, catalog: kept every line; catalog regenerated.

## studio-samples
- `StudioShell.swift` scene tile accessibility: samples replaced the `hasPrefix("demo-")` test with
  `DemoStudioManifest.isSample`; multicam appends the held camera's words to the value. Combined: the sample test from
  samples and the on-air / preview / held-camera value from multicam.
- `CHANGELOG.md`, catalog: kept every line; catalog regenerated.

## studio-phone-panels
- `StudioShell.swift`, phone panel sheet: effects added a message-bar overlay inside the phone's panel sheet, panels
  removes that sheet (a panel floats on every layout; the root presents help, plan and paywall). Took the removal. The
  message bar is the root overlay on the phone layout, which sits above the floating panel's place (the panel rests under
  the program picture), so an Effects refusal still shows; the sheet-only offset is gone with the sheet.
- `StudioShell.swift`, program and next pictures: multicam's held-camera banner overlays kept together with panels' comment,
  accessibility hiding and anchor preference (the held banner is not touched by either of the panels changes).
- `CHANGELOG.md`: kept every line.

## mac-paid-outputs
- `apple/iOS/App/SnapEyeApp.swift` `AppEnvironment`: samples added the `-SNAPEYE_NO_DECK` presentation; the paid-outputs lane
  added `presentPaywall`. Independent; kept both (the second-screen gate is set in `init` for either deck).
- `CHANGELOG.md`: kept every line.

## studio-help
- `.github/workflows/apple.yml`, kit test job: effects (`SNAPEYE_EFFECTS_GALLERY`) and help (`SNAPEYE_HELP_GALLERY`) each add an
  env var and an upload step after `swift test`. One `swift test` with both env vars, both uploads kept.
- `.github/workflows/apple.yml`, iOS job: camera gallery, Effects gallery and Studio guide gallery uploads all kept, in that order.
- `StudioShell.swift`, phone panel sheet: help edited the sheet's toolbar (a help button), panels removed the sheet. Took the
  removal; the help button now lives in the floating panel's header (`panelHelpButton(p)` before the close cross, the header
  help had on the wide layout), and help, plan and paywall are presented by the root, as the panels lane already arranged.
- `CHANGELOG.md`: kept every line.
