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

## Follow-up A (owner decisions after the merge)
- Monitor output picker: the picker is the engine option `monitor_output` ("Headphone output" in the web Studio and the phone
  remote; the Mac app plays what the option names but has no picker of its own). A chosen output can be a virtual cable, which is
  the paid virtual microphone by another door. `entitlement::gate` now knows `monitor_output` (any value but "" is Live), the
  engine refuses `set_option` for it through the same `refuse` every press passes, `snapeye_studio_refusal` answers for it, and
  the web picker carries the lock (the test engine mirrors the gate). One source of truth; lapsed plans keep a running choice.
- Mac capture window displays: `StudioPlanStore.lastKnownLocked()` reads the stored last proven grant (both Mac builds write it:
  StoreKit's `refresh`, and the licence callback in `DirectStudioPlan`), honouring the UI-test fixed plan. No store, licence or
  Studio start. No record yet draws no lock; the "Part of the Studio plan." line is always there.
- Studio/Slides switch: removed on every device. `StudioHub` is the Studio alone; Slides are the rail's own panel. What the old
  Slides page carried and the panel did not moved into the panel: Open slides (a file importer on the iPhone), the AirPlay
  choice, the deck's name and any error opening it, Present on this device's own screen, the presenter view while a second
  screen is connected, speaker notes and the thumbnails to jump by (`SlidesHostControls` in `PresentScreen.swift`, handed to the
  panel as `slidesAccessory`). About is in the Settings panel (`settingsExtra`), so the "Go to" menu has only Camera, Remote
  and Capture. The Present command (Cmd-4) opens the Slides panel (`panelRequest`).

## Review fixes

- The landscape rail Help button (StudioPhoneLayout) set showHow directly, so it skipped the guide session and could reopen on a stale page or search. It now goes through openGuide(.resume) like the top-bar help button. The accessibility id is unchanged.
- Rejected as nits: the lockedHelp wording (true as written, and changing it would reopen nine-language strings), the Present note appearing only once a second screen is connected (Present on the device's own screen is free, so the label belongs with the paid part), and no lock mark on a first run with no stored grant (chosen so a paid user never sees a false lock).

## studio-rundown (merged last)
- `.github/workflows/apple.yml`: the kit test job and the iOS job each gain the Rundown gallery env var and upload; kept next to the Effects and Help ones (one `swift test` with all three env vars).
- `StudioScreen.swift`: `clearSamples()` keeps the `demoLoaded` reset from the main line and the Rundown's `rundownEmptied` flag; the start-up block keeps the camera nudge and the empty-rundown launch argument.
- `transports.js` fake-engine params: Rundown's `oldrundown` / `norundown` plus the `inputs=empty` form from the main line.
- Studio i18n JSON, `CHANGELOG.md`: union of both sides; catalogs regenerated from fragments (stale cue and Sung/Spoken-words entries removed from fragments and catalogs).
- Vocabulary alignment (after the merge): guide, key list labels, media end choice, sample-video helper, engine refusals say "step"; the Follow speech kinds-of-words strings are gone.
