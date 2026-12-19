# Studio rundown: a feature that explains itself

Status: spec, not built. Branch `studio-rundown`. Design language: `design/STUDIO-POLISH.md` (tokens,
button tiers) and `Design.swift` (`StudioCard`, `StudioButtonStyle`). Protocol: `design/STUDIO-PROTOCOL.md`.

The owner's report (iPhone, Rundown panel): "The cues feature is unclear like why would the user want to
set them up what do they do". The panel showed a card "Cues" with "Edit", one line of grey text, a quiet
"Previous cue", a big teal "Next cue" that was disabled, and under it a full, live-looking "Follow speech"
card about slides with no slides loaded.

## 0. The words (for every team, the help guide included)

| Thing | The one word a person sees | Never shown |
|---|---|---|
| The panel and the list | **Rundown** | cue list, script |
| One row of it | **step** ("Step 3", "Add a step", "Remove step") | cue |
| Run the following step | **Next** (button: "Next: Interview"; key list: "Next step") | Go, Next cue, Run |
| Run the one before again | **Previous** (key list: "Previous step") | Back, Previous cue |
| The step that ran last | **Now** (red dot) | current, on air, live |
| The step Next will run | **Next** (green dot) | armed, cued, standby |
| What a step changes | **scene**, **layout**, **titles**, **clip**, **brand mark** | actions, overlay, bug, media |
| A step that moves on alone | **goes on by itself** | timer, auto-advance |

`cue` stays in code, protocol ids (`cue_add`, `go`, `back`, `cue:<id>`), accessibility identifiers and test
ids. It is in no string. The three places outside this lane that still say "cue" to a person are listed in
section 10 for their owners.

The sentence that says what Next does, shown under the button, six words: **"Next puts the step on air."**

## 1. How it really works today (read from the code)

Engine (`crates/studio-core/src/rundown.rs`, `studio.rs`):

- A rundown is an ordered list of cues. A cue has an id, a name, a list of actions and an optional
  `timer_us` (run the following cue this long after this one ran).
- Actions a cue can hold: `scene` (switch the program to a scene, optional transition), `layout` (switch a
  scene's layout), `overlay` on/off (a title from the Titles list), `title`/`hide_title` (the older fixed
  titles), `media` (play, pause, stop, restart, seek a clip), `bug` on/off (brand mark), `standby`,
  `resume`, `record` on/off, `slides` and `host` (opaque commands the host app may or may not take),
  `music`, `note` (does nothing).
- `go` runs the cue after the cursor; `back` runs the one before it **again**; `cue:<id>` jumps to a cue
  and runs it at once. Running a cue applies every action immediately: a `scene` action calls the same
  switch as a cut or Take, **it does not go through Preview and does not wait for Take**.
- At the last cue `go` is disabled. Nothing puts the cursor back at the start except loading or clearing
  the rundown. There is no way to choose which cue is next without running it.
- Edit presses: `cue_add {name, actions?, timer_us?, id?, after?}`, `cue_remove`, `cue_move {to}`,
  `cue_rename`, `cue_set_actions {actions, timer_us?}`, `cue_media {index, op, clip}`,
  `cue_layout {index, layout}`, `cue_bug {index, on}`, `rundown_undo`, `rundown_redo`. An empty action list
  is allowed. A phone remote may press all of them (`remote_policy.rs`).
- The state lists each cue with `index`, `actions`, `timer_us`, `current` (ran last), `next`.
- Keys by default: Enter is `go`, Backspace is `back`.

Apple kit (`StudioView.swift`, `var cues`): a card "Cues" with Edit. A row is one button that **runs the cue
at once**, with a red or green 8 pt dot and nothing about what the cue does. Edit mode adds up, down and a
trash that **removes at once**, a name field, "Add cue from the next scene" (scene only, from Preview) and
a clip menu. No layout, titles, brand mark or timer editing. Previous and Next sit at the bottom of the
card, Next as a disabled primary when the list is empty.

Web (`views.js`, `views.rundown`): Previous, Edit and a primary "Next cue" (disabled when empty) on top, a
help line, rows with a name field, a scene select and "Run"; edit mode adds layout, clip, brand mark, move
and an immediate remove, and "Add cue from the next scene". The stage has a chip "Next cue: name".

Follow speech: an engine feature of its own (`crates/studio-follow`). It moves slides from words the person
pastes ("Words to follow", `follow_load`). It has nothing to do with the rundown. On Apple it is a second
card in the Rundown panel only because `panelBody` lists it there (`case .rundown: cues; followSpeech`); on
the web it is already a tab of its own inside the Rundown section.

What is wrong, in one line each: the panel never says what a rundown is for; a row does not say what it
will do; the fastest way to make a step is hidden behind Edit and depends on Preview; the primary button is
big and dead; tapping a row puts it on air with no warning; remove does not ask; half the panel is about
slides.

## 2. Decisions

1. **Word: step.** See section 0.
2. **Next runs at once.** That is what the engine does and what a one-button show needs. The panel says so
   in six words. It does not load the step into Preview.
3. **Tapping a row makes it next; it never puts it on air.** Only the primary button changes the program.
   This needs one small engine addition (`cue_arm`, section 9).
4. **The card has no title.** The panel header already says Rundown (same rule as the Slides card).
5. **No primary unless there is something to do.** Empty: the primary is "Add the first step". With steps:
   the primary is "Next: name". At the end: no primary.
6. **A step is made from the stage**, not from Preview and not from a form: scene, layout, titles that are
   up, a clip that is playing.
7. **Examples make empty, named steps.** They do not guess which of the person's scenes is the "host
   camera". An empty step says so and asks to be filled.
8. **The step editor opens inside the list**, under its row, one at a time. No sheet over the phone sheet,
   no second panel.
9. **Remove asks first**, everywhere. Undo is offered after any edit.
10. **Follow speech stays where it is but stops looking live.** With no words loaded it is one closed row
    under the rundown; opened, it shows only what to do first. Nothing moves between panels (section 8).
11. **Slides in a step are shown, not edited.** A `slides` action is an opaque host command and not every
    host takes it, so the editor does not offer it. A step that already has one says so in its row.
12. **The run bar sits at the top of the card**, above the list, so Next is in view the moment the panel
    opens on a phone and a long list scrolls under it. (The panel's scroll view belongs to another team.)

## 3. Empty state

Shown when the rundown has no steps. No Edit button, no Previous, no Next.

```
+--------------------------------------------------+
| Plan your show as steps.                         |   body strong
| Each step sets the scene, titles and clips at    |   helper
| once, so during the show you press one button:   |
| Next.                                            |
|                                                  |
|  EXAMPLE                                         |   helper, muted, small caps off
|  1  Opening title    Title card                  |   four rows, 60% opacity, dashed 1 px line,
|  2  Welcome          Host camera, name on screen |   not buttons, hidden from the focus order
|  3  Interview        Side by side                |
|  4  Clip             Product video               |
|                                                  |
| [ Add the first step ]            primary        |
| Saves what is on the stage now as step 1.        |   helper
| Start from an example             quiet          |
+--------------------------------------------------+
```

- **Add the first step** runs the capture in section 4.1 and leaves the panel in run mode with one row and
  the button "Next: name". It is never disabled. With nothing on the stage (a blank project) it adds an
  empty step called "Step 1" and the helper reads "Nothing is on the stage yet, so the step starts empty."
- **Start from an example** opens three choices in place, inside the card (plain buttons, not a system
  menu, so every test and assistive tool reaches them):

  | Choice | Steps it adds |
  |---|---|
  | Interview | Opening, Welcome, Interview, Clip, Goodbye |
  | Product demo | Opening, Welcome, Demo, Questions, Goodbye |
  | Class | Welcome, Lesson, Exercise, Questions, Goodbye |

  Under them: "The steps start empty. Open each one and choose what it shows." Choosing one adds the five
  steps (names in the person's language, no actions), switches to edit mode and opens the first step's
  editor. One undo press per step takes them away again.
- A phone that is a remote for a computer shows the same card: adding and editing steps is allowed to it.
  The web page opened as a phone remote keeps its present rule (run only) and shows, instead of the two
  actions, "Build the rundown on the computer, then run it from here."

## 4. Building

### 4.1 Adding a step from the stage

"What is on the stage now" is read from the state the client already has, by one pure function per
platform (`RundownCapture` in Swift, `captureStage` in JS), unit tested against the same table:

| On the stage | Action in the new step |
|---|---|
| A program scene | `scene` with that scene |
| The program scene has a layout chosen (`scene_layout` item) | `layout` with that layout |
| The project has titles (`overlay` items) | `overlay on` for each that is up, `overlay off` for each that is not |
| A clip is playing that is not the program scene's own clip | `media play` for that clip |
| Brand mark | nothing (stays "No change" until set in the editor) |

Name: the program scene's name; with a title up, "scene, title" ("Host, Name strap"); a number is added
when the name is taken ("Host 2"). With nothing on the stage: "Step N". The step is added at the end, or
after the step whose editor is open.

In edit mode the same action is the secondary button under the list: **"Add what is on the stage now"**.
Under it, quiet: "Add an empty step".

### 4.2 A row says what it will do

```
 [thumb]  2  Welcome                              Now      (red dot + word)   or   Next (green dot + word)
          Host · Shows Name strap · Layout: Side by side · Goes on after 10 s
```

- Left: the scene's picture, 48 x 27, radius 6 (the strip's own thumbnails; the scene's first letter on
  surface-2 when no picture has arrived; a dashed empty frame when the step has no scene).
- Line 1: number in muted, the name in body strong, then the state word at the right.
- Line 2, helper size, muted, parts joined by " · ", each with a 12 pt glyph. Built by one pure function
  (`StepSummary`), in this order and with exactly these words:

  | The step has | Words | Glyph (SF Symbol / web icon) |
  |---|---|---|
  | `scene` | the scene's name | `rectangle.on.rectangle` |
  | `layout` | "Layout: %@" | `rectangle.split.2x1` |
  | `overlay on` (one or more) | "Shows %@" (names as a list) | `textformat` |
  | only `overlay off`, or `hide_title` | "Hides titles" | `textformat` struck |
  | `title` (older fixed title) | "Shows %@" | `textformat` |
  | `media` play / pause / stop / restart | "Plays %@" / "Pauses %@" / "Stops %@" / "Restarts %@" | `play.rectangle` |
  | `bug` on / off | "Shows the brand mark" / "Hides the brand mark" | `seal` |
  | `timer_us` | "Goes on after %lld s" | `timer` |
  | `standby` / `resume` | "Standby card" / "Back from standby" | `pause.rectangle` |
  | `record` on / off | "Starts recording" / "Stops recording" | `record.circle` |
  | `slides` | "Moves the slides" | `play.rectangle.on.rectangle` |
  | `host` | "Sends a command" | `arrow.up.forward.app` |
  | `note` | the note's own text | `text.bubble` |
  | nothing | "Does nothing yet. Choose what it shows." in info blue | `info.circle` |

  A name that no longer exists (a deleted scene or title) is not drawn; the engine already strips such
  actions when the thing is deleted.
- The line wraps to two lines at most, then truncates. The full sentence is the row's accessibility value.

### 4.3 Edit mode

"Edit" (quiet, top right of the run bar; "Done" while on, selected look) is offered only when there are
steps. In edit mode:

```
 [≡]  [thumb]  2  Welcome                          [↑] [↓]
               Host · Shows Name strap
```

- `≡` drag handle: drag to reorder (Apple `onDrag`/`onDrop` on the rows, web pointer drag with a drop line).
  One `cue_move` when dropped.
- Up and down icon buttons stay, for people who cannot drag and for the tests; also offered as the row's
  accessibility actions "Move up" and "Move down".
- Tapping the row opens its editor under it and closes any other.
- Top right, next to Done, a quiet "Undo" appears while the engine's `rundown_undo` is enabled.
- Under the list: "Add what is on the stage now" (secondary), "Add an empty step" (quiet).

### 4.4 The step editor (in place, compact)

Every change is sent at once, as elsewhere in Studio; there is no Save. Sections that cannot apply are not
drawn (no clips in the project: no Clip section).

| Field | Control | Sends |
|---|---|---|
| Name | text field | `cue_rename` |
| Scene | one row of scene tiles with their pictures, scrolling sideways; first tile "No change" | `cue_set_actions` (scene replaced or removed, the rest kept) |
| Layout | chips: "No change" + the project's layouts | `cue_layout` |
| Titles | switch "Set the titles"; when on, one switch per title in the project. Helper: "Titles that are on show. The rest hide." When off: "Titles stay as they are." | `cue_set_actions` (every `overlay`, `title`, `hide_title` action replaced) |
| Clip | chips: "No clip" + the project's clips; then Play / Pause / Stop / Restart | `cue_media` |
| Brand mark | segmented: No change / Show / Hide (only when the project has one) | `cue_bug` |
| Go on by itself | switch; when on, a seconds stepper (1 to 3600, starts at 10) and "Next runs by itself after this long." | `cue_set_actions` with `timer_us` |
| Also does | read-only lines for `slides`, `host`, `standby`, `resume`, `record`, `note`: kept untouched | nothing |

Footer: "Duplicate" (secondary: `cue_add` after this step with the same actions and time, named
"%@ copy"), "Remove step" (destructive quiet), "Close" (quiet, closes the editor; not "Done", which the run bar already uses for leaving edit mode).

One helper builds the new action list for `cue_set_actions` so that every action the editor does not own
survives an edit, in its place (unit tested: a step with a `host` and a `note` action keeps both through a
scene change, a titles change and a time change).

### 4.5 Remove asks first

"Remove step" opens a confirmation (Apple `confirmationDialog`, web the page's confirm dialog):

- Title: `Remove "%@"?` (existing string)
- Message: "The step leaves the rundown. Its scene, titles and clips stay in the project."
- Buttons: "Remove" (destructive), "Cancel".

After it, Undo is on.

## 5. Running

```
+--------------------------------------------------+
| ‹ Previous            [ ▶ Next: Interview ]  Edit |   quiet        primary        quiet
| Next puts the step on air.                        |   helper
|                                                   |
| [thumb] 1  Opening        Title card              |
| [thumb] 2  Welcome        Host · Shows …     Now  |   live-soft fill, live-text 1 px line, red dot
| [thumb] 3  Interview      Side by side …     Next |   1 px ok line, green dot
| [thumb] 4  Clip           Plays Product video     |
| [thumb] 5  Goodbye        …                       |
+--------------------------------------------------+
```

- **The primary button is "Next: name of the next step"** with a play glyph. It is the panel's one primary.
  Before the show starts step 1 is Next and nothing is Now. Long names truncate in the middle of the
  button; the accessibility label is always whole.
- **Previous** is quiet, with a chevron. It runs the step before Now again (what the engine does). Disabled
  (quiet, 45%) before the second step. Its accessibility label is "Previous: %@".
- **"Next puts the step on air."** stays under the bar in run mode. That is the whole relation to Take: a
  step does not wait in Preview and Take is not needed. Take and the scene strip keep working as before
  and do not move the rundown.
- **Colours are the stage's**: Now is red (`liveText` dot, `liveSoft` fill), Next is green (`ok`). Each also
  carries its word, so nothing depends on colour.
- **Tap a row to make it next.** The row turns green and the button's name changes; nothing changes on air
  (`cue_arm`). Tapping the row that is already Next does nothing. To run any step: tap it, then Next.
- **A step that goes on by itself** shows "Goes on after N s" in its row; when it is Now the engine runs
  Next after that time (a row made next by hand is what runs).
- **The end.** After the last step there is no primary. In its place: the text "End of the rundown" and a
  secondary button "Back to the start", which makes step 1 next and changes nothing on air. Previous
  still works.
- Keys are the engine's map (Enter for Next and Backspace for Previous unless changed). The web button
  shows the bound key as it does today.
- The stage chip on the web reads "Next: name" (was "Next cue: name"), and "End of the rundown" at the end.

## 6. Layouts

- **Phone (panel as a sheet).** One column. Run bar: Previous at the left, Edit at the right, the Next
  button on its own row under them at full width (the tier's phone-sheet rule), 44 pt high touch target.
  Rows are at least 56 pt high. In edit mode the row is: handle 28, thumbnail 48, text, up 32, down 32.
  The editor's tile and chip rows scroll sideways; nothing opens over the sheet except the remove
  confirmation.
- **iPad and Mac (floating panel, about 360 wide).** The same card. The run bar is one row: Previous, Next
  (hugs its content, never wider than the space between its neighbours, name truncates), Edit. Pointer:
  hover on a row shows the surface-2 fill; tooltips on Previous ("Run the step before again"), on a row
  ("Make this step next") and on the handle ("Drag to reorder").
- **Web (Windows, Linux, any browser).** The card keeps its 900 px width. Run bar in one row with the key
  hint in the button. Rows as above with a 64 x 36 thumbnail; the editor opens under the row as a two
  column grid above 700 px and one column below. Styles go in the rundown's own block; no inline styles.
- The Follow speech row (section 8) sits under the rundown card on Apple in all three layouts.

## 7. Accessibility

- A row is one element: label "Step 2, Welcome", value "Now" or "Next" plus the full summary sentence,
  hint "Makes this step next" (run mode) or "Opens this step" (edit mode). Custom actions in edit mode:
  Move up, Move down, Duplicate, Remove (Remove still asks).
- The Next button's label is "Next: Interview"; Previous is "Previous: Opening". At the end the status
  text is read as a status, not a disabled button.
- The example in the empty state is one hidden-from-focus picture with the label "Example rundown:
  Opening title, Welcome, Interview, Clip." so a screen reader hears it once as an example.
- Web: the list is `role="list"`; the Now row has `aria-current="step"`; arming a row announces
  "Interview is next" through the page's live region; the editor is a labelled group; chip rows are radio
  groups with arrow-key movement; drag has the up and down buttons as its keyboard equal.
- Dynamic Type and long languages: the run bar wraps to two rows before any label truncates below its
  first word; rows grow in height.
- Nothing is only colour, nothing is yellow, gold or amber. The "does nothing yet" note is info blue.

## 8. Follow speech

It is a slides feature. It stays reachable from the same place on every platform, so nobody loses it, but
the Rundown panel is now about the rundown.

**Apple (iPhone, iPad, Mac).** `followSpeech` keeps its name and its place in `panelBody` (no change to
`StudioShell.swift`); only the card's own body changes:

- **No words loaded:** one closed row under the rundown card: a waveform glyph, "Follow speech", the helper
  "Moves your slides as you speak. Add the words of your slides to use it.", and a quiet "Set up". No
  switch, no "Off", no slide position, no sensitivity slider.
- **"Set up" open, still no words:** only what to do first: the speech-engine install block when no engine
  is installed, the Sung words / Spoken words choice, the text box, "Load these slides" and the existing
  helper. Nothing that looks like it is running.
- **Words loaded:** the card as it is today (switch, state, slide position, line, sureness, Back one, Next
  slide, Undo, Sensitivity), with "Words to follow" as the closed group at the bottom for replacing them.

**Web.** The "Follow speech" tab stays where it is, inside the Rundown section. With no words loaded its
left card shows the explanation and "Add the words of your slides first." and the right card is the
loader; the switch, the status pill, "Where I think we are", Back one / Next slide and the Sensitivity
card are not drawn until words are loaded. As a phone remote with no words: "Load the words on the
computer first."

**Exactly what moved:** nothing moved to another panel or file owner. On Apple the card moved from always
open to closed-by-default while it cannot work. The view becomes its own struct (`FollowSpeechCard`) in
the new file, so moving it into the Slides panel later is a one-line change for whoever owns that panel.
That move is recommended once the Slides panel work has landed; it is not done here.

## 9. The one engine change

`crates/studio-core` (and the web fake engine), needed for "tap a row to make it next" and "Back to the
start". Nothing else is missing.

- `Runner::arm(index: Option<usize>)`: remembers which cue `go` runs next. `next()` returns the armed cue
  when there is one, otherwise the cue after the cursor. Running any cue clears it. `current()` is
  unchanged, so Now stays on the step that really ran. A timed advance runs the armed cue. `set_rundown`
  keeps the armed cue by id through edits and drops it when that cue is removed.
- Press `cue_arm {index | id}` (and `cue_arm null` to clear), allowed to a phone remote, not recorded for
  rundown undo (it is a place in the show, not an edit).
- The `go` control is enabled whenever `next()` is some cue, so at the end, after "Back to the start"
  (`cue_arm {index: 0}`), Next works again.
- Control labels: "Next cue" becomes "Next step", "Previous cue" becomes "Previous step".
- Tests: unit tests beside the runner (armed cue runs next and is cleared; armed survives a reorder by id;
  removed armed cue falls back; a timer runs the armed cue; arming at the end re-enables `go`) and one in
  `crates/studio-integration/tests/rundown_edit.rs` through the protocol (the state's `next` flag follows
  `cue_arm`; the program does not change until `go`). `design/STUDIO-PROTOCOL.md` gets the press.

## 10. Strings

New fragment files: `apple/Localization/fragments/kit-studio-rundown.json` and
`crates/snapeye-app/ui/studio/i18n/fragments/studio-rundown.json`, nine languages each.

New (both platforms unless marked):

- "Plan your show as steps."
- "Each step sets the scene, titles and clips at once, so during the show you press one button: Next."
- "Example" · "Opening title" · "Title card" · "Host camera, name on screen" · "Side by side" ·
  "Product video"
- "Example rundown: Opening title, Welcome, Interview, Clip."
- "Add the first step" · "Saves what is on the stage now as step 1." · "Nothing is on the stage yet, so
  the step starts empty."
- "Start from an example" · "Product demo" · "Class" · "Opening" · "Demo" · "Lesson" · "Exercise" ·
  "Questions" · "Goodbye" · "Clip"
- "The steps start empty. Open each one and choose what it shows."
- "Next: %@" · "Previous" · "Previous: %@" · "Next puts the step on air." · "Now" · "End of the rundown" ·
  "Back to the start" · "Step %lld" · "Step %lld, %@" · "%@ is next"
- "Makes this step next" · "Make this step next" · "Opens this step" · "Run the step before again" ·
  "Drag to reorder"
- "Add what is on the stage now" · "Add an empty step" · "Undo" (reused where it exists)
- "Layout: %@" · "Shows %@" · "Hides titles" · "Plays %@" · "Pauses %@" · "Stops %@" · "Restarts %@" ·
  "Shows the brand mark" · "Hides the brand mark" · "Goes on after %lld s" · "Standby card" ·
  "Back from standby" · "Starts recording" · "Stops recording" · "Moves the slides" · "Sends a command" ·
  "Does nothing yet. Choose what it shows."
- Editor: "Name" · "Scene" · "Layout" · "Titles" · "Set the titles" · "Titles that are on show. The rest
  hide." · "Titles stay as they are." · "Clip" · "No clip" · "Brand mark" · "Show" · "Hide" ·
  "Go on by itself" · "Seconds" · "Next runs by itself after this long." · "Also does" · "Duplicate" ·
  "%@ copy" · "Remove step"
- "The step leaves the rundown. Its scene, titles and clips stay in the project."
- Follow speech: "Moves your slides as you speak. Add the words of your slides to use it." · "Set up" ·
  "Add the words of your slides first." (web) · "Load the words on the computer first." (web remote)
- Web remote: "Build the rundown on the computer, then run it from here."

Reused as they are: "Rundown", "Edit", "Done", "Close", "Next", "No change", "Play", "Pause", "Stop", "Restart",
"Move up", "Move down", "Remove", "Cancel", `Remove "%@"?`, "Interview", "Welcome", "Follow speech",
"Words to follow", "Load these slides", and every other Follow speech string.

No longer used by this lane (the merge with `--drop` removes them where nothing else uses them): "Cues",
"No cues yet. Press Edit to add the steps of your show.", "Next cue", "Previous cue", "Run this cue now",
"Remove cue", "New cue name", "Add cue from the next scene", "Pick a scene first", "Cue", "No clip action",
"No slides loaded." (Apple), web "A cue is one step of your show. Next cue runs the next one. Red is the
cue you are on, green is the next.", "Next cue: …", "Run", "Remove cue N", "Cue N name / scene / layout /
media / clip / brand mark".

Still saying "cue" to a person, owned by others (please change to the words in section 0):

- `StudioProjects.swift` help sheet: key labels "Next cue" / "Previous cue" (to "Next step" / "Previous
  step") and the help entry titled "Cues" (to "Rundown", body per section 0).
- `studio.js` how-to: the "Cues" entry and the shortcut table rows "Next cue" / "Previous cue".
- `keys.js` `NICE` map ("Next cue", "Previous cue"): this lane changes it, as it is the rundown's own key
  names; said here so the help text and the key list agree.

All examples are neutral shows (an interview, a product demo, a class). No other company's product is
named, and no Apple string names another platform.

## 11. Identifiers

Apple, kept: `studio-cues-edit` (Edit / Done), `studio-cue-<id>` (the row), `studio-cue-up-<id>`,
`studio-cue-down-<id>`, `studio-cue-remove-<id>` (now the editor's "Remove step"), `studio-cue-go` (Next),
`studio-cue-back` (Previous), `studio-cue-add` (now "Add what is on the stage now"), and every
`studio-follow-*`.

Apple, changed: `studio-cues-none` becomes `studio-rundown-empty`; `studio-cue-name` becomes
`studio-step-name` (in the editor); `studio-cue-clip-<index>` becomes `studio-step-clip-<clip id>` and
`studio-step-clip-op-<op>`.

Apple, new: `studio-rundown-example`, `studio-rundown-add-first`, `studio-rundown-examples`,
`studio-rundown-example-interview` / `-demo` / `-class`, `studio-rundown-takes` (the six words),
`studio-rundown-end`, `studio-rundown-restart`, `studio-rundown-undo`, `studio-cue-what-<id>` (the summary
line), `studio-cue-state-<id>` (Now / Next), `studio-cue-handle-<id>`, `studio-cue-add-empty`,
`studio-step-editor`, `studio-step-scene-<id>` / `-none`, `studio-step-layout-<id>` / `-none`,
`studio-step-titles-set`, `studio-step-title-<id>`, `studio-step-mark`, `studio-step-auto`,
`studio-step-auto-seconds`, `studio-step-duplicate`, `studio-step-done`, `studio-follow-setup`.

Web, kept: `rd-go`, `rd-back`, `rd-edit`, `cue-add`, `cue-go` (stage chip), `cue-card`, `rundown-empty`,
`rundown-help` (now the six words), `data-cue`, `data-cuemove`, `data-cuelayout`, `data-cuemedia`,
`data-cuemediaclip`, `data-cuebug`, `data-cuename`, and every `follow-*`.

Web, changed: `cue-run-<i>` is gone (a row arms; `data-cuearm="<i>"`); `data-cuescene` moves from a select
on the row to the editor's tiles (`data-cuescene="<i>"` on the group, `data-scene` on each tile).

Web, new: `rd-add-first`, `rd-examples`, `rd-example-interview` / `-demo` / `-class`, `rd-end`,
`rd-restart`, `rd-undo`, `cue-what-<i>`, `cue-state-<i>`, `cue-add-empty`, `step-editor`, `step-titles-set`,
`step-title-<id>`, `step-auto`, `step-auto-seconds`, `step-duplicate`, `step-remove`, `step-done`,
`follow-setup`.

## 12. Files

- New `apple/SnapEyeKit/Sources/SnapEyeKit/StudioRundown.swift`: `RundownCard`, `StepRow`, `StepEditor`,
  `StepSummary`, `RundownCapture`, `RundownExamples`, `FollowSpeechCard`. `StudioView.swift` keeps
  `var cues` and `var followSpeech` as one-line call sites and loses their bodies, the clip menu and the
  state they held. `StudioShell.swift` is not touched.
- `StudioModel.swift`: `armCue`, `duplicateCue`, `setCueActions` beside the existing cue helpers.
- `StudioDemo.swift`: the three sample steps gain actions so the offline sample shows real summaries.
- New `crates/snapeye-app/ui/studio/rundown.js` (`rundownView`, `captureStage`, `stepSummary`,
  `rundownExamples`); `views.js` keeps `views.rundown = rundownView` and the stage chip wording;
  `follow.js` for section 8; `protocol.js` and `fake-engine.js` for `cue_arm`, duplicate and the time;
  `keys.js` names; a marked rundown block of styles.
- Engine: section 9.
- `CHANGELOG.md`: one line at the top of Unreleased.

## 13. Tests (CI only)

Rust: section 9.

Kit unit tests (new `StudioRundownTests.swift`):

- `StepSummary` for every row of the table in 4.2, and the empty step.
- `RundownCapture` for every row of the table in 4.1, the naming rule and the blank stage.
- The action-list helper keeps actions the editor does not own.
- `RundownExamples`: three examples, five named steps each, no actions; none of the names or the strings
  of section 10 contains a word from `design/forbidden-words.txt`.
- Every new string exists in all nine languages (the existing localisation check).

iOS UI tests (new `apple/iOS/UITests/StudioRundownUITests.swift`; the target takes every file in
`UITests`):

1. Empty rundown: `studio-rundown-empty` holds both explanation lines; `studio-rundown-add-first` and
   `studio-rundown-examples` exist and are enabled; `studio-cue-go`, `studio-cue-back` and
   `studio-cues-edit` do not exist; no button in the panel is disabled.
2. "Add the first step" adds one row whose summary names the scene that is on the program; Next reads
   "Next: " plus that name.
3. With three steps: Next's label names step 1; pressing it marks step 1 Now and step 2 Next, the program
   scene becomes step 1's scene, and the label names step 2. Tapping step 3 marks it Next and leaves the
   program alone; Next then runs step 3. After the last step `studio-cue-go` is gone,
   `studio-rundown-end` shows, and "Back to the start" brings back "Next: " plus step 1's name.
4. Remove asks first: "Remove step" shows the confirmation; Cancel keeps the row; Remove takes it away;
   Undo brings it back.
5. Reorder: Move down on the first row swaps the first two (read from the rows' order).
6. Examples: choosing Interview adds five rows with the five names, each saying it does nothing yet, and
   opens the first editor; choosing a scene tile there changes that row's summary.
7. Editor: turning "Go on by itself" on adds "Goes on after 10 s" to the row; Duplicate adds a row named
   with " copy".
8. Follow speech with no words: `studio-follow-setup` exists; `studio-follow-arm`,
   `studio-follow-sensitivity` and `studio-follow-state` do not; after "Set up", `studio-follow-load`
   exists and the switch still does not.
9. `testStudioHasTheRundownEditorAndTheBrandMarkCard` follows the new panel: it adds a step first, then
   checks Edit and Done as it does now.

Web (`web-tests/studio`, fake engine): the same nine checks with the web ids, plus: the stage chip reads
"Next: name"; a row click sends `cue_arm` and never `cue:`; the remove dialog is the page's confirm; the
remote page shows the run-only line; the existing layout, clip and brand-mark cue checks find their
controls in the step editor; the check that read the old help line now reads the six words and the Now /
Next words on the rows; the i18n guards pass.

## 14. Screenshot gallery

1. iPhone: empty rundown (explanation, example, "Add the first step", "Start from an example").
2. iPhone: the three examples open.
3. iPhone: running, step 2 Now, step 3 Next, "Next: Interview".
4. iPhone: a row tapped to be next (button name changed, program unchanged).
5. iPhone: end of the rundown with "Back to the start".
6. iPhone: edit mode with one step's editor open.
7. iPhone: an example's empty steps ("Does nothing yet").
8. iPhone: the remove confirmation.
9. iPhone: Follow speech closed row under the rundown, no words.
10. iPhone: Follow speech "Set up" open, no words.
11. iPad: floating panel, running.
12. Mac: floating panel, edit mode with the editor open.
13. Web: empty rundown.
14. Web: running, with the stage chip "Next: name" in view.
15. Web: edit mode with the editor open.
16. Web: Follow speech tab with no words.

## 15. Not in this pass

- A countdown on the Now row for a step that goes on by itself (the state does not carry the time left).
- Editing `slides`, `host`, `record` and `standby` actions in the step editor.
- Moving Follow speech into the Slides panel (section 8).
- Scrolling the list to the Now row by itself on Apple (the panel's scroll view is owned elsewhere).
- Saved rundowns (the web "Saved" tab) are unchanged.

## 16. As built on Apple (amendments after the critique)

This document supersedes row C27 of `design/STUDIO-POLISH.md`. Where a section above differs from this list, this list is what was built.

- **Empty state (3):** compact. Two lines of why, "Add the first step" (primary, never disabled), "Saves what is on air now as step 1.", then a quiet "Start from an example" and one line that is exactly the list Interview makes ("Example: Opening › Welcome › Interview › Clip › Goodbye"; no "Clip" when the project has no clip). A UI test holds the card to 244 pt and the primary to 174 pt from its top on a phone, and checks the primary can be pressed without scrolling. The strings say "on air", never "the stage"; there is no "nothing on stage" branch (the engine always has a scene on air).
- **Examples:** steps are sent empty and named, as one edit (`cue_add_many`, one Undo), then edit mode opens with the first step's editor. An older engine without the batch gets them one by one.
- **Empty steps (4.2):** a row says "Does nothing yet. Choose what it shows." in the info colour; while running that line is a quiet button that opens the step's editor, and the line under Next reads "This step is empty. Choose what it shows." instead of "Next puts the step on air.".
- **Editor (4.4):** a change to the scene keeps its transition and place; the titles switch owns only the library's titles; an older fixed title, "hide titles", music, a command and a note are listed under "Also does" and kept through every edit. A project with no titles or no clips says where to add one ("Add a title in Titles…", "Add a video in Media…"). "Go on by itself" is not offered on the last step, and the last step's row does not promise it. A layout says "Changes this scene's layout until it is changed again.".
- **Remote:** a phone may not send a `host` action back, so for a step that has one the editor shows "This step sends a command, so the rest of it is edited on the computer." and offers only the name, layout, clip, brand mark and Remove.
- **Remove (4.5):** sent from one place, the confirmation's own button. Removing the step that is Now adds "Nothing changes on air.".
- **Running (5):** "Next: <name>" is the only primary. Previous is not drawn until a step before Now exists; on iPad and Mac it reads "Previous: <name>". Under Preview first the line reads "Next puts the step on air. It does not wait for Take.". When the step that is on goes on by itself the line counts "Next in N s" (`next_in_us`). Now is red only while the program scene is still the step's scene; after a scene taken by hand the word stays with a hollow grey dot. The bar scrolls with the card. On a phone, running shows Now, Next and the two steps after, then "All N steps".
- **Row tap:** sends `cue_arm` and nothing else. It is offered only when the engine's `rundown_run` item says `arm: true`; an older engine's rows are not buttons. `cue:<id>` is never sent by the panel.
- **Edit mode on a phone (4.3):** no drag handle and no thumbnail; 44 pt arrows. A move that cannot be made is not drawn. Drag to reorder exists on iPad and Mac.
- **Engine (9):** more than the one change planned. `cue_arm`, `cue_add_many`, the `rundown_run` item (`arm`, `add_many`, `armed`, `next_in_us`), `cue_layout` / `cue_media` / `cue_bug` now undoable, undo and redo keep the place by the current step's id, and `cue_set_actions` restarts the time when it changes it on the step that is on. `cue_arm` and `cue_add_many` are in the remote policy (the batch is refused with a `host` action). See `design/STUDIO-PROTOCOL.md`.
- **Identifiers (11):** `studio-cue-what-<id>` and `studio-cue-state-<id>` were not built. The row `studio-cue-<id>` is one element: label "Step N, name", value "Now" or "Next" and then the sentence of what it does. Added: `studio-rundown-example` (the line), `studio-rundown-takes` (the line under Next), `studio-rundown-end`, `studio-rundown-restart`, `studio-rundown-all`, `studio-cue-fill-<id>`, `studio-step-*` for the editor, `studio-follow-closed`, `studio-follow-setup`, `studio-follow-setup-done`.
- **The starter project:** a new project is not empty: the engine starts it with three steps (Welcome, Message, Closing; `starter_project` in `crates/studio-host`), so the first thing a person sees is the filled panel, and the empty state only after removing them. Left as it is here; whether a new project should start empty (and "Message" as a step name) is the owner's call. UI tests of the empty panel launch with `-SNAPEYE_EMPTY_RUNDOWN`.
- **Tests (13):** `StudioRundownTests.swift` (kit) and `StudioRundownUITests.swift` (iOS, seven tests, both devices). The gallery is `rundown-gallery-mac`, `rundown-gallery-iPhone` and `rundown-gallery-iPad` from the Apple workflow.
- **For the help team:** the help sheet's entry is still called "Cues" (a UI test asserts it); renaming it to "Rundown" with the words of section 0 is theirs.
- **Not done here (15):** the web page's panel; drag to reorder is untested; the Follow speech card's own state words are unchanged.

## Review round 2 (supersedes the lines above where they differ)

- **Empty panel (3):** "Plan your show as steps." then the payoff: "Set up the scene, titles and clips for each part of your show once. Then run the whole show with one button, Next." Then "Add the first step" (primary), its helper line, and "Or start from an example" with Interview, Product demo and Class as quiet buttons that are always in view (no collapsed row, no example line). The empty card is no longer held to 244 pt; the primary stays near the top (200 pt on a phone).
- **Empty steps (4.2):** one test says a step does nothing (`StepSummary.doesNothing`, `doesNothing` on the web): no action the row can describe. A row says "Empty. Nothing happens yet." in the quiet colour (never the info blue, which is not part of the dark and teal language). The one line under Next, "This step is empty. Choose what it shows.", is the one place that offers to fill it (teal, a button). Next is the quiet style while the step it runs is empty. A seek or volume change reads "Adjusts <clip>"; a step that shows a title and hides the others also says "Hides the other titles".
- **Rows (4.2):** a step named exactly like its scene says "Puts this scene on air" instead of the name twice.
- **Editing (7):** the run bar's button reads "Finish editing" while editing; the open step closes with "Close"; "Done" is not used. The choices of the editor wrap onto more lines (none is cut off at the edge). "Go on by itself" says what off means ("Off: the show waits until you press Next."). Remove asks with the step's name in typographic quotes.
- **Follow speech (8):** no choice between kinds of words; the words are loaded as speech. The box says what goes in it. The typed words are kept in the model, so closing the panel keeps them.
