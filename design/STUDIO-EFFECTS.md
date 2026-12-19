# Studio Effects: frame a source on its own picture

Status: final spec, ready to build in one pass on branch `studio-effects`. Paths are relative to the repo root.

Owner's report (iPhone): "This ux is awful btw the effects sheet is not intuitive." Then: "Landscape is unusable."
Both are answered here. Landscape is designed as its own layout on every size, not as portrait squeezed sideways.

Base: the "Operator stage" design (engine decides what is adjustable, pictures fetched through the kit with no
edit to the iOS or Mac host files, existing ids kept, finger-true handles at any turn). Grafted from "Frame": one
vectors file shared by the Swift and JS maths, the message bar shown inside the iPhone sheet, the on-air badge
that says when a change lands, "Used in" naming, and the explicit landscape two-column layout.

---

## 1. What the panel is

One tool in three zones, in this order on every platform, none of which scrolls for the core task:

1. **Source tiles**: live thumbnails of the sources that can be framed, chosen by picture.
2. **Stage**: a large live picture of the chosen source with the crop box drawn on it. The picture is the control.
3. **Tools**: Rotate left, Rotate right, Mirror, Original; a Straighten dial; a footer with "Used in" and Reset.

Removed everywhere: the card title "Rotate and crop a source", the helper sentence, the text `Picker` and web
`<select>`, the Mirror switch, the free -180..180 angle slider, the four crop sliders and four crop number inputs,
the synthetic teal "F" preview, the visible summary sentence, and on web the separate "How it will be turned" and
"Crop" cards (one control, one picture).

Kept: the rail button, its symbol and the panel id `effects`; the panel title "Effects"; the web Effects group's
Cameras, Picture and Captions tabs (this spec rebuilds the Picture tab only); chroma key stays in Scenes.

There is no primary button on this panel (STUDIO-POLISH 1.2). Rotate, Mirror and Original are secondary; Reset
is quiet; tiles are selectable picture buttons like the strip.

## 2. Engine (small, additive; do this first)

### 2.1 `source_orient` item gains fields
`crates/studio-core/src/studio.rs` around line 1655-1667. Each item becomes:

```
{kind: "source_orient", id, name, turn_deg, mirror, crop: {left, top, right, bottom},
 source_kind, scenes: [{id, name}], on_air, next, adjustable}
```

- `source_kind`: the serde tag of the source's `SourceKind` (camera, phone, ndi, screen, window, image, media,
  text, color, generated, presentation, ...).
- `scenes`: every scene with a visible layer (or layout tile) using the source, project order.
- `on_air` / `next`: the source is drawn in the program scene / the preview scene (use `scene_tiles`).
- `adjustable`: `source_kind` is one of camera, phone, ndi, screen, window, image, media, AND NOT
  (`scenes` is empty AND a scene with the same id exists). This drops the placeholders that
  `source_add {scene: true}` leaves behind (Host, Wide, Two-up, Picture in picture, the scene-level Title card),
  and never offers the pause card, the visualizer, text or colour. A real camera added with `scene: true` stays,
  because it is in its own scene.

The engine computes `adjustable` once so the three shells cannot disagree. Shells read it; they never re-derive it.

**Older engine (paired computer on an older build):** when `adjustable` is absent, treat every item as adjustable
except ids `pause_card` and `visualizer`; tiles then fall back to the bare-id thumbnail. No other degradation.

### 2.2 Source thumbnails under their own key
`crates/studio-video/src/thumbs.rs`: `newest` is one map keyed by bare id, sources are inserted first and scene
thumbnails after them, and `source_add {scene: true}` gives a scene the same id as its source. The raw source
picture is therefore overwritten by the composed scene. Fix: every asked-for source is also stored under
`source:<id>` (and its version bumped under that key). `thumbnail` with `id: "source:<id>"` returns the raw,
unturned, uncropped frame, which is the correct backdrop for a crop box. Bare ids are unchanged, so every strip
is untouched. Confirm `state.thumbnail_frame` (studio-host lib.rs:3141) and the remote policy path pass the
prefixed id through as a plain string.

### 2.3 Scene thumbnails honour orientation
Same file, `place()`: apply `project.orientations` (crop, mirror, turn) to a source before placing it in a scene
thumbnail, so a source framed here also looks framed in the strip, as STUDIO-PROTOCOL.md:1328 already promises.
Reuse the compositor's orientation maths if it has a CPU form; otherwise apply crop, mirror and the nearest
quarter turn (the fine angle is invisible at strip size; say so in the doc comment). Separate commit with its own
test.

### 2.4 Docs and tests
- `design/STUDIO-PROTOCOL.md`: the new item fields, the `adjustable` rule, and the `source:` key.
- `crates/studio-integration/tests/orientation.rs`, add:
  - the item carries `source_kind`, `scenes`, `on_air`, `next`, `adjustable`;
  - a `source_add scene:true` placeholder that is in no scene is not adjustable; a `scene:true` camera is;
  - `pause_card` and `visualizer` are not adjustable;
  - `source:<id>` and the same-id scene thumbnail are different pictures.
- `crates/studio-video`: a test that a scene thumbnail of a source turned 90 is turned.

## 3. Shared maths (pure, same vectors on both platforms)

New files `apple/SnapEyeKit/Sources/SnapEyeKit/StudioEffectsMaths.swift` and
`crates/snapeye-app/ui/studio/picture-maths.js`, both tested against one file,
`web-tests/studio/picture-vectors.json` (the Swift test reads it from the repo path; if the package cannot reach it,
copy it into the kit test resources with a CI check that the two are identical).

- `splitTurn(deg) -> (quarter ∈ {0, 90, 180, 270}, fine ∈ (-45, 45])`, `joinTurn(quarter, fine) -> [0, 360)`.
- `CropBox {l, t, r, b}`, `clamped()`: each side in 0...0.9 and `l + r <= 0.9`, `t + b <= 0.9` (the engine's own
  rule, so a refused crop cannot happen from this panel).
- `moved(box, handle, dSource)` for `left | top | right | bottom | tl | tr | bl | br | box`; the moving side is
  clamped against the opposite one; `box` slides all four and keeps the size.
- `toSource(dxView, dyView, turnDeg, mirror, shownSize) -> (dx, dy)`: rotate the drag by minus the full turn, flip x
  when mirrored, divide by the shown picture size. Handles are drawn in the turned, mirrored picture; deltas are read
  in the untransformed stage space and mapped through this. The handle under the finger always moves with the
  finger at any turn: after Rotate right, dragging the edge that is on top trims what is on top.
- `seenSide(sourceSide, quarter, mirror)` and its inverse, for naming handles as seen (identifiers, VoiceOver).
- `fit(sourceAspect, turnDeg, stageSize, inset: 14) -> size`: the turned picture's bounding box fits the stage with
  room for handles at zero crop.
- `defaultSource(items)`: first adjustable with `next`, else with `on_air`, else first adjustable.
- `keptPercent(box) -> (w, h)` and `summary(item)` (the existing sentence, see 7).

## 4. Zones in detail

### 4.1 Source tiles
- A horizontal row, project order, of adjustable sources only. Scrolls sideways only when needed; keeps the
  selected tile in view.
- Tile: thumbnail (`source:<id>`, `scaledToFill`) with the name under it on one line (truncates in the middle).
  Size: 88x50 on iPhone portrait, 72x40 in iPhone landscape, 96x54 on iPad, Mac and web. Same corner and shape
  as the strip tile (`tile()`, StudioShell.swift:561).
- No picture yet: the kind glyph (video, iphone, network, display, macwindow, photo, film) on `StudioTheme.picture`.
- Selected: 2 pt `StudioTheme.accent` ring and accent-soft name plate. Others: 1 pt line.
- Tally dot top-left: live red when `on_air`, ok green when `next`.
- A small `crop.rotate` mark bottom-right when the source is not at defaults.
- Plain buttons, not a Menu: nothing is disturbed by the 400 ms state poll.
- Default selection when the panel opens: `defaultSource`. Once the operator picks, the pick holds for the session
  (`@State effectsSource` on the shell; web `ctx.ui.pictureSource`).

### 4.2 Stage
- Fixed box, background `StudioTheme.picture`, radius `rSm`. 16:9 everywhere (one shape, one fit rule).
- The raw source picture, mirrored then turned by the full angle, drawn at `fit(...)` so it never clips. Rotation
  animates 0.2 s; Reduce Motion makes it instant.
- **Crop box**, turned with the picture: 2 pt accent stroke; outside it black at 55%; 18 pt white L-brackets at the
  corners; 28x4 pt white pills on the edges; 44 pt hit areas, corners above edges. Handles are always there, at the
  picture's edges when uncropped, so cropping needs no mode. Dragging inside a cropped box moves it. A thirds grid
  shows while any handle or the dial is being dragged.
- **Badge** top-left, glass (`pictureChip`): red dot "On air: changes land when you let go" when `on_air`; green dot
  "Next" when `next`; nothing otherwise. While Original is on it reads "Original".
- **Readout** bottom-centre, glass, monospaced digits: "Keeps 80% wide, 62% high". Shown while dragging and whenever
  a crop is set. Floats; reserves no space.
- No picture yet (phone not connected, clip not loaded): kind glyph and "No picture from this source yet" on an
  empty 16:9 frame; the box and handles still work.

### 4.3 Tools
One row of four equal buttons, glyph above an 11 pt label, 52 high, `StudioButtonStyle(.secondary)`:

| Button | Symbol | Sends |
|---|---|---|
| Rotate left | `rotate.left` | `{turn_by: -90}` |
| Rotate right | `rotate.right` | `{turn_by: 90}` |
| Mirror | `arrow.left.and.right.righttriangle.left.righttriangle.right` | `{mirror: "toggle"}`; selected state when on |
| Original | `eye` | nothing; selected state while on |

Original is local only: the stage shows the raw picture with no turn, mirror or crop and hides the handles, so the
operator can compare. It turns off on any other control or a source change. Labels may wrap to two lines; at large
type the row becomes a 2x2 `StudioAdaptiveGrid`.

**Straighten**: label "Straighten" left, value right ("0°", "+2.5°", "-7°", monospaced), a ruler dial between them
from -45 to +45 in 0.5 steps, a tick every 5°, a heavier tick at 0. Snaps to 0 within ±1° with a selection haptic
on iOS. Double-tap (double-click) returns to 0. Sends `{turn_deg: joinTurn(quarter, fine)}`. Quarter turns use
`turn_by`, so the fine angle survives them and the readout can never disagree with the buttons.

**Footer**, one line: left, muted, exactly one of "Used in %@" (scene names, list-formatted, at most three then
"%1$@ and %2$@ more") or "Not in any scene yet". Right: **Reset** (quiet, `arrow.counterclockwise`, accessibility
label "Reset rotation and crop"), disabled when the source is at defaults, sends `{reset: true}`.

### 4.4 When changes are sent
- The stage follows the finger at once from local draft state.
- Source **not on air**: crop and straighten are sent during the drag (at most one press in flight, newest value,
  about 10 a second) and once more on release. Next and the tiles move with the drag.
- Source **on air**: drags of handles and the dial send once, on release, so viewers see one clean reframe instead
  of a wobble. The badge says so in plain words.
- Rotate, Mirror and Reset are single presses and go at once.
- The draft stays in force until engine state matches it or 1 s passes, so the poll never snaps the box back.

### 4.5 States
- **No adjustable sources**: tiles, stage and tools are replaced by one centred empty state: `video.slash` glyph,
  "There is no video source to adjust yet." (existing string, id `studio-picture-none`), and a secondary button
  "Open Scenes" that switches the panel to Scenes (web: the Scenes group).
- **Chosen source goes away**: any drag is dropped and nothing is sent; selection falls to `defaultSource`; a glass
  chip on the stage says "%@ is no longer available." for 4 s; if nothing is left, the empty state shows.
- **Source goes on air mid-edit**: the badge and tile change at once; the send rule switches at the next gesture.
- **An engine error** (rare now that the crop clamps locally): the message bar. On iPhone it is overlaid at the top
  of the Effects sheet itself (today it sits behind the sheet). Other panels' sheets are unchanged.

### 4.6 More effects later
Tiles and stage are owned by `EffectsPanel` and shared. A later effect adds a compact segmented control between the
stage and the tools ("Frame" first) and swaps only the tools. Hidden while there is one effect.

## 5. Layout per size (landscape is first-class)

All sizes: tiles and stage never scroll. Only the tools column may scroll, and only at accessibility text sizes.

### iPhone portrait
Sheet keeps `.large`, inline title "Effects", Done. `panelBody` (StudioShell.swift:464) returns `EffectsPanel`
without the shared ScrollView for `.effects` only. Column, 16 pt sides, 8 pt gaps:

| Row | Content | Height |
|---|---|---|
| A | Tiles 88x50 + name | 74 |
| B | Stage, full width 16:9 (343x193 on a 375 pt phone) | 193 |
| C | Tools row | 52 |
| D | Straighten | 52 |
| E | Footer | 44 |

About 450 pt with gaps against about 590 pt under the nav bar on the smallest phone (375x667). Larger phones give
the extra height to the stage up to a 4:3 box around the 16:9 picture (the turned picture uses it).

### iPhone landscape (the owner's second report)
Detected in the sheet by its own geometry (`width > height`), not by the shell. Smallest case 667x375: about
320 pt of content height under the inline nav bar; horizontal safe areas respected on notched phones.

- **Left**: the stage, full content height, 16:9 (on 667x375 about 355x200, centred vertically; on larger phones it
  grows to the height). Nothing above or below it.
- **Right**: a fixed 280 pt column, top to bottom, no scroll at default type:
  - tiles 72x40 with the name (60);
  - tools as a 2x2 grid (2 x 44 + 8 = 96);
  - Straighten (44);
  - footer (36), "Used in" truncating before Reset.
  About 260 pt with gaps, inside 320.
- The Done button stays in the nav bar; the sheet does not resize or jump when the phone turns; the selection,
  draft and Original state survive the turn.

### iPad and Mac floating panel (392 pt)
The portrait column with 96x54 tiles and a 360x202 stage, pinned at the top of the panel. The program and Next
pictures stay visible beside the panel and show the true result in the scene. Nothing is laid over the on-air
picture. If the window is shorter than about 560 pt (iPad landscape in Split View, a small Mac window), the
tools under the stage scroll and the stage stays pinned. Arrow keys move a focused handle by 1% (Shift: 5%);
Esc closes the panel on the Mac as today. iPad portrait and landscape use the same panel.

### Web (Windows/Linux Studio, Picture tab)
One `.card[data-testid=picture]`: `.fx-sources` (radiogroup of tiles), `.fx-stage` (`aspect-ratio: 16/9`,
`width: 100%`), `.fx-tools`, the Straighten row, the footer. When the panel is at least 640 px wide or the viewport is
landscape with less than 480 px of height, the stage sits left and tools right (the iPhone landscape layout);
otherwise one column. The phone remote uses the same rule, so a phone held sideways gets the two-column form.

## 6. Pictures without touching shared host files

- Kit: `StudioModel` gains `watchSourcePictures(_ ids: [String])`, `unwatchSourcePictures()` and
  `sourcePicture(_ id: String, width: Int) async -> CGImage?`, built on `StudioPictureRequests` over the model's own
  transport (the same `{op: "thumbnail"}` path the remote uses; studio-host answers it at lib.rs:3141).
  `StudioPictureRequests` gains `watchThumbnails(_:client:sources:scenes:maxW:fps:)` and a `width:` on
  `thumbnail`. Calls run off the main thread.
- `EffectsPanel` runs a task while visible: renew `thumbnails_watch {client: "effects", sources: [adjustable ids],
  max_w: 480, fps: 5}` every 4 s; fetch `source:<selected>` at w 480 about 5 times a second and the tiles at w 160
  round-robin about once a second, only when the version changed; send `thumbnails_unwatch {client: "effects"}` on
  disappear. Cap the watched list at 16 ids (the selected one always included).
- Not edited: `apple/iOS/App/StudioScreen.swift`, `apple/macOS/App/StudioWindow.swift`, the camera card, any camera
  file named in the brief.
- Web: `transports.js` adds a second watch, client `studio-effects`, only while the Picture tab is open, and
  `engine.thumb("source:" + id)`.

## 7. Accessibility

- The four edges are adjustable elements named as seen: "Crop left edge" (top, right, bottom), value "%@ percent",
  1% per swipe. Corners and the box are hidden from VoiceOver; the edges cover them.
- Straighten is adjustable: label "Straighten", value "%@ degrees", 0.5 per swipe.
- Mirror and Original carry the selected trait; tiles carry it when chosen. Tile label is the name; value joins
  whichever apply of "on air", "next", "adjusted", "no picture yet". The row is labelled "Source".
- The stage is a container labelled "Picture of %@". Inside it an accessibility-only static text with id
  `studio-picture-summary` carries the existing summary sentence ("Showing %@ by %@ percent of the picture, turned
  %@°[, mirrored].") from engine state, never from the draft. The angle in it is formatted with at most one decimal
  ("90", "90.5"). VoiceOver gets the sentence, sighted users get the picture, tests keep reading the engine.
- Web: `role=slider` edges with four whole translated `aria-label` strings (the current `"Crop " + k + " edge"`
  concatenation goes); `aria-pressed` on Mirror and Original; tiles `role=radio`.
- Dynamic Type: labels wrap, tools reflow 2x2, only the tools scroll, the stage never goes under 160 pt high.
- Reduce Motion: no rotate animation, no grid fade, no dial inertia.
- Colours: dark surfaces, teal accent, red live, green next. No yellow, gold or amber.

## 8. Strings (nine languages each)

Apple: new fragment `apple/Localization/fragments/kit-studio-effects.json`, then `python3 apple/scripts/l10n.py
merge` and `check`. Web: new fragment `crates/snapeye-app/ui/studio/i18n/fragments/studio-effects-stage.json`, then
`python3 scripts/i18n.py merge --drop` and `check` (run last, after any merge of main).

Reused: "Rotate left", "Rotate right", "Mirror", "Source", "Next", "Reset", "Reset rotation and crop",
"There is no video source to adjust yet.", the two summary sentences.

New:
- "Original"
- "Straighten"
- "On air: changes land when you let go"
- "Keeps %1$@ wide, %2$@ high"
- "Used in %@", "%1$@ and %2$@ more", "Not in any scene yet"
- "Open Scenes"
- "%@ is no longer available."
- "No picture from this source yet"
- "Picture of %@"
- "Crop left edge", "Crop top edge", "Crop right edge", "Crop bottom edge"
- "%@ percent", "%@ degrees"
- "on air", "next", "adjusted", "no picture yet" (tile values)

Retired (Apple: leave to the merge tool; web: `--drop`): "Rotate and crop a source", "Turn, mirror or crop this
source. It applies wherever…", "Angle", "Angle in degrees", "Crop left (%)" and its three siblings with their
"in percent" labels, "How it will be turned", "Top" (if nothing else uses it), web "Crop" and "Drag the edges to
crop the picture as the camera sends it."

No words from a church setting, no other companies' product names, in strings or sample data.

## 9. Identifiers

Apple, kept: `studio-picture` (container), `studio-picture-left`, `studio-picture-right`, `studio-picture-mirror`
(now a button), `studio-picture-reset`, `studio-picture-summary`, `studio-picture-none`, `studio-picture-source`
(now the tile row).
Apple, new: `studio-picture-source-<id>`, `studio-picture-stage`, `studio-picture-edge-<left|top|right|bottom>`
(named as seen), `studio-picture-corner-<tl|tr|bl|br>`, `studio-picture-straighten`, `studio-picture-original`,
`studio-picture-badge`, `studio-picture-readout`, `studio-picture-used`, `studio-picture-open-scenes`.
Apple, removed: `studio-picture-angle`, `studio-picture-crop-<side>`.

Web, kept: `picture`, `picture-none`, `picture-left`, `picture-right`, `picture-mirror` (button, `aria-pressed`),
`picture-reset`, `picture-preview` (now the stage, same `data-turn`, `data-mirror`, `data-crop`), `crop-stage`,
`crop-keep`, `[data-chandle]` (edges, named as seen), `[data-pangle]` (now -45..45, sent on input).
Web, new: `picture-sources`, `[data-picsrc="<id>"]` tiles, `[data-ccorner]`, `picture-original`, `picture-badge`,
`picture-straighten-value`, `picture-used`, `picture-open-scenes`.
Web, removed: `[data-pcrop]`, the `<select data-picpick>`.

## 10. Files

Apple
- `StudioPicture.swift`: rewritten as `EffectsPanel`, `EffectsSourceRow`, `EffectsStage`, `StraightenDial`;
  `PictureCard` and `CropShape` deleted.
- `StudioEffectsMaths.swift`: new.
- `StudioShell.swift`: the `.effects` branch of `panelBody`, `@State effectsSource`, the message bar overlay inside
  the sheet when the panel is Effects. Camera card untouched.
- `StudioModel.swift`, `RemoteStudio.swift`: the picture helpers in 6.
- `StudioDemoTransport`: emits adjustable and non-adjustable `source_orient` items with the new fields, answers the
  `source_orient` press, `thumbnails_watch`, and `thumbnail` for `source:` ids with drawn asymmetric sample
  pictures, so the kit screenshot lane shows a filled panel.

Web: `picture.js` (rewritten), `picture-maths.js` (new), `protocol.js:67` (pass the new fields), `fake-engine.js:250`
(new fields; adds a pause card, an unused scene placeholder and a text source so the filter is tested; serves
`source:<id>` as the existing asymmetric card as a data URI so turn and mirror show in screenshots),
`transports.js` (effects watch), `studio.css` (`.fx-*`, reusing `.crop-keep`, `.crop-h`).

Other: engine files in 2, `design/STUDIO-POLISH.md` (a short "Effects stage" note pointing here), CHANGELOG.md.

## 11. Tests (CI only, via `scripts/ci/try.sh`; nothing heavy on the Mac)

Local checks only: `swift build` in apple/SnapEyeKit, `node --check`, l10n and i18n `check`,
`cargo check -p studio-core -p studio-video -p studio-host`.

Kit unit (`StudioEffectsTests.swift`) and node (`picture-maths` block), both from `picture-vectors.json`:
split/join round-trip at 0, 44.5, 45, 90, 268, 359.5; `clamped` and `moved` for every handle including 0.9 limits
and the box move; `toSource` at each quarter and mirrored, named case "after Rotate right, the top edge drag changes
source left"; `fit` inside the stage at each quarter and 45°; `defaultSource` order; the fallback filter without
`adjustable`; summary formatting. Kit ScreenshotTests: the panel from `StudioDemoTransport`, portrait and
landscape compact sizes.

Rust: section 2.4.

iOS UI, new file `apple/iOS/UITests/StudioEffectsUITests.swift` with its own launch helper (XcodeGen picks up the
folder):
1. Tiles: present for the sample cameras; none for `pause_card`, `visualizer` or any sample scene placeholder;
   "Title card" once; within 60 s no tile value contains "no picture yet"; the selected tile is a Next source.
2. Fit, portrait: stage bottom above `studio-picture-left`; tiles, stage, all four tools, Straighten and Reset
   hittable with no swipe; no vertical scroll view in the panel.
3. Fit, landscape (`XCUIDevice.shared.orientation = .landscapeLeft`): same set hittable with no swipe; the stage
   and `studio-picture-left` are side by side (stage maxX <= tools minX); Done hittable; rotating back keeps the
   selection.
4. Drag `studio-picture-edge-left` right by a quarter of the stage: summary's first number between 70 and 80.
5. Rotate right, then drag `studio-picture-edge-top` down: the kept width shrinks, the height does not.
6. Rotate right gives "turned 90"; Mirror gives "mirrored" and the button is selected; Reset gives "turned 0" and
   "Showing 100 by 100", then Reset is disabled.
7. Original toggles without changing the summary.
Existing `testThePictureCardTurnsMirrorsAndCropsASource`: the mirror is tapped as a button; ids and assertions stay.

Web (`web-tests/studio/studio.test.mjs`):
- "picture-section" follows the new card: rotate right, left twice (270); straighten to 30 gives 300 and "+30°";
  mirror button; edge and corner drags; arrow and Shift+arrow; after rotate right a top-edge drag changes `left`;
  Reset disabled at defaults.
- "the-page-against-the-real-wire-format": `[data-pcrop=left]` becomes four Shift+ArrowRight on the left handle
  (20%); same `data-turn`/`data-crop` assertions.
- New "picture-sources": only adjustable tiles, each with an `img`; default Next then Program; removed source falls
  back with the notice; empty state and Open Scenes; on-air badge; press count during a drag (1 on air, more off
  air); Original sends nothing; no `select`, no number input.
- New "picture-phone": 375x667 portrait and 667x375 landscape: every control inside the viewport, panel
  `scrollHeight <= clientHeight`, stage left of tools in landscape.
- "panels-three-widths" and "phone-remote-view" keep passing.

CI: `ci.yml` (studio-ui with i18n, Rust), the Apple kit lane, the iOS UI-test workflow.

## 12. Gallery

Web (artifact `studio-ui-screens`): `picture-panel.png`, `picture-panel-cropped-turned.png`,
`picture-panel-onair.png`, `picture-panel-original.png`, `picture-panel-empty.png`,
`picture-panel-phone.png` (375x667), `picture-panel-phone-landscape.png` (667x375).

Apple (kit screenshot lane and UI-test attachments): `effects-iphone-portrait`, `effects-iphone-portrait-cropped`,
`effects-iphone-landscape`, `effects-iphone-landscape-cropped`, `effects-ipad-panel`, `effects-ipad-landscape`,
`effects-mac-panel`, `effects-onair`, `effects-empty`, `effects-large-type`, `effects-german-portrait`.

## 13. Build order (commit by explicit path; never push the branch)

1. Engine fields and `source:` thumbnails, tests, protocol doc.
2. Scene thumbnails honour orientation, with test.
3. Shared maths and vectors, Swift and JS tests.
4. Web card, fake engine, transports, CSS, web strings, web tests.
5. Apple panel, shell branch, model helpers, demo transport, Apple strings.
6. iOS UI test file and the one-line change to the existing test.
7. One CHANGELOG line at the top of [Unreleased]: "Studio Effects: pick a source by its live picture and crop,
   turn, straighten and mirror it right on that picture, in portrait and landscape, on every platform."

## 14. Known limits

- The stage shows the source, not a scene. A turned source is scaled to cover each tile, so the framing in a given
  scene is seen in the program and Next pictures (beside the panel on iPad, Mac and web). On iPhone the sheet
  covers them; the badge and tile tally say when the source is live.
- A camera whose only layer is removed from its own same-id scene leaves Effects until it is placed again.
- No undo beyond Reset; Original compares only.
- The extra watch raises the shared thumbnail size and rate while the panel is open (engine merges clients);
  unwatch on close, 16-id cap.
- The Apple rail says "Effects" for one effect while web Effects also holds Cameras and Captions; aligning them is
  left to the owner.
