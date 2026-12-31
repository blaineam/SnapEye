# Studio polish pass

Status: spec, ready to build. Two file-disjoint lanes (native, web) implement the same names, labels and
behaviour. Tests run only in CI.

Owner feedback this answers: titles need an Edit button that opens the options with a WYSIWYG preview
inside Studio; some buttons are loud; some controls do not say what they do (the top-left "Host" dropdown
first); the whole app needs one design language.

Rules that bound every change here: program-first layout; overlays and dismissible panels float; no doubled
controls; no words from `design/forbidden-words.txt`; no yellow, gold or amber; paid features stay labelled
and the paid gate (Record and Go Live need the Studio plan) is not changed; nine languages for every new or
changed string; no prices and no third-party product or site names.

Contents: 1 Design language, 2 Title editor, 3 Control clarity, 4 Quiet-down list, 5 Lanes and tasks,
6 Tests, 7 Out of scope and owner decisions (7.6 panels float, 7.7 neutral wording), 8 Canonical strings.

---

## 1. Design language

Studio is **always dark** on every platform (the picture is dark; light chrome around it was the main
source of mismatch). Web: the dark token block applies unconditionally on the Studio page. Native: one
`.environment(\.colorScheme, .dark)` at the shell root, covering panels, sheets and popovers.

### 1.1 Tokens

One set. Web names are CSS custom properties in `studio.css` `:root`; native names are static members of a
new `StudioTheme` enum in `apple/SnapEyeKit/Sources/SnapEyeKit/Design.swift`. `SE.*` stays as it is for the
non-Studio screens; Studio files stop using `SE.accent`, `SE.accentGradient`, `SE.rec`, `SE.ok`, `SE.bg`,
`SE.surface*`, `SE.line`, `SE.text`, `SE.muted` and use `StudioTheme` instead.

| Role | Value | Web | Native (`StudioTheme.`) |
|---|---|---|---|
| Window behind the picture | `#0e1018` | `--bg` | `bg` |
| Card, panel | `#161925` | `--surface` | `surface` |
| Input, secondary button, nested group | `#1f2332` | `--surface-2` | `surface2` |
| Hairline | `#2a2f42` | `--line` | `line` |
| Text | `#eceef7` | `--text` | `text` |
| Helper text | `#9aa0b8` | `--muted` | `muted` |
| Accent (teal) | `#2dd4bf` | `--accent` | `accent` |
| Accent, light end of Go Live | `#5eead4` | `--accent-2` | `accent2` |
| Label on accent | `#04201d` | `--on-accent` | `onAccent` |
| Selected tint | accent at 16% over the surface | `--accent-soft: rgba(45,212,191,.16)` | `accentSoft` |
| Live / recording fill (white label) | `#d6303a` | `--live` | `live` |
| Live text, dot, outline on dark | `#ff5a64` | `--rec` | `liveText` |
| Live tint | `rgba(255,90,100,.14)` | `--rec-soft` | `liveSoft` |
| OK / next scene | `#3ccf98` | `--ok` | `ok` |
| Info | `#6db6ff` | `--info` | `info` |
| Picture backdrop | `#05060a` | `--mon` | `picture` |
| Glass (top bar, rail, strip, bottom controls, chips on the picture) | `rgba(14,16,24,.72)` + blur 16 + 1 px `rgba(255,255,255,.08)` | `--glass`, `--glass-line`, class `.glass` | `.ultraThinMaterial` (dark) + the same 1 px stroke, helper `studioGlass(radius:)` |
| Panel shadow | `0 8px 24px rgba(0,0,0,.35)` | `--shadow` | `.shadow(color: .black.opacity(0.35), radius: 12, y: 8)` |

Indigo leaves Studio: no `#4f46e5`, `#8b93ff`, `#6b4fd6`, `rgba(79,70,229,…)`. No hue between 30 and 70
degrees anywhere (this includes the web colour-match chip, see C41).

Radius: `6` thumbnails and swatches (`--r-xs`, `rXs`); `10` inputs, tiles, rail buttons, nested groups
(`--r-sm`, `rSm`); `14` cards and banners (`--r-md`, `rMd`); `20` panels, floating bars, dialogs (`--r-lg`,
`rLg`, was 22 on native); pill for buttons and state pills. No literal radii in Studio files.

Spacing: `4 / 8 / 12 / 16 / 24` (web `--s0..--s4`; native `s0, s1, s15, s2, s3`). Panel padding 16, gap
between cards 16, card padding 16, gap inside a card 12.

Type: panel title 17 semibold; card title 15 semibold, sentence case, text colour (web drops the uppercase
letter-spaced card heading); body 15; helper 13 muted, one size (native `.footnote`); button label 14
semibold; Go Live 17 bold; state pills 12 semibold.

Sizes: panel button height 32 (44 where the pointer is touch: iPhone, iPad, web `@media (pointer: coarse)`);
Record, Cut and Take on the bottom glass 40; Go Live 48, minimum width 176; inputs 36; panel header 48; rail
button 56 x 52, icon 18 pt / 20 px, label always shown on wide layouts; icon-only button 32 x 32 (44 touch).

Motion: no hover lift and no glow on anything except Go Live. Hover is a background step to surface-2 or a
border-colour change. Web removes `translateY(-1px)` and every `box-shadow: … var(--glow)` but Go Live's.

### 1.2 Button hierarchy

| Tier | Use | Look | Web | Native |
|---|---|---|---|---|
| **Live** | Go Live only, one in the app | 48 high, min 176 wide, pill, fill `#5eead4` to `#2dd4bf` top to bottom, label `#04201d` 17 bold, glow `0 8px 24px rgba(45,212,191,.35)`. While live: solid `#d6303a`, white label, no glow | `.btn.golive` (live: `.btn.golive.danger`) | `StudioGoLiveButtonStyle(live: Bool)` |
| **Primary** | At most one per surface (panel, sheet, dialog) | 32 high, pill, solid `#2dd4bf`, label `#04201d`, no gradient, no shadow, hugs its content (full width only in phone sheets) | `.btn.primary` | `StudioButtonStyle(.primary)` |
| **Secondary** | The default for every action | 32 high, pill, fill surface-2, 1 px line, text colour, hugs content | `.btn` | `StudioButtonStyle(.secondary)` |
| **Quiet** | Back, Cancel, Done, Close, links, every icon-only action | No fill, no stroke, text or muted glyph; hover surface-2 | `.btn.quiet`, icon-only `.btn.quiet.icon` | `StudioButtonStyle(.quiet)`, `StudioIconButtonStyle()` |
| **Destructive** | Delete and remove, inline | Quiet with `#ff5a64` label or trash glyph; always opens a confirmation. Filled `#d6303a` only on the confirmation's own button, on Stop recording and on End stream | `.btn.destructive` (confirm: `.btn.danger`) | `StudioButtonStyle(.destructive)`, `StudioIconButtonStyle(destructive: true)` |

States, shared by every tier but Live:

- **Selected / on** (open rail item, chosen tab, chosen segment, toggle button that is on): accent-soft fill,
  1 px accent stroke, accent label. Never the primary fill. Web: `[aria-pressed="true"]`,
  `[aria-selected="true"]`, `[aria-checked="true"]` share one rule. Native: `StudioButtonStyle(kind, selected: true)`.
- **On air** (an overlay, brand mark or destination that is live): live-soft fill, 1 px live-text stroke,
  live-text label. Web `.btn.onair`; native `StudioButtonStyle(.secondary, onAir: true)`.
- Disabled: 45% opacity. Focus: 2 px accent ring, 2 px offset.

Rules: border means clickable. Status is a dot plus plain sentence-case text with no border and no fill;
only an active on-air or recording state keeps the live-soft capsule (web `.pill` loses its border,
background and uppercase; native pills match). On/off settings are one switch component with a fixed noun
label on the left and the switch on the right (native `Toggle`, web `.switch` built on a checkbox with
`role="switch"`); the label never changes with the state. No system `.bordered`, `.borderless` or unstyled
buttons inside Studio on native; no `SEPrimaryButtonStyle` or `SESecondaryButtonStyle` in Studio files.

Primaries that keep the tier (one per surface): welcome "Load the sample project"; paywall "Subscribe" /
"Renew"; "Take" (bottom bar, Preview first on); Rundown "Next"; Slides "Next"; add-destination form
"Save"; add-channel form "Add"; set-up "Finish setup"; the confirm button of a non-destructive dialog.
Everything else is listed in section 4.

Shared chrome:

- Panel header: 48 high, 16 horizontal padding, panel icon in muted, title 17 semibold, quiet 32 x 32 close
  button with an x glyph (web: inline SVG, not the text character). Panel: solid surface, 1 px line, radius
  20, panel shadow.
- Top bar, rail, strip, bottom controls, chips on the picture: the one glass recipe, radius 20, inset 8 from
  the window edges.
- Message bar on the picture: glass with an info glyph for hints; live fill only for engine errors (C12).

---

## 2. Title editor

### 2.1 One list

The Titles panel (rail "Titles", panel title "Titles and overlays") has, in this order:

1. **"In this show"**: one row for every `overlay` state item, whatever its kind (designed title, lower
   third, banner, news ticker, countdown, picture, social handle, viewer comment). Card header right: quiet
   "Hide all" (`overlay_hide` with no id), shown only when something is on air.
2. **"Add a title or overlay"**: the design presets as chips (`design_add {preset}`), then the overlay
   presets as the same chips (`overlay_add {preset}`), each chip with a small "+" glyph. A person's own
   design preset carries a quiet "…" menu with "Delete this preset". Adding opens the new item's editor at
   once.
3. Brand mark (unchanged content, restyled per sections 1 and 4).

Removed: the web "Titles" / "Overlays" sub-tabs and "My titles" chip row; the native "Overlays" card, its
"Add an overlay" picker, the "More" card; "Quick titles" (shown only when the engine lists `title:` controls
and no design presets, that is, an older engine).

Row, left to right, the same on every platform:

| Part | Detail |
|---|---|
| State dot | live-text when on air, line colour when off |
| Name, kind | name in text colour; kind in helper text ("Title", "Lower third", "Banner", "News ticker", "Countdown", "Picture", "Social handle", "Comment") |
| **Edit** | Secondary button, pencil glyph plus the word "Edit", help "Change the words, look and position". Present on **every** row. Native id `studio-title-edit-<id>`, web `data-testid="title-edit-<id>"` |
| **Show / Hide** | Secondary; reads "Show" when off, "Hide" with the On air state when on. `overlay_show {id}` / `overlay_hide {id}` (they work for designed titles too). Accessibility value "on air" / "off". Ids `studio-title-show-<id>`, `title-show-<id>` |
| "…" menu | Quiet icon button: "Duplicate" (designed titles), "Delete…" (destructive; confirmation "Delete "<name>"?" then `design_delete` or `overlay_delete`). Ids `studio-title-more-<id>`, `title-more-<id>` |

"Shows on" (per-output switches) moves out of the row into the editor's Position group.

### 2.2 The editor

**Edit** opens one editor for every kind. It has two parts: the **inspector** (the options) and the
**edit canvas** (the WYSIWYG picture). There is exactly one edit canvas on screen, mounted in one of two
places:

| Layout | Inspector | Edit canvas |
|---|---|---|
| Mac window; iPad regular width | Replaces the Titles panel content in the same slide-over panel (392 pt) | On the **Studio picture itself**: an overlay exactly covering the on-air picture's rectangle |
| iPhone; iPad compact width | The panel sheet, at the large detent | Pinned at the top of the sheet (16:9, full width, does not scroll): the live program picture with the engine frame over it |
| Web, window 761 px and wider | Replaces the panel body of the Titles panel | On the stage: an absolutely positioned layer inside the on-air monitor (`.pgmwrap .mon`) |
| Web, narrower than 761 px | The panel | Pinned at the top of the panel body (`position: sticky; top: 0`) |

Nothing new reserves layout space: the stage canvas is an overlay on a picture that is already there, and
the inspector lives in the panel that was already open. With Preview first on (two pictures), the canvas is
on the "On air" picture, because that is what viewers would see.

The edit canvas is:

- **The picture**: the engine's own render of the item being edited, asked for with a transparent
  background and laid over the live program picture. Same fonts, shrink-to-fit, safe area and placement as
  on air. Clients never draw titles themselves.
- **A badge**, top-left of the picture, inset 12: a glass capsule reading **"Preview: not on air"** (info
  dot). When the item is on air it reads **"On air"** in the On air state.
- **The drag box**: for items with free placement (designed titles today), the selection box and resize
  grip are on the canvas, so dragging happens on the big picture. Ids keep their names:
  native `studio-title-preview`, web `design-canvas`, `design-box`, `design-grip`, `design-layer-box`;
  new ids for the badge: `studio-title-preview-badge`, `edit-preview-badge`.

Inspector, top to bottom:

1. Header row: quiet back chevron and **"Done"** (ids `studio-title-done`, `title-done`); the name as an
   editable field; **Show / Hide** (same button as the row).
2. Only when the item is on air: a live-soft line, **"On air now: changes show to viewers as you make
   them."**, with the Hide button beside it (ids `studio-title-live-note`, `title-live-note`).
3. Play row: one play/pause icon button and a scrubber across entrance + time on air + exit
   (`studio-title-play`, `studio-title-scrub`; web `title-play`, `title-scrub`). It drives the edit canvas
   only.
4. Groups as tabs (native segmented tabs, web sub-tabs inside the editor), same names and order everywhere:

| Group | All kinds | Extra for designed titles |
|---|---|---|
| **Text** (default) | The item's fields with real labels: Title, Subtitle, Text, Label, Name, Role, Handle, Comment, Author; ticker items; countdown time, "Words shown at zero" | The retyped fields of the design |
| **Look** | Text colour, Background colour, Text size, "Reset look"; picture chooser for the picture kind | The selected layer's font, colour, shape, shadow, outline, letter spacing, shrink to fit; the layer chips captioned "Select a layer to style" |
| **Position** | Position (anchor grid), Size, "Distance from the edge", Opacity, **"Shows on"** switches per output | Free placement by dragging on the canvas |
| **Timing** | "Coming in" and "Going out" (None, Fade, Slide left/right/up/down, Zoom) each with a length in seconds; **"Time on air"** (seconds; 0 reads "Until hidden") sending `hold_ms`; countdown: "Hide when it reaches zero", "Start counting only when I press Start", and one Start/Pause button plus "Reset" | "One after another" (stagger) |
| **Layers** | (hidden) | Add text / box / picture, reorder, delete. The word is "layer" everywhere; "part" leaves the UI |

5. Footer: quiet "Save as my preset" (designed titles), destructive "Delete…" through the same confirmation
   as the row.

Behaviour, exact:

- Opening the editor never puts anything on air. Closing it (Done, Esc, closing the panel, opening another
  rail panel, deleting the item) removes the edit canvas. Edit on another row switches the editor to it.
- Every change redraws the canvas first from a **local draft** (the state item with the change applied),
  then is sent to the engine: text fields after 150 ms without typing and on blur or Return (no more
  lost edits on focus loss); sliders and colour wells redraw while dragging (web `oninput`, native
  `LiveSlider`) and send on release.
- Item **off air**: the canvas shows the engine frame at the play position (default: the hold moment).
- Item **on air**: the program picture already contains it, so the canvas does not draw the engine frame
  again (no doubled title); the badge reads "On air" and the note in step 2 shows. The drag box stays.
- If the engine cannot draw the item (older engine, or a refusal), the canvas shows the helper text
  **"Preview not available"** inside the badge and the inspector still works.
- The designer's preview-only "Stays on screen (for the preview)" slider is removed; the real "Time on
  air" value is the hold used by the scrubber (2 s when it is 0).

### 2.3 Engine ops used

| Purpose | Op |
|---|---|
| Draw the edit canvas | `design_preview` (wire) / `snapeye_studio_design_preview` (C), extended in 2.4 to every kind. Request: `{"op":"design_preview","overlay":<state item with local edits>,"width":<1280 on the stage, 640 in a sheet or narrow panel>,"bg":"none","safe_area":<the project's current value>,"moment":"in"|"hold"|"out","at_ms":<n>}` |
| Change a non-design overlay | `overlay_edit {id, name?, fields?, image?, anchor?, margin_pct?, size_pct?, opacity?, anim_in?: {kind, duration_ms}, anim_out?, hold_ms?, outputs?, countdown?, ticker?, text_color?, bg_color?, text_scale?}` |
| Change a designed title | `design_edit`, `design_layer_add`, `design_layer_edit`, `design_layer_delete`, `design_layer_move`, `design_save_preset`, `design_delete_preset` |
| Show, hide | `overlay_show {id}`, `overlay_hide {id}`, `overlay_hide {}` for "Hide all" |
| Add, delete | `design_add {preset}`, `overlay_add {preset}`, `design_delete {id}`, `overlay_delete {id}` |
| Countdown clock | The existing countdown presses behind today's Start / Pause / Reset buttons (Restart is dropped: Reset then Start) |

No new op, no new state item, no change to the paid gate.

### 2.4 The one engine change (web lane owns it)

`design_preview` today refuses anything that is not a designed title ("this title has no design to draw",
`crates/studio-host/src/lib.rs` in `design_preview`). Change, inside `crates/studio-host/**` only:

1. **Name**: the op stays `design_preview` and the C function stays `snapeye_studio_design_preview`. No
   alias is added (so `remote_policy` and the FFI crate are untouched). Both lanes call the existing names.
2. **Any kind**: when `overlay.design` is `None`, draw it instead of refusing. In studio-host, build the
   draw with `studio_core::overlay::OverlayRt { shown_at: 0, hiding_at }.draw(&overlay, now, None, safe)` and
   paint with `studio_video::overlay::OverlayPainter::paint`. Timing uses `overlay.in_us()` and
   `overlay.out_us()` (already kind-aware): `in` draws at `min(at, in_us - 1)`; `hold` draws at
   `in_us + 500 ms + at` (so `at_ms` moves a ticker along and runs a countdown down); `out` hides at
   `in_us + 1 s` and draws `at` into the exit. For `bg: "none"` paint once over black and once over white
   and recover straight RGBA exactly as `render_preview` does for designs. Designed titles keep going
   through `studio_video::designrender::render_preview` unchanged. (If the lane owner later allows a change
   in `crates/studio-video`, the two paths can be merged there; not required.)
3. **Accept the state item as it is**: before deserializing `request.overlay`, normalise a copy:
   - if `overlay_kind` is present, it replaces `kind` (the state item's own `kind` is `"overlay"`);
   - in `anim_in` and `anim_out`, `duration_ms` becomes `duration_us` (x 1000) when `duration_us` is absent;
   - `hold_ms` becomes `hold_us` (x 1000; null stays none) when `hold_us` is absent;
   - top-level `text_color`, `bg_color`, `text_scale` move into `style` when `style` is absent;
   - `countdown.duration_ms` becomes `countdown.duration_us` when the latter is absent.
   A request already in the stored form (what clients send today) is unchanged by this.
4. Errors stay words: a picture overlay with no file answers `{"ok":false,"error":"choose a picture first"}`;
   an overlay that fails `problems()` answers its first problem.
5. `design/STUDIO-PROTOCOL.md`, "Live preview": say the op draws any overlay kind, accepts the state item
   unchanged, and what `at_ms` means in the hold moment.

Clients may send the raw state item (plus local edits); existing client-side conversion (`previewDraft` in
`protocol.js`, `StudioModel.designPreview`) can stay and must keep working. The native lane does not depend
on the order the lanes merge: against an engine without this change it shows "Preview not available" for
non-design kinds.

---

## 3. Control clarity

Every control that changes. "Both" means the same change on native and web. Line numbers are as of this
spec; re-find by identifier.

### 3.1 Top bar and bottom bar

| # | Where | Now | Becomes |
|---|---|---|---|
| C01 | Both. Top-left. Native menu showing the scene name ("Host" in the sample) with a camera glyph, id `studio-source-picker` (`StudioShell.swift` compact and wide top bars). Web "Main source" select `#mainsrc` (`index.html`, `studio.js`) | A list of scenes with no noun. Native only sets the next scene (nothing visible changes); web cuts to air even in preview. Doubles the scene strip | **Removed** on every platform. The strip under the picture is the one scene picker. Its group label becomes "Scenes" (web `aria-label`, was "Sources"). Remove the menu, `#mainsrc`, `#mainsrc-wrap`, their wiring and CSS |
| C02 | Both. "Stream / Record / Stream + Record" (native `studio-output-mode`, `StudioOutputMode`, `outputMode`; web `#outmode`, `OUT_MODES`, `ui.outMode`) | Native: read nowhere, does nothing. Web: only hides bottom buttons | **Removed**. Record and Go Live are always both shown. Help entry becomes "Record saves the show to a file on this device. Go Live sends it to the destinations you set up. Use both to do both. Nothing leaves this device until you press one." |
| C03 | Both. "Preview Mode" (native eye toggle; web quiet button) | Name does not say what changes | Switch labelled **"Preview first"**, glyph two stacked rectangles (native `rectangle.on.rectangle`), first item on the left of the top bar, label visible on iPhone too. Help: "Tiles pick the next scene. Press Take to put it on air." Ids unchanged (`studio-preview-mode`) |
| C04 | Native wide layout with Preview first on | The on-air picture disappears | Two pictures side by side as on the web: **"On air"** (live-text outline) and **"Next"** (ok outline). Web renames its monitor headings "Program" / "Preview" to the same two words |
| C05 | Both. Cut / Take group | Native shows Cut alone when Preview first is off; no help. Web shows "Cut" twice (button and transition choice) and "Length … ms" | Shown **only while Preview first is on**. Take (primary) help "Put the next scene on air with the transition"; Cut (secondary) help "Put the next scene on air instantly". Transition picker labelled **"Take with"** and loses its "Cut" choice on web; length shows in seconds ("0.5 s") and hides when it does not apply. Web docks the group between picture and strip instead of over both |
| C06 | Both. Go Live / Record labels | Native "Go Live" / "End", "Record" / "Stop"; web "Go live" / "End stream" / "End the stream", "Stop recording" | Everywhere: **"Go Live"** / **"End stream"**, **"Record"** / **"Stop recording"**, "Starting…". Go Live uses the Live tier (48 high on native, was 40) |
| C07 | Both. Locked Record and Go Live | Native: lock glyph, no words | Help on both buttons: "Recording and going live need the Studio plan. You can try everything else." The existing "Free preview" capsule (quiet, lock glyph) sits in the top bar left of the state pills while anything is locked and opens the plan sheet (native: it was only in the unused `header`; delete `header` and `pictureRow`). The gate and the paywall are untouched. Since December 2026 the App Store builds have the Plans button there instead (studio-paid.md, "The UI states") |
| C08 | Both. Help | Native: a text link inside the Projects card. Web: "?" labelled "Keyboard shortcuts" | Quiet **"Help"** button at the right end of the top bar (glyph "?" on phones), help "How Studio works and keyboard shortcuts". Ids `studio-how-open`, `#helpbtn` |
| C09 | Both. State pills ("OFF AIR", "NOT RECORDING", "OFF") | Bordered capitals that look like buttons | Dot + sentence-case text, no border: "Off air", "Not recording"; live states keep the live-soft capsule |
| C10 | Native strip "+" tile, help "Add a source" | Opens a settings panel | Help and label **"Add a camera"**; opens the Scenes panel with the cameras card first, titled "Add a camera" |
| C11 | Web. Chip under the picture "Rundown Next: Welcome" | Reads as status, is a button; shows "No steps" when empty | Secondary glass button **"Next: <name>"** with a play glyph and the Space hint; hidden when the rundown is empty. Test id `step-go` kept |
| C12 | Native message capsule on the picture | Every message is red | `showMessage(_:kind:)` with `.hint` (default; glass, info glyph) and `.error` (live fill). Engine refusals and failures are `.error`; guidance the view raises itself is `.hint` |
| C13 | Web scene tile right-click | Goes straight to a delete dialog | Right-click, and a quiet "…" on hover or focus, open a menu: "Edit scene" (opens Scenes with it selected), "Delete scene…". Native: same two items in the tile's context menu; touch gets the "…" on the selected tile |
| C14 | Native iPhone panel sheet | Title in the bar and again as a "Panel" menu picker | Picker removed; the rail changes panels |

### 3.2 Rail and panels

| # | Where | Now | Becomes |
|---|---|---|---|
| C15 | Both. Rail | Web: Scenes, Titles, Audio, Effects, Media, Slides, Rundown, Outputs, Settings. Native: no Effects, no Settings | One order on both: **Scenes, Titles, Audio, Effects, Media, Slides, Rundown, Outputs, Settings**. Native adds Effects (holds the picture card) and Settings (Projects, "How Studio works", the "Studio plan" row that opens the plan sheet). A panel the platform has nothing for is left out, not shown empty |
| C16 | Both. Outputs panel name | Rail "Outputs", panel "Destinations", web tab "Record & stream" | Rail **"Outputs"**, panel title **"Outputs"**. Cards: "Streaming destinations", "Add a destination", "Recording", "Other outputs" (virtual camera, virtual microphone, network video output, screens), "Backup and network" (was "Also"). Web tab reads "Stream and record" |
| C17 | Web. Record and Go live inside the Outputs panel | Doubles the bottom bar | Removed. The panel keeps state, timer and settings, with the helper line "Record and Go Live are under the picture." Lock marks stay on the bottom buttons |
| C18 | Both. Destination row | Native "Start" / "Stop" (a second, unconfirmed Go Live) and a bare trash. States differ per platform | Switch **"Include in Go Live"** (`stream_select`); while live, a secondary **"Stop this one"**. "…" menu: "Remove…" with confirmation "Remove "<name>"? Its stream key is deleted.", disabled while that destination is live. States everywhere: **Ready, Starting…, On air, Reconnecting…, Problem** |
| C19 | Both. Add-destination wording | "Add destination" / "Add a place to stream to", "Keep a local copy…" / "Keep a copy on this computer…" | **"Add a destination"**; **"Keep a copy on this device while streaming"** |
| C20 | Both. Panel title repeated as the first card title (Mixer, Slides, Titles) | Same word twice | First card loses its title where it only repeats the panel header |
| C21 | Native Scenes panel | Holds Delete a scene, Projects, Picture | "Delete a scene" card removed (C13 covers it); Projects moves to Settings; Picture moves to Effects. The card "On air" becomes **"Switching help"** (Auto-director, Standby) with the Standby helper line agreed in 7 |
| C22 | Both. Layout choices | No selected state on native | The layout in use takes the Selected state (if the engine does not report it, leave as is; no protocol change in this pass) |
| C23 | Web Scenes tab | Unlabelled scene dropdown; arrows whose accessible names are reversed; bare checkbox; bare source dropdown + "Add" | Label **"Editing scene"**; arrows named to match their direction; eye icon button "Show / Hide"; one menu button **"Add a source to this scene"** |
| C24 | Web "Delete scene" in the Scenes header | Permanent filled red button | Removed from the header; lives in the scene's menu (C13) |
| C25 | Both. Picture card | Title "Picture"; hand-made Mirror checkbox; "Reset"; test card labelled "Preview" | Title **"Rotate and crop a source"**; Mirror is a switch; **"Reset rotation and crop"**; test card captioned "How it will be turned" |
| C26 | Native Media clip row | Position shown twice; "Make clip" / "Clip ready" | One scrubber with elapsed and total under it; transport as three icon buttons (play/pause, back to start, stop) with help; volume slider labelled; **"Add to show"** / **"In the show"** |
| C27 | Both. Rundown (**superseded by `design/STUDIO-RUNDOWN.md`**: steps, "Next: <name>", no per-row run) | Native step name is an unstyled button; "Add step for the preview"; empty text gives no step. Web "Go: next step", per-row "Go", lower-case option text | Row is one full-width secondary row with a trailing play glyph, help **"Run this step now"** (web per-row button reads "Run"). Header **"Next"** (primary) and "Previous" (quiet). **"Add step from the next scene"**, with the helper "Pick a scene first" when disabled. Clip, layout and brand-mark choices show only in Edit, with labels "Layout", "Media", "Brand mark". Empty: "No steps yet. Press Edit to add the steps of your show." Help sheet says "Next" |
| C28 | Both. "Autopilot" (slide following) next to "Auto-director" and "Auto layout" | Two near-identical names; on web two screens both titled Autopilot | The slide-following feature is named **"Follow speech"** everywhere (web Rundown sub-tab and the Presentation section; native card). Switch: **"Advance slides as the words are spoken"**. The words box is **"The words on your slides"**; there is no picker for kinds of words. "Install the speech engine" on both |
| C29 | Web on/off wording (On/Off, Turn on/Turn off, Armed/Disarmed, "We are live / We are off air", inverted plugin bypass) | Six wordings; one inverted | The switch component with fixed labels: "Auto-director", "Live captions", "Follow speech", "Auto layout", "Show slides on the stream", "Brand mark"; plugin switches are labelled by the plugin name and on means active. The duplicate Auto-director toggle in "Right now" is removed |
| C30 | Web Mixer | "Listen" used for three things; "+ Add plugin" truncated | **"Solo"** (next to Mute), **"Send to headphones"**, **"Hear the program in headphones"**, **"+ Plugin"** |
| C31 | Mac Outputs "On this Mac" card | Picker "Into"; "Present a Deck…" filed under Outputs | Picker **"Send its sound to"**, shown only while the virtual microphone is on, helper "Other apps then pick it as their microphone."; the deck button becomes **"Open slides…"** in the Slides panel's empty state (the Slides rail entry shows on Mac even with no deck) |
| C32 | Native brand-mark corner grid | Blank rectangles | A dot in the matching corner of each cell and help with the corner name |

### 3.3 Titles and overlays

| # | Where | Now | Becomes |
|---|---|---|---|
| C33 | Both. Edit on a title | Native: unlabelled sliders icon, designed titles only. Web: none | Labelled **Edit** on every row (section 2.1) |
| C34 | Both. Show on air / Take off air / Show / Hide | Two wordings, loud | **"Show" / "Hide"** everywhere (rows, editor, brand mark), secondary with the On air state |
| C35 | Native per-row outputs icon menu ("Where it shows") | Unlabelled | Removed from the row; **"Shows on"** in the editor's Position group |
| C36 | Native designer tabs "Part / Position / Animation / Text / Parts" | "Part" and "Parts"; help text says "layer" | **Text, Look, Position, Timing, Layers** (section 2.2), the word "layer" throughout |
| C37 | Both. Overlay options wording | "Original look", "Wait for Start when it goes up", "Take it down at zero", "Take it down by itself after…", Start/Pause/Reset/Restart | **"Reset look"**, **"Start counting only when I press Start"**, **"Hide when it reaches zero"**, **"Time on air"**, one Start/Pause button plus "Reset" |
| C38 | Web overlay field labels | Raw keys ("name", "role", "handle") | Real translated labels (section 2.2, Text group); unknown keys fall back to the key with a capital |
| C39 | Web designer "Choose a picture" | Bug: shares `data-dpick` with the preset tiles, so the first preset opens a file chooser | Attribute renamed `data-dpickimage`; dead `[data-dnew]` handler removed |
| C40 | Web raw values as labels (layout slots "content", "cam1"; "bottom / top"; "small / medium / large"; "good / ok / poor") | Untranslated ids | "Main content", "Camera 1" to "Camera 8", "Bottom", "Top", "Small", "Medium", "Large", "Good", "Fair", "Poor", "Matched", "Drifted"; first layout tile "No layout (scene as built)" |
| C41 | Web colour-match chip | Can draw orange to yellow hues | Neutral grey toward rose for warm and toward blue for cool; no hue between 30 and 70 degrees |
| C42 | Web pause card | Bug: saved countdown never shown and cleared by Save; typed path only; duplicate "Pause now" | Shows the stored value; "Choose…" button; duplicate button removed |
| C43 | Both. Glossary | "Main source", "Sources", "shot", "switcher", "Camera or scene" | **Scene** = what goes on air; **source** = a camera, screen or file inside a scene. Web: "Open the switcher" becomes "Back to the picture", "Put it on the switcher" becomes "Make it a scene", "shot" becomes "scene"; the edit export is named `snapeye-edit` |
| C44 | Web strings naming other companies' products (meeting, editing and streaming apps, camera brands, cast devices, a font) | Against the standing rule | Neutral wording: "for meeting apps and browsers", "open the same edit in your video editor", "RTMP or RTMPS server", "Find cast devices"; placeholders "My channel", "rtmps://…". Completed by the owner's decision of 2026-12-17 (7.5, 7.7): "Wireless display", "Cast device: <name>", "Network camera with its own controls" with no list of makers, no named streaming services in the destination picker, and neutral sentences for the virtual camera, virtual microphone and slide import |

---

### 3.4 Effects stage

The Effects panel is one tool, not a card of sliders: source tiles chosen by picture, a stage with the source's raw picture and
the crop box on it (the picture is the control), and a short tools column. Landscape is its own two-column layout. Full spec:
`design/STUDIO-EFFECTS.md`.

## 4. Quiet-down list

Every button that loses weight, and what it becomes. Tiers are those of 1.2.

### Native (all were `SEPrimaryButtonStyle` unless noted)

| Button | File | Becomes |
|---|---|---|
| Overlay "Show on air" / "Take off air" | `StudioOverlays.swift` | Secondary "Show" / "Hide" with the On air state |
| Overlay "Add" | `StudioOverlays.swift` | Gone (chips in "Add a title or overlay") |
| Brand mark "Show" / "Hide" | `BrandMark.swift` | Secondary with the On air state |
| Clip "Play" / "Pause" | `StudioView.swift` | Icon button (quiet), Selected state while playing |
| "Add step for the preview" | `StudioView.swift` | Secondary "Add step from the next scene" |
| "Undo the last move" | `StudioView.swift` | Secondary |
| "Install the speech engine" | `StudioView.swift` | Secondary |
| Title preset "Save" | `TitleEditor.swift` | Secondary |
| "Add destination" (opens the form) | `StudioShell.swift` | Secondary "Add a destination"; the form's "Save" is the one primary |
| Every `SESecondaryButtonStyle` (headline, 44 high, full width): "Mute", "Solo", "Open", "Restart", "Stop", "Clear samples", "Standby", "Reset", "Hide all titles", "New blank project" | Studio files | Secondary at 32 high, hugging content |
| Icon-only boxed buttons: edit, trash, play, pencil | `TitleEditor.swift`, `MixerEditing.swift`, `StudioProjects.swift` | `StudioIconButtonStyle` (trash: destructive) |
| System `.bordered`: "Use all of them", destination "Start" / "Stop", service buttons, "Add text / box / picture", "Free preview" | `StudioShell.swift`, `TitleEditor.swift`, `StudioPaywall.swift` | Secondary (service buttons as full-width secondary rows; "Free preview" quiet capsule) |
| System `.borderless` and unstyled: "Back", "How Studio works", "Restore purchases", "Keep trying everything else", cue name buttons, cue arrows, layer arrows | several | Quiet (cue row per C27) |
| Mac default push buttons "Add video…", "Present a Deck…" | `StudioWindow.swift` | Secondary |
| `.toggleStyle(.button)` toggles (Preview first, Monitor) | `StudioShell.swift`, `MixerEditing.swift` | Switch (Preview first) / secondary with Selected state (Monitor) |
| Selected rail button (solid indigo block) | `StudioShell.swift` | Selected state (accent-soft) |
| Title tabs, layer chips, corner picker, paywall selection (`Color.accentColor` / indigo) | `TitleEditor.swift`, `BrandMark.swift`, `StudioPaywall.swift` | Selected state in the Studio accent |
| Deletes of every look (boxed trash, red trash, system destructive, text "Delete", "Remove channel", "Remove destination", editor footer "Delete") | several | Destructive tier, each behind a confirmation (cue and layer removal may stay immediate) |
| Go Live gradient that starts at light teal with white text | `StudioShell.swift` | Live tier (it gains size, loses the low-contrast label) |

### Web (all were `.btn.primary` unless noted)

| Button | File | Becomes |
|---|---|---|
| `.btn.primary` itself (gradient, glow, white label) | `studio.css` | Flat accent, `--on-accent` label, no shadow |
| Notice banner "Cancel" / "Undo"; help "Close" | `studio.js` | Secondary; Close is quiet |
| "Save project" | `projects.js` | Secondary |
| "Add" (overlay, title, media, reference), "Use this picture", "Choose…" pairs | `overlays.js`, `designer.js`, `media.js`, `bug.js`, `views.js`, `presentation.js` | Secondary |
| "Show on air" on every overlay card and in the designer | `overlays.js`, `designer.js` | Secondary "Show" / "Hide" with `.onair` |
| Selected chip in "My titles" | `designer.js` | Gone (list rows) |
| Library "Save" (three per page), "Save song", "Save look" | `library.js`, `presentation.js` | Secondary |
| "Pair a phone", "Connect", "Load these slides", "Re-render", "Start recording" | `phone.js`, `follow.js`, `views.js` | Secondary |
| Clip "Play" (`.btn.big.primary`, 64 px) | `media.js` | Secondary icon button, no `.big` |
| Per-destination "Start" | `stream.js` | Gone (switch "Include in Go Live") |
| Panel "Record", "Go live" / "End the stream" (`.btn.big`) | `views.js`, `stream.js` | Gone (C17) |
| Header "Go: next step" | `views.js` | Stays the Rundown panel's one primary, renamed "Next" |
| Inline filled red `.btn.danger`: "Delete scene", "Remove layer", camera "Remove", layout "Delete", library "Delete" | `views.js`, `layouts.js`, `library.js` | `.btn.destructive` behind `ask()`; `.btn.danger` stays only on the confirm button, Stop recording and End stream |
| Selected sub-tab (solid accent + glow), selected rail item (solid accent), selected segment (solid accent, white label) | `studio.css` | Selected state |
| Status pills | `studio.css` | Dot + text (C09) |
| Hover lift on every `.btn`, scene and layout tiles; glows on primary, danger, sub-tab | `studio.css` | Removed (Go Live keeps its glow) |
| Top bar, rail, strip, cue chip, float controls (three different translucent recipes, opaque bars) | `studio.css` | The one `.glass` recipe, radius 20, inset 8 |

---

## 5. Lanes

The lanes share no file. Each works top to bottom; every task ends with its tests (section 6) and its
strings in all nine languages. Use the strings in section 8 letter for letter.

### 5.1 Native lane: owns `apple/**` only

1. **Theme and styles** (`Design.swift`): add `StudioTheme` (1.1), `StudioButtonStyle`,
   `StudioIconButtonStyle`, `StudioGoLiveButtonStyle`, `studioGlass(radius:)`, a `StudioCard` (or pass the
   theme to `SECard`) with card title 15 semibold. Leave `SE` and the two `SE…ButtonStyle`s for non-Studio
   screens.
2. **Always dark**: one colour-scheme override at the shell root in `StudioShell.swift` (and on Studio
   sheets and popovers); drop the per-view overrides.
3. **Top and bottom bars** (`StudioShell.swift`, `StudioView.swift`): C01, C02 (delete `StudioOutputMode`,
   `outputMode`, both pickers), C03, C04, C05, C06, C07 (mark in the bar; delete `header` and `pictureRow`),
   C08, C09, C10, C12 (`StudioModel.showMessage(_:kind:)`), C14. Go Live to the Live tier.
4. **Sweep the buttons**: every Studio file (`Studio*.swift`, `TitleEditor.swift`, `BrandMark.swift`,
   `StudioSlides.swift`, `MixerEditing.swift`, `ProgramMonitor.swift`, `apple/macOS/App/StudioWindow.swift`,
   `apple/iOS/App/StudioScreen.swift`) per section 4; literals for radius, spacing and colour replaced by
   theme members; one helper-text style.
5. **Titles list** (`TitleEditor.swift`, `StudioOverlays.swift`, `StudioShell.swift`): section 2.1. One
   list, one add section; remove `OverlaysCard`'s forms and picker, "More", the per-row outputs menu.
6. **Editor for every kind** (`TitleEditor.swift`, `StudioOverlays.swift`, `StudioModel.swift`): shared
   header, play row, tabs Text / Look / Position / Timing / Layers; the non-design body reuses
   `OverlayEditor`'s fields regrouped, plus the Timing and Position controls it lacks today (entrance, exit
   and their lengths, "Time on air", opacity, "Distance from the edge", "Shows on"). Commit rules of 2.2.
   `StudioModel.designPreview` sends any kind (keep its conversions; drop the forced `"design"` default
   only when `overlay_kind` is present). Add a pure `static func previewRequest(overlay:width:moment:atMs:safeArea:transparent:) -> [String: Any]`
   so the request can be tested without an engine.
7. **Edit canvas on the picture** (`StudioModel.swift`, `StudioShell.swift`, `TitleEditor.swift`):
   `@Published var editPreview: StudioEditPreview?` (`overlayID`, `image: CGImage?`, `onAir: Bool`,
   `unavailable: Bool`) set by the editor and cleared when it closes; in the wide layout `programPicture`
   draws it as an overlay with the badge and hosts the drag box; in the compact layout the canvas is pinned
   at the top of the sheet. On-air rule and "Preview not available" per 2.2.
8. **Rail and panels**: C15 (add `effects`, `settings` to `StudioPanel`, in the shared order), C16, C18,
   C19, C20, C21, C22, C25, C26, C27, C28, C31 (Mac), C32, C13 (context menu items).
9. **Strings**: add or change entries in `apple/Localization/fragments/*.json` and regenerate
   `Localizable.xcstrings` the way the repo already does; nine languages; remove strings no longer shown.
10. Update the UI tests in `apple/iOS/UITests` and any Mac UI tests that name
    `studio-source-picker`, `studio-output-mode`, `studio-overlay-*` forms or "Preview Mode".

### 5.2 Web lane: owns `crates/snapeye-app/ui/studio/**`, `web-tests/**`, and for 2.4 only `crates/studio-host/**` and `design/STUDIO-PROTOCOL.md`

1. **Engine** (2.4): `crates/studio-host/src/lib.rs` `design_preview`, cases in
   `crates/studio-host/tests/design_preview.rs`, the protocol paragraph.
2. **Bugs first**: C39 (`designer.js`), C42 (`views.js`), reversed arrow names in C23.
3. **Tokens and tiers** (`studio.css`): dark block unconditional (`color-scheme: dark`); tokens of 1.1
   (add `--r-xs`, `--s0..--s4`, `--accent-soft`, `--live`, `--glass`, `--glass-line`); replace literal
   radii and off-palette colours (`#1eaaaa`, `#d65096`, `#6b4fd6`, `rgba(79,70,229,…)`, `#0c0f1a`,
   undefined `--surface2`, `--danger`, `--panel2`); button tiers and states of 1.2 (`.btn.destructive`,
   `.btn.icon`, `.btn.onair`, `.btn.golive`, `.switch`); card titles; pills; remove lifts and glows.
4. **Top and bottom bars** (`index.html`, `studio.js`, `views.js`): C01, C02, C03, C04, C05, C06, C07
   (the mark already exists; add the help text to the locked buttons), C08, C09, C11, C13, C17.
5. **Sweep the buttons** per section 4 across `studio.js`, `views.js`, `overlays.js`, `designer.js`,
   `media.js`, `projects.js`, `library.js`, `bug.js`, `phone.js`, `follow.js`, `presentation.js`,
   `layouts.js`, `stream.js`; every delete of user-made content through `ask()`.
6. **Titles list** (`studio.js` GROUPS, `designer.js`, `overlays.js`, `protocol.js`): section 2.1. Titles
   group sub-tabs become "Titles" and "Brand mark"; `protocol.js` keeps the raw state item for every
   overlay (`raw`) so the editor can send it.
7. **Editor for every kind** (`designer.js`, `overlays.js`): one editor shell (header, live note, play
   row with scrubber, groups Text / Look / Position / Timing / Layers); overlay `settings()` regrouped
   under it with entrance and exit lengths as fields (no fixed 400 ms); the designer gains Name, "Distance
   from the edge", Opacity, "Shows on", stagger, shadow, outline, letter spacing, shrink to fit, "Time on
   air" (parity with native). Draft-first redraw and commit rules of 2.2.
8. **Edit canvas on the stage** (`designer.js`, `views.js`, `studio.css`): one canvas element mounted in
   the on-air monitor at 761 px and wider, at the top of the panel below that; badge; on-air rule;
   "Preview not available". `transports.js`: the fake engine's `eng.preview` records each request in
   `eng.previewAsked` for the tests.
9. **Panels**: C16, C18, C19, C20, C23, C24, C25, C27, C28, C29, C30, C38, C40, C41, C43, C44.
10. **Glass chrome** (`studio.css`, `index.html`): top bar, rail, strip, chip and float controls on the
    one glass recipe, inset 8, radius 20; panel header per 1.2.
11. **Strings**: every new or changed string in all nine `i18n/*.json` (and `i18n/fragments` as the repo's
    flow requires); remove unused ones; keep `i18n-guards` green.

---

## 6. Tests (CI only; nobody runs them on the owner's Mac)

### 6.1 Native: `apple/SnapEyeKit/Tests/SnapEyeKitTests/`

New `StudioPolishTests.swift` (plus updates where noted):

1. `StudioTheme` values equal the table in 1.1; no theme colour has a hue between 30 and 70 degrees with
   saturation above 0.2; `rLg == 20`.
2. Source scan (same technique as `WordsLintTests`): no `SEPrimaryButtonStyle`, `SESecondaryButtonStyle`,
   `.buttonStyle(.bordered`, `.buttonStyle(.borderless`, `SE.accent`, `accentGradient`, `Color.accentColor`
   in the Studio source files listed in 5.1 task 4; no `studio-source-picker`, `studio-output-mode`,
   `StudioOutputMode` anywhere under `apple/`.
3. `StudioPanel.allCases` order is scenes, titles, audio, effects, media, slides, rundown, destinations,
   settings; `destinations.short` and `.title` are both "Outputs".
4. Title rows: from a fixture state with one item of each overlay kind, the row model gives every item an
   Edit action, a Show/Hide press of `overlay_show` / `overlay_hide`, and the right delete op
   (`design_delete` for designs, `overlay_delete` otherwise). Extend `TitleDesignerTests.swift`.
5. `StudioModel.previewRequest`: for a banner state item the request body carries
   `overlay.kind == "banner"`, `bg == "none"` when transparent, the given `width`, `moment`, `at_ms`,
   `safe_area`; for a design item it is unchanged from today.
6. Edit preview state: opening an editor on an off-air item sets `editPreview` with `onAir == false`;
   an on-air item gives `onAir == true` and no image is drawn; closing clears it; a nil picture from the
   transport sets `unavailable`.
7. Field commit: a text change is sent after the debounce and on focus loss (drive the editor's view
   model with a fake transport from `StudioClientTests`' helpers and assert one `overlay_edit`).
8. `showMessage` kinds: a view-raised hint is `.hint`; an engine refusal is `.error`.
9. Destination row model: the switch sends `stream_select`; Remove is disabled while live.
10. `LocalizationTests`: every string in section 8 exists in all nine languages; `WordsLintTests` stays
    green; `StudioPlanTests` unchanged and green (the gate did not move).
11. `apple/iOS/UITests/SnapEyeUITests.swift`: update for "Preview first", the removed pickers, and add one
    flow: open Titles, tap `studio-title-edit-<id>` on a banner, see `studio-title-preview` and
    `studio-title-preview-badge`, tap `studio-title-done`.

### 6.2 Web: `web-tests/studio/studio.test.mjs` with the fake engine

1. Top bar: no `#mainsrc`, no `#outmode`; `studio-preview-mode` reads "Preview first"; Record and Go Live
   are both present in every state; with `?plan` locked, both carry the lock mark and the help text, and
   the existing gate checks pass unchanged.
2. Preview first off: no Take or Cut on screen; on: both present, the transition group is labelled "Take
   with" and has no "Cut" choice; the two monitors read "On air" and "Next".
3. Titles panel: no "Overlays" sub-tab; `In this show` has one row per fake overlay of every kind; every
   row has `title-edit-<id>`, `title-show-<id>`, `title-more-<id>`.
4. Edit a banner: click `title-edit-<id>`; at 1280 px wide `design-canvas` is inside the on-air monitor
   and not inside the panel; at 700 px it is inside the panel; `edit-preview-badge` reads "Preview: not on
   air"; `eng.previewAsked.at(-1)` has `bg: "none"`, the overlay's id and `overlay_kind: "banner"`; the
   fake engine's state shows the overlay still off.
5. Draft first: typing in the Text field adds a preview request containing the new text before any
   `overlay_edit` is recorded; after the debounce exactly one `overlay_edit` is recorded; blur commits.
6. On air: show the overlay, open its editor; the badge reads "On air", `title-live-note` is visible, no
   new preview picture is laid on the stage; Hide in the note sends `overlay_hide`.
7. Done, Esc and opening another rail panel each remove `design-canvas` from the stage.
8. Delete from the row menu asks first (`confirm-yes`), then sends the right op; the same for a scene, a
   project, a saved rundown, a mixer channel.
9. C39: with a title open, clicking the first preset tile selects the preset and opens no file chooser;
   the picture layer's "Choose a picture" calls the chooser.
10. C42: a saved pause countdown is shown in its field and survives a second Save.
11. Outputs: the panel contains no `studio-record` or `studio-golive` copy; a destination row has the
    "Include in Go Live" switch and no "Start"; rail and panel title both read "Outputs".
12. Style guards, read from `studio.css` as text: `.btn.primary` has no `gradient` and no `box-shadow`;
    only `.golive` has a glow; no `translateY(-1px)`; no `#fff` label on an accent fill; no
    `prefers-color-scheme` block; none of the removed hex values; no literal `border-radius` other than the
    tokens, `50%` and `999px`. At most one `.btn.primary` is present in each panel the test opens.
13. C41: for warm = 0, 0.5 and 1 the chip's computed hue is outside 30 to 70 degrees.
14. `i18n.test.mjs`, `i18n-guards.test.mjs`: every section 8 string in nine languages; none of the removed
    strings ("Main source", "Preview Mode", "Stream + Record", "Go: next cue", "Show on air", "Take off
    air", "Autopilot") is still shown; the forbidden-words lint stays green.
15. Refresh the screenshots under `web-tests/studio/shots` in CI.
16. Panels float (7.6), block `panel-floats`: at 1664, 1280 and 900 px wide the stage and the on-air picture
    have the same rectangle with a panel open; the panel overlaps the stage; the strip, the docked row and
    the Next picture end left of the panel; the Take row is one line and the stage has no more vertical
    overflow than with the panel closed; a tile, Take, Record and Go Live can be pressed with the panel
    open; the x, the rail button and Esc close it; at 390 px it is still a sheet. In `title-designer`: the
    edit canvas equals the picture's rectangle and the badge is left of the panel. `chrome-no-overlap`:
    with a panel open the bars, the rail, the panel and the controls do not collide and the picture stays
    clear of the bars and the rail; the picture and the panel are allowed to overlap (that is 7.6).
17. Neutral names (7.7), block `neutral-names`: none of the listed names is in any value of the nine
    tables, nor in the text, options, titles, labels or placeholders of any rail panel and view (camera
    kinds, the virtual camera on each kind of system, the destination picker and slide outputs included).
    The fake engine's `neutral_demo` press sends engine sentences as the engine words them today (a clip
    and a phone picture that cannot be decoded, a cast device's note and problem, import report rows);
    the block proves each is shown in its neutral form.
    The streaming services of the destination picker are the one exception (7.7, owner decision 2026-12-17: "keep the named streaming services"):
    their names pass only in the picker and in their own table entries.
    `stream-presets`: every preset the engine sends is offered, the services first; a service fills its
    name, kind and address, shows where to find the key, a service without a fixed address says to paste
    it, a region changes the address, and a Custom kind leaves the name and address to the person.
    `stream` and `stream-no-ndi-platform`: the network video switch reads "Send the picture to other apps
    on this network" with no protocol name, and is absent where the output cannot exist.

### 6.3 Engine: `crates/studio-host/tests/design_preview.rs` (web lane)

1. Each of `lower-third-classic`, `banner-top`, `ticker-bottom`, `countdown-corner`, `social-handle`,
   `comment` added with `overlay_add`, read back as its **state item**, sent unchanged to `design_preview`:
   `ok`, 16:9, and with `bg: "none"` some pixel has alpha 255 and some alpha 0.
2. The same item in stored form (`kind`, `duration_us`, `hold_us`, `style`) draws the same picture.
3. Changing `fields.text` in the request changes the picture; nothing in the engine state changes and the
   overlay's `on` stays false.
4. Ticker: `moment: "hold"` at `at_ms` 0 and 2000 give different pictures.
5. A picture overlay with no file is refused in words; the existing design cases pass unchanged.

---

## 7. Out of scope and owner decisions

Decided here (the default is built unless the owner says otherwise):

1. **Studio is always dark**, on every platform, whatever the system setting.
2. **The top-left dropdown is removed**, not relabelled. The strip is the scene picker.
3. **The Stream / Record / Stream + Record control is removed.** Record and Go Live are the two buttons.
4. **"Show" / "Hide"** is the one wording for titles, overlays and the brand mark.
5. **Other companies' product names leave the web strings** (C44). The owner named no exception
   (2026-12-17, in the owner's words: "use neutral wording"); what that means on the web is in 7.7.
6. **Panels float** (owner, 2026-12-17, in the owner's words: "panels should float"). The picture always
   fills the space between the persistent bars; an open rail panel lies over it and reserves no layout
   space. This replaces the earlier "panel beside the picture" layout. Web, 761 px and wider:
   - The panel is `position: absolute` in `.studio`, 8 px from the rail, `--panelw: clamp(340px, 34vw,
     520px)` wide, solid surface with the panel shadow. `#stage` and the picture have the same size and
     place with a panel open or closed. Nothing but the panel's own frame takes clicks.
   - What must stay in reach sits **beside** the panel, not under it: with a panel open the scene strip and
     the docked row (Take, Cut, "Take with", next cue) are as wide as the part of the stage the panel leaves
     free (`100cqw - var(--panelw) - 8px`), and the small "Next" picture moves to the picture's top left.
     Record, Go Live and Pause are in the bar under the stage, which no panel covers.
   - The narrower docked row must not move the picture. The picture is anchored to the top of the stage
     (`#stage:has(> .livestage) { align-items: start }`, panel open or closed), and beside a panel the
     Take group stays on one line and scrolls sideways when the space is too small (Take and Cut first,
     then "Take with" and the length). The next-cue chip may drop to a second line, which the docked
     picture's height already allows for, so the stage needs no more scrolling than with the panel
     closed. Known cost: in a narrow window with a panel open, the last transition buttons are reached by
     scrolling the Take row sideways.
   - Closing is unchanged: the panel's x, its rail button, Esc.
   - Title editor: the edit canvas still covers the whole on-air picture and maps pointer positions from
     its own rectangle (there never was offset maths for the narrowed stage on the web). Its badge is at
     the picture's top left, the side away from the panel. Known cost: the right part of the picture, and
     so of the edit canvas, is under the panel unless the window is very wide; a title placed there is
     moved with the Position group (place grid) or dragged from its visible part.
   - Below 761 px the panel is the same sheet as before.

Needs the owner:

7. **Standby helper line** (C21). Proposed: "Shows a holding picture until you come back." The exact
   engine behaviour (are microphones muted?) must be confirmed before the sentence ships; until then the
   card has no helper line.

### 7.7 Neutral wording on the web (owner, 2026-12-17)

No other company's product, service or maker name is shown by the Studio page, in any of the nine
languages. Wire identifiers (`kind: "airplay"`, `type: "vendor"`, preset ids, `stream_service` values) are
unchanged; only what is displayed changed.

| Was shown | Now | What a person loses |
|---|---|---|
| Slide output kind "AirPlay" | Label "Wireless display"; the engine's always-unavailable placeholder output of that kind is not listed on the web (it existed only to explain why this computer cannot send to it) | The explanation and its list of alternatives |
| Found cast devices as "Chromecast: <name>", notes "Verified Chromecast" and so on | "Cast device: <name>", "Verified cast device", "Answered like a cast device (maker not checked)", "Did not prove it is a cast device" | Nothing |
| Camera kind "Camera brand (detected)" with a list of five makers | "Network camera with its own controls", the line "Detected automatically. If the camera is not recognised, add it as an ONVIF camera or a PTZ camera instead." and no list; the press carries no `profile`, so the engine detects | Forcing a maker's control method by hand when detection fails; the ONVIF and PTZ (VISCA over IP) kinds are the way out |
| Destination picker with the engine's presets for named streaming services | **Kept: owner decision, 2026-12-17** ("keep the named streaming services"). The picker offers every preset the engine sends: the named services first, then "Custom RTMP or RTMPS", "Custom SRT", "Custom WHIP"; a service fills in its server address, offers its choice of region and shows its "where to find your key" line, in nine languages. The owner was asked about a wireless display label, a list of camera makers and a virtual cable message, not about streaming services; hiding them removed a real feature and broke parity with the Apple app, which shows them from the same engine table (`studio_io::presets`). The names are allowed in the picker and in their own table entries only (block `neutral-names` refuses them anywhere else) | Nothing |
| Network video output: switch "Send the program out over NDI", output label "NDI", slide output "NDI: <name>" | Same wording as the Apple app: the switch reads "Send the picture to other apps on this network", the output label and the slide output kind read "Network video", the slide output is "Network video: <name>", the plan sentence says "network video". The protocol's name stays only in the sentences that tell the person which runtime to install ("NDI is not installed on this computer. Install the free NDI runtime from…", "NDI is not available: … Install the NDI runtime…", "The NDI runtime found at … could not be used") | The protocol's name on the switch; it is still named where the person has to install its runtime |
| Virtual camera and microphone sentences naming operating systems, a camera program and virtual audio cables | Neutral sentences ("This computer needs a virtual audio cable for a virtual microphone… Install one you trust, then pick it here.") | The example of which cable or program to install |
| Slide import refusal naming three slide apps | "Studio imports slide decks (.pptx) and PDF files. From other slide apps, export to .pptx or PDF first" | Nothing |
| "Use a phone or iPad as a wireless camera", "macOS is waiting…in System Settings" | "phone or tablet", "Your computer is waiting for you to approve the SnapEye camera extension in its settings." | Nothing |
| Clip, recording and phone-picture errors naming the operating system, its media components and its store | "This computer has no decoder for the video in this file. H.264 comes with the system (some editions need the system's optional media features, added in its settings); HEVC, AV1 and VP9 need their video extensions from the system's app store.", "This edition of the system lacks its optional media features. Open the system's settings, find the optional features, install the media features and restart SnapEye.", "…it needs the system's H.264 decoder.", "The system's media service did not start", "No H.264 encoder found (install GStreamer with x264)" | The exact settings path and the exact name to search for in the system's optional features |
| Virtual camera errors "Windows reported: …", "the virtual camera needs Windows 11 22H2 or newer (this is build N)" | "The system reported: …", "the virtual camera needs a newer version of this computer's system" | The version and build numbers |
| A cast output's problem starting with or containing the product name | "Cast device <name>: …" (only in a cast output's own note and problem: `outputNote`, `outputProblem`) | Nothing |
| Slide import: "not a PowerPoint file", report rows naming the slide app and its diagram feature | "not a slide deck (.pptx) file: …", "a diagram is drawn from the picture of it saved in the deck…", "a diagram (<kind> layout) is redrawn…; the original's exact spacing, shapes and colours are not carried", "the table uses a built-in style…", "a diagram is not drawn by the editable import…" | Nothing (the report rows are engine text and are shown in English, as before) |
| Support view row "Star SnapEye on GitHub" | "Give SnapEye a star" (the link is unchanged) | The name of the site the link opens |

How: the page's own strings were reworded. Sentences that come from the engine (crates `studio-vcam`,
`studio-host`, outside the web lane) are swapped for their neutral form on their way to the page by
`neutral()` in `crates/snapeye-app/ui/studio/neutral.js`, which `esc()` calls; the neutral sentences are the
table keys (`i18n/fragments/studio-neutral-names.json`). When the engine is reworded, delete the matching
entry there. The three short cast notes are matched only as a cast output's whole note, so the same words
typed by a person are never changed; the swaps in `esc()` are whole engine sentences or long parts of one.

Engine source lines still to be reworded by the engine lane (each is swapped on the web until then):
`crates/studio-video/src/clip_win.rs:67`, `crates/studio-video/src/win.rs:219`,
`crates/studio-io/src/phone_decode.rs:9`, `crates/studio-io/src/win_encode.rs:65`,
`crates/studio-host/src/lib.rs:456,1358`, `crates/studio-host/src/present.rs:409-414,916,1490`,
`crates/studio-vcam/src/capability.rs:37,43`, `crates/studio-vcam/src/platform/windows.rs:28,37`,
`crates/studio-slides-out/src/cast.rs:763`, `crates/studio-slides-out/src/airplay.rs:14`,
`crates/studio-slides/src/import/flatten.rs:23`, `crates/studio-slides/src/import/pptx.rs:17,794,864,868,879,1211,2018`.
Engine text with names that the Studio page does not show today, so nothing swaps it: the chat reader's
key messages (`crates/studio-io/src/chat.rs`, a video service and its maker) and the encoder names in
`crates/studio-video/src/gstmedia.rs` and `crates/studio-io/src/encode.rs`. They need the same rewording
before a page shows them.

Kept on purpose, to be confirmed or changed by the owner: the named streaming services of the destination
picker (see the table); protocol and format identifiers a person must
match against their own equipment or files (RTMP, RTMPS, SRT, WHIP, WebRTC, ONVIF, VISCA, VST3, H.264,
AAC, FCPXML, EDL, PDF, .pptx); open-source components a message tells the person to install (PipeWire,
PulseAudio, v4l2loopback, GStreamer, ffmpeg, LibreOffice); names the person's own devices report (a
camera's model, an audio device's name) and names the person types. Not in the web lane and still naming
the operating system: the shell windows' strings (`crates/snapeye-app/ui/settings.html`, the tray and the
installer, for example "Start SnapEye with Windows", "Windows error {1}").

Out of scope for this pass (follow-ups):

- A true draft mode for a title that is on air (hold edits, preview the draft, "Apply"). The preview op
  already accepts an unsaved draft, so no engine work is needed later.
- Moving every slide feature under one "Slides" rail item on web, and moving the Follow speech card into
  the Slides panel on native (this pass only renames).
- Giving the post-show "Edit" timeline its own rail item.
- Reporting the layout in use from the engine (C22) if it is not in the state today.
- "Choose a file…" first with the typed path behind a disclosure for media, brand mark and keyer paths.
- Collapsing rundown cue rows on web into a disclosure.
- Merging the two preview paths inside `crates/studio-video`.

---

## 8. Canonical strings

English source; both lanes use these exactly and translate each into de, es, fr, it, ja, ko, pt-BR, zh-Hans.
Strings that already exist keep their existing translations.

Bars: "Preview first" · "Tiles pick the next scene. Press Take to put it on air." · "On air" · "Next" ·
"Take" · "Put the next scene on air with the transition" · "Cut" · "Put the next scene on air instantly" ·
"Take with" · "Go Live" · "End stream" · "Record" · "Stop recording" · "Starting…" · "Free preview" ·
"Recording and going live need the Studio plan. You can try everything else." · "Help" · "How Studio works
and keyboard shortcuts" · "Off air" · "Not recording" · "Scenes" · "Add a camera" · "Next: %@" ·
"Edit scene" · "Delete scene…"

Help entry: "Record saves the show to a file on this device. Go Live sends it to the destinations you set
up. Use both to do both. Nothing leaves this device until you press one."

Titles: "Titles and overlays" · "In this show" · "Hide all" · "Add a title or overlay" · "Delete this
preset" · "Edit" · "Change the words, look and position" · "Show" · "Hide" · "Duplicate" · "Delete…" ·
"Delete "%@"?" · "Done" · "Preview: not on air" · "Preview not available" · "On air now: changes show to
viewers as you make them." · "Text" · "Look" · "Position" · "Timing" · "Layers" · "Select a layer to style"
· "Title" · "Subtitle" · "Label" · "Name" · "Role" · "Handle" · "Comment" · "Author" · "Words shown at zero"
· "Text colour" · "Background colour" · "Text size" · "Reset look" · "Size" · "Distance from the edge" ·
"Opacity" · "Shows on" · "Coming in" · "Going out" · "Time on air" · "Until hidden" · "One after another" ·
"Hide when it reaches zero" · "Start counting only when I press Start" · "Start" · "Pause" · "Reset" ·
"Save as my preset" · kinds: "Lower third", "Banner", "News ticker", "Countdown", "Picture", "Social
handle"

Outputs: "Outputs" · "Stream and record" · "Streaming destinations" · "Add a destination" · "Recording" ·
"Other outputs" · "Backup and network" · "Include in Go Live" · "Stop this one" · "Remove…" · "Remove
"%@"? Its stream key is deleted." · "Ready" · "Starting…" · "On air" · "Reconnecting…" · "Problem" · "Keep a
copy on this device while streaming" · "Record and Go Live are under the picture." · "Studio plan" · "Send
its sound to" · "Other apps then pick it as their microphone." · "Open slides…"

Panels: "Effects" · "Settings" · "Switching help" · "Rotate and crop a source" · "Reset rotation and crop"
· "How it will be turned" · "Add to show" · "In the show" · "Next" · "Previous" · "Run this step
now" · "Run" · "Add step from the next scene" · "Pick a scene first" · "No steps yet. Press Edit to add the
steps of your show." · "Layout" · "Media" · "Brand mark" · "Follow speech" · "Advance slides as the words
are spoken" · "Install the speech engine" ·
"Editing scene" · "Show / Hide" · "Add a source to this scene" · "Solo" · "Send to headphones" · "Hear the
program in headphones" · "+ Plugin" · "Back to the picture" · "Make it a scene" · "Main content" · "Camera
%d" · "No layout (scene as built)" · "Bottom" · "Top" · "Small" · "Medium" · "Large" · "Good" · "Fair" ·
"Poor" · "Matched" · "Drifted"
