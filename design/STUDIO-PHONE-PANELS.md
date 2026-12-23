# Studio panels on a phone

Status: spec, 2026-12-18. Not built yet. Follows design/STUDIO-POLISH.md (7.6 "panels float") and replaces its
rows for "iPhone; iPad compact width" in the edit-canvas table.

The owner's report (iPhone, TestFlight 1000099.301): "Slide controls but not block the entire preview". The
Slides panel was a full-height sheet holding one small card; the program picture, the Next picture, the scene
strip and Go Live were all under it. An operator advancing slides must see the program while doing it.

Second report, same lane (iPhone landscape, Audio open): "Landscape is unusable". Section 4 redesigns the
whole landscape Studio, not only where the panel goes.

Rules that bind this: panels float; overlays never reserve layout space; program first; every control obvious;
one design language (dark, teal); never the same control twice; every platform that benefits gets the change.

## 1. Findings (what the code does today)

- `StudioShell.swift` `compactColumn`: every rail panel is a system sheet (`.sheet(item:)`) fixed at
  `.presentationDetents([.large])`. All nine panels (Scenes, Titles, Audio, Effects, Media, Slides, Rundown,
  Outputs, Settings) cover the whole Studio, whatever their content height.
- A system sheet cannot meet the rules even with a content-height detent and background interaction: it is
  anchored to the bottom of the screen, so it always covers the rail, Record, Take, Cut and Go Live first; the
  rail under it cannot close or swap the panel; changing `item` dismisses and presents again (flicker); and a
  second sheet (Help, the plan, the paywall) has to be presented from inside the first (`rootPresents`).
- `compactRail` buttons only open (`panel = p`); they show no selected state and do not close.
- A phone in landscape: see section 4 (both shells it can get today fail; the tab bar and the app's
  Studio/Slides row add to it).
- Web, 760 px and narrower: see section 8.

## 2. Decision: one floating panel, no sheet

On the compact layout a rail panel is the same floating panel the iPad and the Mac have (`panelView`: header
with the panel's name and the close button, solid surface, 20 pt corners, the panel shadow, identifier
`studio-panel-<id>`), drawn in an overlay of the compact shell. The `.sheet(item:)`, `.presentationDetents` and
`rootPresents` go away; Help, the plan and the paywall are presented by the root on every layout.

Nothing is dimmed. Nothing behind the panel is resized, moved or given an inset. Everything the panel does not
cover stays live: the top bar, the program picture, Record, Take, Cut, Go Live and the rail always; the scene
strip and the Next picture whenever the panel is short enough.

### Portrait geometry

Frames come from the laid-out views (the program picture's own frame, the top of the controls), not from
constants, through one pure function in `StudioStage` so it can be unit tested:

    phonePanel(programFrame, controlsTop, topBarBottom, keyboardTop?, contentHeight, expanded) -> CGRect

- Width: the column's width (8 pt from each screen edge).
- **Rest** (how every panel opens): the top edge is 8 pt under the program picture. The height is
  `min(48 header + content height, rest room)`, where rest room runs from there to 8 pt above the controls.
  The panel grows downward: it takes the place of the Next picture first, then lies over the scene strip.
  It never covers the program picture, the controls or the rail.
- **Expanded** (the person's choice, only offered when the content is taller than the rest room): from 8 pt
  under the top bar to 8 pt above the controls. It covers the pictures and the strip; the top bar, Record,
  Take, Cut, Go Live and the rail stay. Every open and every change of panel starts at rest again.
- Content taller than the panel scrolls inside the panel (the one `ScrollView` of `panelBody`).

Order of what gets covered, least important first: Next picture, scene strip. Never: program, controls, rail.

### Resting heights (points; estimates from the layout constants, enforced by the unit tests of section 7)

Studio height (portrait) is the screen less the status bar and the tab bar (there is no Studio/Slides picker any more: Slides is a rail panel and About is in the Settings panel). Fixed rows: top bar
44, strip 100, controls 96, rail 60, five 8 pt gaps; the two pictures share the rest.

| | Smallest (375 x 667) | 402 x 874 | Largest (440 x 956) |
|---|---|---|---|
| Program picture | 187 x 105 | 302 x 170 | 376 x 212 |
| Rest room under it | about 221 | about 287 | about 328 |
| Expanded | about 326 | about 457 | about 539 |
| Strip stays visible if the panel is at most | (never) | about 179 | about 220 |

| Panel | Rest height | At rest, still visible above and below |
|---|---|---|
| Slides (deck open) | its content: about 180 small, about 196 large | Whole program, controls, rail; the strip too on phones 402 x 874 and larger |
| Slides (no deck) | its content: about 130 | Same, and the strip on every phone |
| Media, no clips yet | its content: about 180 | Same as Slides |
| Media with clips | rest room (221 to 328), scrolls, can expand | Whole program, controls, rail |
| Scenes, Titles, Audio, Effects, Rundown, Outputs, Settings | rest room (221 to 328), scrolls, can expand | Whole program, controls, rail |

No panel opens taller than the rest room. The long ones (Scenes, Titles, Audio, Effects, Rundown, Outputs,
Settings, Media with clips) are the ones that show the grabber.

### The header

48 pt as on the iPad: the panel's name, and the same close button (the cross, "Close panel",
`studio-panel-close`). When the panel can expand, a grabber (36 x 5 capsule) sits at the top centre of the header;
the whole header is its touch area: drag up or tap the grabber to expand, drag down or tap again for rest, drag
down from rest by more than a third of the panel to close.

## 3. Slides: a compact panel, not a strip on the stage

The Slides controls stay in the Slides panel and nowhere else. A permanent control strip on the stage was
rejected: a phone's column has no free row (it would reserve room or cover the strip all the time), four
controls and a thumbnail do not fit 359 pt with words on them, the panel would then repeat the same controls,
and the iPad, Mac and web would need the same strip. The floating panel already gives what the strip would:
the program stays in view, Next and Back stay under the thumb, and the panel stays open as long as wanted.

`SlidesPanel` gets a compact form for this presentation (no card frame inside the panel, same identifiers):

- Row 1: "On screen" and "Next" thumbnails side by side, 56 pt high on phones narrower than 400 pt and 72 pt
  otherwise, each labelled by a chip in its corner (the stage's chip), the position ("3 / 12") beside them.
- Row 2: Stop (quiet), Black (switch), Back (secondary), Next (the one primary, widest). Where a language does
  not fit one row: Back and Next on one row, Stop and Black on the next.
- All of it fits the rest height without scrolling on every phone; if room is short the thumbnails shrink
  (to 40 pt at the least), the controls never leave view.
- No deck: the existing sentence and, where the host offers it, "Open slides…".
- In landscape the same compact form fits the 248 pt panel: thumbnails 116 wide, then Back and Next, then Stop
  and Black, about 250 pt tall, so it opens at its content height and never scrolls.

## 4. Landscape on a phone: its own layout

Second owner report (large iPhone, landscape, Audio open): "Landscape is unusable". Today a phone in landscape
gets either `compactColumn(tall: false)` (compact width: about 340 pt of bars stacked in about 300 pt, picture
about 71 pt high) or the wide shell (Plus/Max are regular width: the 392 pt panel lies over two thirds of the
picture, the rail is `fixedSize` and overflows top and bottom, `wideControls` gives Record a third of a narrow
bar so it is cut to a lock and "R"). On top of that the app's `StudioHub` inset (Studio/Slides picker and the
About button, `RootView.swift`) takes a row, and the system tab bar floats over the bottom middle.

Rule: whenever the vertical size class is compact (every iPhone in landscape, never an iPad), the Studio uses a
third layout, `StudioLayout.landscape`, chosen in `resolvedLayout` before the width test. One pure function
gives its frames so unit tests can check every phone:

    StudioStage.landscape(content: CGSize, panelOpen: Bool, controlsRows: Int) -> (picture, next, controls, strip, panel, rail)

Regions inside the safe area, 8 pt from every edge, leading to trailing:

- **Rail** on the trailing edge, two columns of 48 x 44 icon buttons (no words; the label is the VoiceOver
  label, the open panel's header names it), 104 pt wide. First row: the Studio menu (see below) and Help. Then
  the panels in rail order, two per row. At most 6 rows = 292 pt: it fits whole on every iPhone (smallest
  content height 359) and never scrolls or clips. Selected = teal, as the wide rail; tapping it closes.
- **Stage** (everything left of the rail): the program picture at the top leading corner, as large as the height
  allows once the controls row (48) and the strip (100) are below it; the controls row (Record, Go Live, and
  Cut, Take with Preview first) and the scene strip under the picture, whole, the strip scrolling sideways
  inside itself. Go Live's minimum width is 136 in this row (176 elsewhere); where the row is still too narrow
  Record shows its symbol only (label and hint kept for VoiceOver); where even that does not fit (only the
  smallest phone with a panel open and Preview first on) Cut and Take take a second row and the picture loses
  that row's height. Record and Go Live never overlap and never touch the screen edge.
- **Beside the picture** (stage width less picture width), with no panel: with Preview first on, the Next
  picture, top aligned, at most half the program's width. Otherwise empty: it is what the panel opens into.
- **Preview first** moves from the top bar to the leading end of the strip (a 72 pt cap: the words over the
  switch), next to the tiles whose behaviour it changes. **State pills** (Live 0:00, Recording 0:00) show only
  while active, as glass chips in the program picture's top trailing corner, like the existing "On air" chip.
  There is no top bar in landscape.
- **Panel**: the trailing side of the stage, left of the rail, from the top margin to the bottom margin (a
  short panel such as Slides takes its content height from the top). Width = stage width - picture width - 8,
  limited to 248...340. The controls row and the strip move beside it (as `barsTrailing` does on the wide shell).
  It covers only the Next picture. Opening it resizes nothing, with one exception: where the room beside the
  picture is under 248 pt (the 667 x 375 class), the picture scales down to leave 248 for the panel (animated
  0.2 s; at once with Reduce Motion) and grows back on close. This is the one place the owner's "nothing is
  resized" gives way to "the panel never covers the program": on that phone no width is left to satisfy both.

Numbers (points; content = safe area less 8 on each side; checked by the unit tests of section 7):

| | iPhone SE class 667 x 375 | iPhone 17 874 x 402 | Pro Max 956 x 440 |
|---|---|---|---|
| Content | 651 x 359 | 734 x 365 | 816 x 403 |
| Program picture, no panel (today: about 126 x 71 on this phone) | 347 x 195 | 357 x 201 | 425 x 239 |
| Panel width, picture with a panel | 248; picture 283 x 159 | 257; picture unchanged | 271; picture unchanged |
| Panel height (long panels) | 359 | 365 | 403 |
| Rail | 104 x 292, whole | same | same |

**The tab bar and the Studio/Slides row.** `StudioScreen` (App target, not `RootView.swift`) sets
`.toolbarVisibility(.hidden, for: .tabBar)` while the vertical size class is compact, so the tab bar never
floats over the Studio; it comes back in portrait and on every other tab and on the Slides pane. The one way
back without rotating is the **Studio menu**, the first rail button (symbol `square.grid.2x2`, label "Go to"):
Camera, Remote, Capture (sets `env.tab`), and once the camera team's change below has landed, "Slides" (sets
`env.studioPane`) and "About and support". `StudioView` gets one new optional input for it,
`hostMenu: [StudioMenuItem]` (the existing menu item type); hosts without it (Mac, iPad) show nothing new.

**Done in the integration (RootView.swift, `StudioHub`; the camera team's one change)**: show the `.safeAreaInset(edge: .top)`
row only when `verticalSizeClass != .compact || env.studioPane == .slides` (read
`@Environment(\.verticalSizeClass)` in `StudioHub`). Until that lands the row still takes about 40 pt in
landscape (the picture is that much smaller; nothing overlaps) and the Studio menu leaves out Slides and About,
so no control is ever shown twice. Both shipped in the same change: the row is gone in landscape on the Studio pane and the
menu ("Go to") carries Slides and About and support under the same condition. The camera screen needed nothing else: it is
drawn above the tab view (plan 2 of design/CAMERA-SCREEN.md 1.4) and its word strip only exists on the Camera screen.

## 5. The picture area

Nothing is resized, moved or reserved when a panel opens or closes, on either orientation, except the one
landscape case in section 4 (667 x 375 class). The only accommodation is where the panel rests: under the
program picture in portrait, beside it in landscape.
The title edit canvas follows: on the compact layout it now lies exactly over the program picture
(`TitleEditCanvas(onPicture: true)`, as on the iPad) instead of being pinned inside a sheet, so there is one
program picture on screen, not two.

## 6. Interaction

- Rail: the open panel's button is drawn selected (teal, as the wide rail) and has the selected trait. Tapping
  it closes the panel. Tapping another swaps the content in place: the panel stays up, its height animates to
  the new rest height, the new content starts at its top (`.id(p)`), no dismiss and present.
- Motion: the panel rises 16 pt and fades in over 0.2 s, and the height changes over 0.2 s. With Reduce Motion:
  a fade only, heights change at once.
- Keyboard: the column behind ignores the keyboard's safe area (nothing shrinks). The panel's bottom edge
  becomes 8 pt above the keyboard and the scroll view brings the focused field into view. If less than 140 pt
  would remain under the program picture, the panel takes the expanded top edge while the keyboard is up and
  returns to rest when it goes.
- VoiceOver: not a modal. Order: top bar, program picture, the panel (name as a heading, close, grabber,
  content), then what is still visible of the strip, the controls, the rail. What the panel covers completely
  (the Next picture, the strip) is hidden from accessibility while covered. Opening moves focus to the panel's
  name; closing returns it to the rail button. The escape gesture (two-finger scrub) and a hardware keyboard's
  Esc close the panel. The grabber is a button, "Expand panel" / "Shrink panel".
- Sheets a panel opens (Help, the plan, the paywall, Add a channel) are ordinary sheets over the Studio.
- New strings (nine languages, new fragment `apple/Localization/fragments/kit-studio-phone-panels.json`):
  "Expand panel", "Shrink panel", "Go to" (the Studio menu). The menu's items reuse the existing tab names.

## 7. Tests and pictures

Unit (`apple/SnapEyeKit`, no simulator): `StudioStage.phonePanel` for 375 x 667, 390 x 844, 402 x 874 and
440 x 956 with short, exact-fit and long content: at rest the panel never intersects the program frame, the
controls or the rail; height equals header plus content when that fits and the rest room when not; expanded
stops under the top bar; with a keyboard the bottom edge is above it. `StudioStage.landscape` for the
content sizes 651 x 359, 734 x 365 and 816 x 403, panel open and closed, one and two control rows: picture,
panel, rail, controls and strip never intersect and all lie inside the content; the rail fits whole; the
picture is the same open and closed except below 248 pt of room; the table of section 4 to the point.

UI, new file `apple/iOS/UITests/StudioPhonePanelTests.swift` (the target takes the whole folder), phones only:

1. Portrait, each visible rail panel: open it; `studio-program-picture` is hittable and its frame does not
   intersect `studio-panel-<id>`; `studio-go-live`, `studio-record` and every rail button are hittable; the
   program frame is the same as before opening (nothing resized).
2. Slides: the panel is no taller than header plus content (the bottom of `studio-slides` is within 16 pt of the
   panel's bottom) and `studio-slides-next`, `-back`, `-black`, `-stop` are all hittable without scrolling.
   Press Next twice and Back once with the panel open: the position reads 1, 2, 1; the program picture stays
   hittable and the panel is still there after each press.
3. With Slides open, the Studio behind stays live: toggle Preview first (`studio-preview-mode`, needs no plan);
   Cut and Take appear and the Slides panel is still open.
4. Rail: tapping the open panel's button closes it; tapping another swaps (`studio-panel-<new>` exists,
   `studio-panel-<old>` does not, and the close button never disappeared in between).
5. Expand: a long panel (Titles) expands by its grabber, then covers the program; reopening starts at rest.
6. Keyboard: in Titles, edit a title's text: the focused field is hittable with the keyboard up.
7. Landscape (`XCUIDevice.shared.orientation = .landscapeLeft`, restored to portrait in tearDown), no panel
   and then each panel: `studio-program-picture` hittable and not intersecting `studio-panel-<id>`; every
   `studio-rail-*` button and `studio-how-open` hittable (no scrolling); `studio-record` and `studio-go-live`
   hittable, their frames do not intersect each other and lie inside the window inset by 8; every
   `studio-strip-*` tile's container (`Scenes`) lies inside the window; `app.tabBars.firstMatch` is not
   hittable (or does not exist) and no tab bar button frame intersects the Studio's controls or strip; the
   program frame is the same with and without the panel on phones taller than 375 pt in landscape. The Studio
   menu opens and "Camera" takes the app to the Camera tab, whose tab bar is back.
8. iPad: `testOnIPadAnOpenPanelFloatsOverThePicture` unchanged in what it asserts.

Existing tests that must follow, without asserting less: `testOnIPadAnOpenPanelFloatsOverThePicture` skips by
window width (600 pt) instead of by the panel element being absent; `scrollPanel` expands a panel that has a
grabber before it scrolls; comments that say "sheet". `openPanel`, `closePanel` and `panelCloseButton` already
match the floating panel.

Pictures (CI only; smallest = iPhone SE (3rd generation) where the image has it, else the smallest it has;
large = iPhone 17 Pro Max), named `<device>-<orientation>-<panel>.png`:

- 36: each of the nine panels at rest, on both phones, portrait and landscape.
- Landscape, both phones: no panel; no panel with Preview first on (Next picture beside); live and recording
  (pills on the picture); the Studio menu open; Slides open with Preview first on (the two-row controls case on
  the small phone).
- Slides extras on both phones, portrait: no deck; after Next (slide 2 on screen); Black on.
- Titles expanded (portrait, both phones); Titles with the keyboard up while editing (portrait, both phones).
- One swap pair: Slides then Audio without closing (large phone, portrait).
- iPad, landscape, Slides open: unchanged from before.
- Web at 390 x 844 and 844 x 390: every panel (`panels-three-widths`, with the landscape size added).

## 8. Web Studio at phone width (finding)

`crates/snapeye-app/ui/studio/studio.css` line 350, inside `@media (max-width: 760px)`:
`.panel { right: var(--s1); left: var(--s1); top: 18%; bottom: 62px; ... }`. The panel is positioned in
`.studio` (line 290), whose first row is the stage. At 390 x 844 the on-air picture is about 378 x 213 at the
top of the stage and the panel starts 18% down (about 125 to 130 px), so every panel, whatever its content,
covers roughly the lower 40% of the program picture, the Take row and the whole scene strip. The rail (62 px
clear at the bottom) and the footer with Record and Go Live stay visible. The test
`web-tests/studio/studio.test.mjs` block `panels-three-widths` (line 1026) checks only that the panel fits the
width at 390 px; the "floats and takes no room" check is skipped at 760 px and under. (Computed from the
style sheet, not measured in a browser.)

The fix is contained in the shell's style sheet and that test block, and touches no panel body:
at 760 px and narrower the panel is anchored at `bottom: 62px` with `top: auto`, takes the height of its
content, and is capped so its top edge stays 8 px under the on-air picture
(`max-height: calc(100% - 62px - (6px + (100vw - 12px) * 9 / 16 + 6px) - 8px)`); the body scrolls. The test
block adds, at 390 px: the panel's box does not intersect the on-air picture's box for every panel, and a short
panel is no taller than its content. Same rail behaviour as native is already there (`studio.js` line 263).
Left as it is: the title editor's canvas pinned at the top of the panel body at this width (panel body).

Phone landscape (844 x 390 and similar) is wider than 760 px, so it gets the desktop rules: `.panel` (line 301)
is `width: min(520px, 34vw)` with `min-width: min(360px, 100%)`, i.e. 360 px from `right: var(--railw)` (78 px),
lying over the stage, whose picture is centred (`#stage`, line 291, `place-items: center`) in what remains
under the top bar, controls and strip: the panel covers the right part of the program picture. The rail
(line 292) has `overflow-y: auto`, so at 390 px it scrolls rather than clips. Not in `panels-three-widths`
(no landscape phone size). The same fix shape applies (a `@media (max-height: 500px) and (orientation:
landscape)` block in studio.css: stage `place-items: start`, the panel's width from the room beside the
picture) and the test block gains an 844 x 390 case; it is the shell's style sheet and that test only.

## 9. Decisions taken for the owner

1. A floating in-shell panel instead of a system sheet with detents. Only this keeps the rail, Record and
   Go Live in reach, swaps without flicker and matches "panels should float" on the iPad, Mac and web.
2. The panel rests under the program picture and grows downward, so the Next picture is covered before the
   scene strip, and the controls and rail never.
3. Two heights only: rest and expanded. "Medium" and "large" stops have no room left to mean anything once the
   program must stay visible; expanded is the one deliberate way to trade the picture for a long list.
4. The close control is the cross of the iPad panel, not "Done": one panel, one header, on every device. The
   rail button closes it too.
5. Slides stays a panel (compact form), not a strip on the stage.
6. A phone in landscape gets its own layout (section 4): no top bar, a two-column icon rail that never
   scrolls, Preview first at the strip's start, pills on the picture, the panel beside the picture. On the
   667 x 375 class the picture shrinks while a panel is open: the only way to keep both the panel and the whole
   program in view there.
7. On a phone the title edit canvas moves onto the program picture, as on the iPad. On the smallest phone that
   canvas is 187 x 105 pt; expanding is not the answer there (it would cover the canvas), so this is the one
   point worth the owner's eye in the pictures.
8. Dragging the header down from rest closes the panel, as people expect from a bottom panel.
9. In landscape the Studio hides the tab bar itself and offers one way back, the Studio menu at the top of the
   rail; the Studio/Slides row is gone everywhere (Slides is a rail panel, About is in Settings).

## Update: switch removed, Effects scroll, Record and Go Live row

- The Studio/Slides switch is gone (see INTEGRATION-NOTES). Sections above that mention the row describe the earlier layout.
- Effects (upright and on its side): the panel's content height is measured, not assumed. The old 500 pt guess cut off the line
  under Straighten (the footer, two lines with large text or in German). `EffectsPanel(scrolls: true)` lays the column out at its
  natural height inside one scroll view, sizes the stage from the width alone (`EffectsMaths.naturalStageHeight`), ends with 24 pt
  of room, and reports the measured height to the panel. iPad and Mac still fill the room and scroll the tools only inside it.
- Upright: Record and Go Live are one row with equal widths, stacked only at accessibility text sizes; Cut and Take are a second row
  only while Preview first is on. Landscape and iPad/Mac were already one row.
