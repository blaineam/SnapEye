# Studio panels: behaviour and copy for the native apps

For the SwiftUI Kit views (iPhone, iPad, Mac). The web/desktop Studio page is the reference: the
same engine presses, the same words. Every string below is exact English; the translations of each
live in `crates/snapeye-app/ui/studio/i18n/fragments/` (keys are the English text), so reuse them
instead of translating again. Wire details are in `design/STUDIO-PROTOCOL.md`; here is only what a
panel shows and presses. A press is `{"op":"press","id":ID,"arg":ARG}`; an option is
`{"op":"set_option","id":ID,"value":V}`. After every press the answer carries the new state; redraw
from it (no local copy of what the engine owns).

Rules that hold everywhere: no yellow, gold or amber; no words from `design/forbidden-words.txt`; a thing that can be added can be removed; a destructive press asks
first; the engine's refusal text is shown as it is, in a banner.

## 1. First run

Shown once, as a modal, when the `projects` state item has `available: true` and `first_run: true`.
It cannot be dismissed without a choice.

- Title: `Welcome to SnapEye Studio`
- Body: `Start with a ready-made sample project to look around, or begin with a blank studio of your own. You can load the samples later or remove them at any time, and the ? button explains how Studio works.`
- Button (primary): `Load the sample project`. Loads the app's sample pack (the app's own loader; on the desktop it is `studio_demo load`), then `project_first_run {done:true}`.
- Button: `Start a blank studio`. Removes the samples (`studio_demo clear` on desktop: it presses `overlay_delete`, `cue_remove`, `channel_remove`, `media_remove`, `layout_delete` and `source_remove` for every id that starts with `demo-`), then `project_first_run {done:true}`.

### The help ("?") panel, "How Studio works"

Four entries, exact:

- `On air and next`: `The big picture is on air: it is what viewers, the recording and the stream get. A red outline marks what is on air. A green outline marks the shot picked next; it is not on air yet.`
- `Take and Cut`: `Take brings the green shot on air with the transition you chose. Cut does it at once, with no transition.`
- `Cues`: `A cue is one step of your show, such as "Welcome" or "Interview". It can change the shot, show a title or start a clip. Press Space, or Go in the Rundown, to run the next cue. Red marks the cue you are on, green the next one.`
- `Record and Go live`: `Record saves the show to a file on this computer. Go live sends it to the streaming service you set up. Stream + Record does both. Choose at the top. Nothing leaves this computer until you press one.`

Tooltips / accessibility hints:
- Take button hint: `Bring the shot picked next on air, with the transition you chose`
- Cut button hint: `Bring it on air at once, with no transition`
- Rundown footnote under the cue list: `A cue is one step of your show. Go runs the next one. Red is the cue you are on, green is the next.`

Colours: red (`--rec`) is on air: the program picture's border, the scene tile that is on program, the current cue. Green (`--ok`) is picked next: the preview picture's border and the next cue.

## 2. Projects

State item `{"kind":"projects","available":bool,"list":[{id,name,saved_at}],"current":[id,name]|null,"launch":"last"|"blank"|<id>,"has_last":bool,"first_run":bool}`. Hide the panel when `available` is false and show `Projects can't be saved on this computer.`

Panel "Projects" (Settings group):

- Card `This project`: when `current` is set, `Open project:` + the name (not translated); otherwise `This studio has not been saved as a project yet.` Then `Saving keeps the scenes, sources, titles, audio and outputs.`
  - Text field, placeholder `Name of the project` (a11y label `Project name`), prefilled with the current name.
  - Button (primary) `Save project` → `project_save {name}` (name omitted when the field is empty: it saves under the open project's name).
- Card `Saved projects`: empty text `Nothing saved yet.` Each row: an editable name field (a11y `Project name`) and the saved date; committing the field with a changed, non-empty name → `project_rename {id,name}`; buttons `Open` → `project_open {id}`, `Delete` → `project_delete {id}` (ask first). Below the list: `New blank project` → `project_new`.
- Card `When Studio starts`: a picker (a11y `Project that opens when Studio starts`) with `The one I had open last` (`last`), `A blank studio` (`blank`) and every saved project; choosing → `project_launch {id}`.

`project_open` and `project_new` are refused while recording or streaming (the answer is `ok:false`, show its `error`). "Last session" is saved by the engine by itself; a client never writes it.

## 3. Delete

Everything a person can add can be removed. A confirm sheet first, with the item's name in bold, a red button and `Cancel`.

- Scene: swipe or long-press (right-click on Mac) on a scene tile, and `Delete scene` in the Scenes panel. Sheet: title `Delete this scene?`, name, note when it is on air `It is on air. Studio puts another scene on air first.` or when picked next `It is picked next. Studio picks another scene first.`, button `Delete scene`. Sequence when it is on program: `preview:<other>`, `cut`, `preview:<other>`, then `source_remove {id}`. When it is only the preview: `preview:<other>` then `source_remove {id}`. With no other visible scene, do not delete; show `Add another scene first: the stage can't be left empty.`
- Title (design): `design_delete {id}`. Overlay (banner, ticker, countdown, image, social, comment): `overlay_delete {id}`. Both take it off air and drop cue actions that named it.
- Cue: `cue_remove {id}`. Media clip: `media_remove {id}`. Audio channel: `channel_remove {id}`. Layout: `layout_delete {id}`. Stream destination: `stream_dest_remove {id}`.
- Saved rundown `rundown_delete {name}`, show `show_delete {id}`, look `preset_delete {id}` (panel "Saved" under Rundown: sections `Saved rundowns`, `Shows`, `Looks`; empty texts `No rundowns saved yet.`, `No shows yet.`, `No looks saved yet.`; save fields `Save the rundown as`, `New show called`, `Save the scenes and rundown as` with a `Save` button; row buttons `Load` / `Open` / `Apply` and `Delete`; `In use` pill on the active one).
- "Clear samples": removes every `demo-` id as in section 1.

## 4. Picture (turn, mirror, crop)

Group Effects, view `Picture`. State: one `source_orient` item per source with a picture `{id,name,turn_deg,mirror,crop:{left,top,right,bottom}}` (crop as fractions of the source's own picture, before turning). Empty: `There is no video source to adjust yet.`

- Title `Picture` with a source picker (a11y `Source`).
- Help: `Turn, mirror or crop this source. It applies wherever the source is used and is saved with the project.`
- `Rotate left` → `source_orient {source, turn_by:-90}`; `Rotate right` → `{turn_by:90}`; `Mirror` (a toggle, pressed when mirrored) → `{mirror:"toggle"}`.
- Slider `Angle` (a11y `Angle in degrees`), -180 to 180, shows `<n>°`; release → `{turn_deg: ((v % 360) + 360) % 360}`.
- Crop: four number fields in percent, 0 to 90: `Crop left (%)`, `Crop top (%)`, `Crop right (%)`, `Crop bottom (%)` (a11y `Crop left in percent` etc.); committing → `{crop:{left:v/100}}` (only the side changed). The engine refuses a crop leaving under 10% and says so.
- `Reset` → `{reset:true}`.
- Preview card `Preview`: a test card with an `F` and `Top` label drawn with the same turn, mirror and crop, and `Showing <w> by <h> percent of the picture, turned <n>°` plus `, mirrored`. (A native client can draw the live source picture here instead.)

## 5. Overlays (banner, ticker, countdown, image, social)

Group Titles, view `Overlays`. State: `overlay` items whose `overlay_kind` is not `design`, plus the presets from the `titles` gallery entries with `source:"overlay_preset"`.

- Add row: picker `Add an overlay` (preset names) and a button `Add` → `overlay_add {preset, id: "<preset>-<n>"}` with n the first free number. Empty: `No overlays yet. Add a ticker, a countdown or a banner below.`
- Each overlay card: name field `Name` → `overlay_edit {id,name}`; a `Show on air` / `Take off air` button → `overlay_show {id}` / `overlay_hide {id}`; `Delete` → `overlay_delete {id}`; a pill `On air` or `Off`.
- Banner: `Text` → `overlay_edit {id, fields:{text}}`. Countdown: `Label` → `fields:{label}`. Social: its fields by name.
- Ticker: `Items, one per line` (a text area) and `Speed` (slider 2–40) and `Direction` (`Right to left` = `left`, `Left to right` = `right`) → `overlay_edit {id, ticker:{items, speed_pct, direction}}` (always send all three).
- Countdown: `Time (minutes:seconds)` (accepts `2:30`, `90`, `1:02:03`) and `Take it down at zero` → `overlay_edit {id, countdown:{duration_ms, hide_at_zero}}`; `Words at zero` (placeholder `We are live`) → `countdown:{zero_text}` (empty sends null); `Wait for Start when it goes up` → `countdown:{manual_start}`. Clock row: the time left as `MM:SS`, a status (`Running`, `Paused`, `At zero`, `Stopped`), buttons `Start` `Pause` `Reset` `Restart` → `countdown_start|pause|reset|restart {id}`. Footnote: `Starts counting when you show it, unless it waits for Start. Hide it to reset.`
- Image: `Choose a picture` → `overlay_edit {id, image: <path>}`.
- Look (banner, ticker, countdown, lower third, social, comment): `Text colour`, `Background colour` (colour wells) → `overlay_edit {id, text_color|bg_color:"#rrggbb"}`; `Text size` slider 0.5–2 → `{text_scale}`; `Original look` → `{text_color:null,bg_color:null,text_scale:null}`.
- Placement: `Position` picker (anchors) → `{anchor}`; `Size` slider 5–100 → `{size_pct}`.

## 6. Titles (designer) and presets

Group Titles, view `Titles`. The gallery is the `design_preset` items (20 shipped, groups lower_third, strap, headline, bug, card, quote). Each carries `thumbnail`, a ready request `{op:"design_preview", preset, width:320, moment:"hold"}`: send it as it is and show the returned picture on the card; the picture is the live preview before adding.

- Pick a preset → `design_add {preset, id:"title-<n>", name}` (n the first free). Then tweak: `design_edit` (anchor, size, hold, animations, fields), `design_layer_edit {id, layer, patch}`.
- Parts list: the layers, top first; `Bring forward`, `Send back` (`design_layer_move {id, layer, to}`), `Remove part` (`design_layer_delete`). Add buttons come from the `design_layer_kind` items (`Add text`, `Add box`, `Add circle`, `Add line`, `Add picture`...): press `design_layer_add {id:<title id>, layer: add.layer}` (the engine numbers the layer; select the new one).
- Shape part: `Shape` (Box, Circle, Oval, Line) → patch `{shape}`; `Fill` (`One colour` / `Two colours`), `Colour`, `Second colour`, `Rounded corners`.
- Text part: `Words come from` (`Typed here` or a field), `Words`, `Font`, `Bold`, `Italic`, `Capitals`, `Text size`, `Text colour`, `Alignment`.
- Picture part: `Choose a picture`, `Picture fit` (`Show all of it`, `Fill the space`).
- Every part: `Opacity`.
- Entrance and exit: `Movement` (the `design_anim` item's anims), `Speed curve` (its easings), `Length in milliseconds`, `Play` → `design_edit {id, anim_in|anim_out:{kind,duration_ms,easing,stagger_ms}}`.
- On/off air: `design_show {id}` / `design_hide {id}`; delete `design_delete {id}`.

## 7. Slides

A rail button `Slides`, present only when the `presentation` item has `enabled: true` (turned on in Setup). Panel title `Slides`.

- Not enabled: `Presentations are off. Turn them on in Setup.` No slides: `No slides yet. Import a deck in Media, then control it here.`
- Top line: `<n> / <total>` of the slide on screen (`presentation.live.item`/`slide` in the flat playlist), or `Nothing on screen yet`.
- Two pictures: `On screen` (the live slide) and `Next`.
- Buttons: `Back` → `pres_step -1`, `Next` (primary, large) → `pres_step 1`. When there is no slide on screen yet Next goes to the first and Back to the last.
- `Clear text` → `pres_clear "text"`, `Black` (toggle) → `pres_clear "black"`, `Clear all` → `pres_clear "all"`. The quick trigger buttons of the presentation (`triggers`, each with `label`) → `pres_trigger <id>`.
- The program picture stays visible while the panel is open.

## 8. Mixer labels and listening

- Each channel row: the `input_name` (small, not translated) unless `source` is `sample`, which shows `Sample sound`; `Input missing` when `device_state` is `missing`; `No input chosen` when `unassigned`. A sample channel still offers the input picker (`Input`); choosing a device presses `channel_input {id, device, channels:[1]}` and the sample sound stops.
- `Listen` (was Solo) → `solo:<id>`; disabled with hint `Listening needs a monitor output` when its control is `disabled`; hint otherwise `Hear only this channel in the monitor. The program does not change.`
- `Listen to program` checkbox → `set_option monitor_program`.
- `Headphone output` picker (`monitor_output` choices, `""` shown as `Default output`) → `set_option monitor_output`. Where the app plays the monitor itself (Mac, iOS) it sends `output_devices {devices:[{id,name,default?}]}` first so the list is filled.
- Meters read `peak_db` of each channel and the master bus.

## 9. Layout rules (checked by `chrome-no-overlap` in the web tests)

Top bar, picture, rail, panel and the control bar never overlap, and nothing leaves the window, at 390, 768, 900 and 1400 points wide. At 761 points and wider an open panel sits beside the picture; narrower it is a bottom sheet above the rail. Keep every switcher (Slides / Studio) clear of the system tab bar and the home indicator: lay out inside the safe area.
