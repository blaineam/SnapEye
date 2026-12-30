# Studio protocol

How a client (the browser page, the Windows or Linux app, the iPhone and Android apps, a phone
remote) shows and drives Studio's engine. It is the state/press interface of `ARCHITECTURE.md`
(Clients), with Studio's controls, plus the file formats the engine reads and writes.

The logic lives in the pure crates `studio-core`, `studio-auto` and `studio-audio`
(`cargo check` for WebAssembly, iOS and Android in CI). Nothing here depends on the transport:
the same JSON goes over a function call (native shells through UniFFI, the browser through
WebAssembly) or over HTTP (the phone remote).

## The clock

The engine never reads the time. Every call that can change something takes `now`, microseconds
on the **show clock** (zero when the show or recording starts), supplied by the host. Tests replay
exact timelines; native and web hosts feed their own monotonic clock. Microphone levels are
stamped with the *live* clock, which runs ahead of the program clock by the program delay (so the
auto-director sees the next few seconds).

## State

`state()` returns a `StateView`, the shape `docs/app/engine.js` already uses:

```json
{
  "title": "Sunday service",
  "status": "Program: WIDE",
  "live": false,
  "controls": [
    {"id": "preview:wide", "label": "WIDE", "active": false, "primary": false, "disabled": false},
    {"id": "take", "label": "Take", "active": false, "primary": true, "disabled": true}
  ],
  "options": [
    {"id": "transition", "label": "Transition", "type": "select", "value": "fade",
     "choices": [["cut", "Cut"], ["fade", "Fade"]]},
    {"id": "duration_ms", "label": "Transition length (ms)", "type": "range", "value": 500, "min": 0, "max": 3000}
  ],
  "items": [
    {"kind": "scene", "id": "wide", "name": "Wide", "program": true, "preview": false},
    {"kind": "cue", "id": "c1", "name": "Open", "current": true, "next": false}
  ],
  "preview": {"program": "wide", "preview": null}
}
```

- `controls`: buttons. `active` is a lit toggle, `primary` the main action, `disabled` is shown
  greyed. Pressing a disabled control is allowed and refused or ignored by the engine.
- `options`: settings. `type` is `toggle`, `select` (with `choices` as `[value, label]`), `range`
  (with `min` and `max`) or `note`.
- `items`: lists to show, each with a `kind`. Studio uses `scene`, `cue`, `channel` and `bus`.
  Mixer items carry `peak_db`, `hold_db` and `mute` for the meters.
- `preview`: free-form. Studio puts `program` and `preview` scene ids here, plus `auto` and
  `voice` when the automatic parts are attached. Media (the picture itself) travels separately
  over WebRTC, SRT or NDI.

## Requests and replies

One request, one reply, as JSON:

| Request | Meaning |
|---|---|
| `{"op": "state"}` | read the state |
| `{"op": "press", "id": "take", "arg": null}` | press a control; `arg` is optional |
| `{"op": "set_option", "id": "duration_ms", "value": 800}` | change an option |

Reply: `{"ok": true, "state": {…}}` or `{"ok": false, "error": "plain words"}`. Errors are for a
person to read. In Rust this is `studio_core::ui::dispatch(&mut surface, now, &request)`.

A refusal that a UI should say in its own words also carries `"code"`: `unknown_scene`,
`unknown_layout`, `unknown_source`, `layout_no_slots`, `layout_nothing_to_show`, `bad_slots`,
`media_support_missing`. Map the code; `error` is English for logs. For `media_support_missing` the
`error` names what to install, so show it beside the translated sentence.

The phone remote serves `GET /api/state` and `POST /api/press {"id"}` for the computer's own
capture buttons, and `POST /api/studio` for these requests.

### What a paired phone may call

One list, `studio_core::remote_policy`, asked by every phone door (Windows and Linux in
`snapeye-remote`; the Mac through its `snapeye_remote_*` server). The Studio page on the computer
is not asked. Without the remote's token nothing is answered; guests never get the token.

- A phone **runs the show and edits its words**: switching, cues and rundowns, titles and overlays,
  mixer levels, clean-up, slides, captions, cameras already set up, guests already invited,
  comments, starting and stopping the recording and the stream (choosing among saved destinations).
- It does **not set up the computer**: files and folders (by argument name, and any text that is a
  path), exports, opening or saving projects by file, plug-ins, sources, microphones, cameras and
  network devices, stream destinations, keys, backup and NDI, chat accounts, key maps, the virtual
  camera, presentation outputs, downloads, invitations, and cues with a `host` action.
- Anything not listed is refused, so a new press stays on the computer until someone adds it.
- A refusal is `{"ok": false, "error": …, "code": "computer_only"}` (HTTP 422).
- Replies to a phone carry no invitation codes and no folders on the computer (a path becomes the
  file's name).

### Pairing and transport

TLS 1.3 only; there is no plaintext remote. The computer's code is
`snapeye://pair?v=2&h=<address>…&p=<port>&k=<pin>&c=<code>`: `k` is base64url(SHA-256(the server
key's SubjectPublicKeyInfo)), and a client accepts no other key. `c` works once, for two minutes.

1. `POST /pair {"code","name"}` gives `{"ticket","number"}` (401 wrong or expired, 409 another phone
   is waiting, 429 slow down). The computer asks "Allow this phone?" and shows the same number.
2. `GET /pair/<ticket>` gives `{"status":"pending"|"denied"}` or, once,
   `{"status":"allowed","device","secret","computer"}`.
3. Every other request carries `Authorization: SnapEye <device>.<secret>`: `GET /api/state`,
   `POST /api/press {"id"}`, `POST /api/studio`, `DELETE /api/device` (the phone forgets itself).
   Without it every path answers the same empty 401.

## Control ids

Studio (`studio_core::Studio`):

| Id | Does |
|---|---|
| `preview:<scene>` | put a scene on preview |
| `take` | transition preview to program with the current transition (preview gets the old program) |
| `cut` | hard cut preview to program |
| `go`, `back` | next and previous cue of the rundown |
| `cue:<id>` | jump to a cue |
| `record` | start or stop a recording (starts a fresh edit list) |
| `standby` | cut to the standby scene, or return from it |
| `title:<template>` | show a title; `arg` is an object of field values |
| `title_off` | animate titles out |
| `layout:<layout>` | switch the program scene to a layout (a built-in preset id such as `pip-br`, `gallery-4`, `side-by-side`, or one saved in the project), with the current layout motion. `arg` (optional): `{"scene"?: id, "slots"?: {slot: source}}`. With `slots` the layout and the sources for its positions apply in one press. Without them, positions the scene has not filled are filled from the scene's own layers (bottom first), then the project's other sources in the order they were added, each once; positions past the sources stay empty. Refused only when the project has no source (`code` `layout_nothing_to_show`) |

Options: `transition` (`cut`, `fade`, `dip`, `slide`, `wipe`) and `duration_ms`; `layout_ms` (0 to 3000, how long tiles take to move) and `layout_easing` (`linear`, `ease_in_out`, `ease_out`).

Automatic parts (`studio_auto::AutoStudio`, adds to the above): `auto` (director on or off),
`auto_resume` (hand control back to the director now), `auto_layout` (arm or disarm automatic layouts; refused until rules are set up) and `auto_layout_resume` (end a hold after a manual layout change), `voice_cancel` (stop a pending spoken
standby or resume). Option `pace` (0 calm to 100 lively). A manual cut holds the director off
for the override time; pressing `auto_resume` ends that early.

Clean-up (`studio_clean::surface::CleanRig`, merged like the mixer; `arg` is an object whose `id` is a mixer channel id or `master`): `cleanup_feature` (`{id, feature, on?}`, toggles when `on` is missing; features are `tone`, `level`, `noise`, `hum`, `gate`, `deess`, `room`, `feedback`, `ducking`, `masking`, and on the master `limiter` and `loudness`), `cleanup_strength` (`{id, feature, value}`, 0 to 1), `cleanup_bypass` (`{id, on?}`, the A/B switch), `cleanup_learn` (`{id}`, a Learn pass), `cleanup_freeze` (`{id, on?}`, hold what was learned), `cleanup_loudness` (`{id: "master", preset, lufs?, truePeak?}` with `preset` one of `broadcast`, `web`, `web_loud` (also accepted as `webloud`), `podcast`, `custom`). State: one `cleanup` item per feed with `source`, `bypass`, `frozen`, `learn` (`idle`, `learning`, `learned`), `features` (`on`, `strength`, and `working`, a 0 to 1 meter that is read live) and, on the master, `loudness` (`preset`, `lufs`, `truePeak`). It offers no options.

Mixer (`studio_audio::Mixer`): `mute:<channel>`, `solo:<channel>` (a listen: see "Listening" below; it never changes the program), `mutebus:<bus>`; options
`gain:<channel>` (dB), `pan:<channel>` (-100 to 100), `busgain:<bus>` (dB).

Cameras (`studio_camera::surface::CameraRig`, merged like the mixer; `arg` is an object that
carries the camera `id`): `cam_set` (`{control, value | auto}`), `cam_ptz` (`{dir, speed?}` with
`dir` one of up, down, left, right, the four diagonals or home, or `{zoom: -1..1}`), `cam_ptz_stop`,
`cam_preset` (`{action: save | recall | delete, name | preset}`), `match_reference` (`{id}`),
`match_run`, `match_auto` (the one-click match), `match_lock` (`{on}`), `match_clear`. State items have kind `camera` and `match`
(shape in `design/STUDIO-UI.md`). Scene-to-shot lists belong in the project's `extensions`.

Following the scenes: `Studio::take_scene_changes()` returns, once, every scene that went to the
program or the preview since the last call (`SceneChange {at, scene, target, origin}`; the program
swap a take does to the preview is not reported). The host calls it after each tick or press and
tells whatever follows scenes, for example `CameraRig::recall_scene(scene)` for a program change.

Machine-checked list of every press and option id (verb before the first colon; `<x>` stands for a
name). CI refuses a part that offers an id missing here or one listed here that no part understands,
so add new ids to this block when you add them to a surface:

```ids
preview:<scene>
take
cut
go
back
cue:<id>
record
standby
title:<template>
title_off
layout:<layout>
layout_ms
layout_easing
layout_save
source_add
source_remove
media_import
media_remove
media_clip_add
media_play
media_pause
media_stop
media_restart
media_seek
media_set_volume
media_toggle
media_toggle:<id>
clip_health
bug_set
bug_enable
bug_clear
cue_bug
live
output_format_set
output_format_clear
thumbnails_watch
thumbnails_unwatch
overlay_add
overlay_edit
overlay_delete
overlay_show
overlay_hide
overlay_toggle:<id>
guest_add
guest_admit
guest_preview
guest_take
guest_mute
guest_rename
guest_remove
comment_add
comment_pin
comment_hide
comment_ban
comment_show
comment_clear
show_add
show_edit
show_delete
show_duplicate
show_open
wall_clock
preset_save
preset_apply
preset_delete
pause
pause_set
pause_card_set
builtin_scene_add
visualizer_set
preflight_inputs
cue_add
cue_add_many
cue_arm
cue_remove
cue_move
cue_rename
cue_set_actions
rundown_new
rundown_save
rundown_load
rundown_delete
rundown_undo
rundown_redo
media_scene
media_set
cue_media
layout_delete
layout_assign
layout_clear
cue_layout
transition
duration_ms
auto
auto_resume
auto_layout
auto_layout_resume
voice_cancel
pace
mute:<channel>
solo:<channel>
mutebus:<bus>
gain:<channel>
pan:<channel>
busgain:<bus>
channel_add
channel_remove
channel_rename
channel_input
input_devices
input_state
plugin_add
plugin_remove
plugin_bypass
monitor:<channel>
monitor_program
cam_set
cam_ptz
cam_ptz_stop
cam_preset
match_reference
match_run
match_auto
match_lock
match_clear
cleanup_feature
cleanup_strength
cleanup_bypass
cleanup_learn
cleanup_freeze
cleanup_loudness
```

## Output formats and thumbnails

- **Formats.** Each output (`stream`, `recording`, `vcam`, `ndi`, `srt`, `preview`) can have a shape
  of its own cut from the program, saved in the project (`output_formats`) and in presets.
  `output_format_set {output, preset?, crop?, follow_speed?}`: `preset` is `wide` (1920x1080),
  `vertical` (1080x1920), `square` (1080x1080), `portrait` (1080x1350) (also `16:9`, `9:16`, `1:1`,
  `4:5`) or `{w, h}` (16 to 7680 each way); `crop` is `"center"`, `"follow_program"` (the topmost
  visible layer of the scene on air), `{"mode":"manual","rect":{x,y,w,h}}` (canvas units inside 0 to 1:
  the window of the output's shape that fits in it) or `{"mode":"follow_source","id"}` (where that
  source is in the scene on air; a removed source turns it back to centre); `follow_speed` 0.01 to 1
  (1 jumps, 0.1 glides). Only what is given changes on an output that already has a format.
  `output_format_clear {output}` goes back to the canvas's own shape. State items `{"kind":
  "output_format", output, width, height, preset, crop, follow_speed}`; the compositor reads
  `Studio::output_format(OutputKind)`. The bug and the overlays are drawn after the cut, on the
  output's own canvas.
- **Thumbnails.** A shell asks for the pictures its source strip needs with `thumbnails_watch
  {client?, sources?, scenes?, max_w? (32 to 640, default 160), fps? (1 to 15, default 5)}`; each
  client has one request, renewed by pressing again about every 5 s (it lapses after 10 s, so a
  shell that goes away stops costing anything), and `thumbnails_unwatch {client?}` ends it. The
  union of the live requests is `Studio::thumbnail_request(now)` (source ids, scene ids, the
  largest `max_w`, the highest `fps`): the host gives it to the compositor each tick. The pictures
  do not travel in the state. When the host makes a new one it calls `Studio::note_thumbnail(id)`,
  and the state item `{"kind":"thumbnails", sources, scenes, max_w, fps, versions: {id: n}}` lets a
  shell see which changed: it then fetches just those through the host's picture channel (a
  `thumbnail` request returning a JPEG or PNG for an id), never a picture per tick in JSON.
  A scene's thumbnail is what it would put on the program: its layout's tiles (or plain layers) in
  drawing order with their rectangles, fit, crops, mirroring and borders, without titles or
  overlays. It is drawn on the processor from the shrunk source pictures, never on the program's
  GPU path, and is skipped while the show is behind.
- **Pictures over the web request.** `{"op":"thumbnail","id"}` answers a PNG data URI; add
  `"format":"jpeg"` (and optionally `"w"`) for a far smaller JPEG. `{"op":"picture","which":"program"|"preview","w"}`
  answers a JPEG no wider than `w`; asking never makes the computer's own view smaller.
- **Recording time.** The `recording` item carries `elapsed_us` while a recording runs (paused time
  left out); read it again with each poll rather than keeping a clock of your own.
- **How a picture fits a rectangle** (layers and layout tiles alike): never stretched. The layer's
  own crop and zoom are applied first. Cameras, phones, NDI, clips and images then **cover** the
  rectangle, with the overflow trimmed equally from both sides (anchored at the centre). Screens,
  windows, text, the pause card, the visualizer and the presentation layer are shown **whole**,
  centred, with the rest of the rectangle left as what is behind it. To move what survives a
  cover, use the tile's `crop` or `zoom` with `zoom_at`.

## Host extras (preview guides, pause card, audio-only, thumbnail pictures)

Wired by the host (`studio-host/src/extras.rs`), not the studio model:

- `guides_set {action_safe?, title_safe?, thirds?, center_cross?, aspects?: ["16:9"|"9:16"|"4:5"|"1:1"]}`
  turns the operator's preview guides on or off (every field absent means off). They are drawn only on the
  operator's preview (`frame_for(Preview)`), never on the stream, recording or any other output.
- State item `{"kind":"guides", action_safe, title_safe, thirds, center_cross, aspects:["9:16",...]}` shows the
  guides now on.
- The pause card's words, logo and countdown are the studio's (`pause_card_set`); the host gives them to the card source
  each tick. The card is the engine source `pause_card` and the audio-only picture (bars from the program mix) is the
  engine source `visualizer`; `builtin_scene_add {source}` makes the scenes that show them.
- Output formats (`output_format_set`) and thumbnails (`thumbnails_watch`) are the studio's presses; the host
  hands the formats to the compositor each tick (including `recording`: the program file is cut to that shape,
  the camera files are not) and makes the thumbnails the shells asked for. The shells fetch a thumbnail's
  pixels through the host's picture channel: `StudioState::thumbnail_frame(id)` and the C function
  `snapeye_studio_thumbnail(h, id, &w, &h, out, len)` (RGBA, top row first; the state item `thumbnails` has the
  version of each, so only changed ones are fetched).

## Overlay library, guests and comments

- **Overlays.** A library of lower thirds, banners, tickers, countdowns, social handles, images
  and viewer comments, drawn over the program on the outputs each names (like the bug) and saved
  with the project. `overlay_add {preset, id?, name?, fields?, image?, anchor?, margin_pct?,
  size_pct?, opacity?, anim_in?: {kind, duration_ms}, anim_out?, hold_ms?, outputs?, countdown?:
  {duration_ms?, until?, hide_at_zero?, zero_text?, manual_start?}, ticker?: {items, speed_pct,
  direction?: "left"|"right"}}` starts from a built-in
  preset (state items `{"kind":"overlay_preset", id, name, overlay_kind}`: `lower-third-classic`,
  `lower-third-minimal`, `banner-top`, `ticker-bottom`, `countdown-corner`, `countdown-centre`,
  `social-handle`, `image-corner`, `comment`); `overlay_edit {id, ...}` changes only what is given;
  `overlay_delete {id}` (also takes it down and drops cue actions that named it); `overlay_show
  {id, fields?}` puts it on air from its start (new `fields` are kept first); `overlay_hide {id?}`
  (all on air when left out); `overlay_toggle:<id>` for a key. Animations are `none`, `fade`,
  `slide_left`, `slide_right`, `slide_up`, `slide_down` or `zoom` (at most 5 s). `hold_ms` takes it
  down by itself that long after it is fully in. Fields by kind: lower third `title`, `subtitle`;
  banner `text`; countdown `label` (the time counts down from `duration_ms` after it is shown, or to
  `until`, seconds since 1970, with the wall clock; it holds at 00:00 or comes down with
  `hide_at_zero`; `zero_text` replaces 00:00 with words at zero; `manual_start` waits for Start when it
  goes up). The countdown's clock is the operator's: `countdown_start {id}` (carries on from where it
  stopped), `countdown_pause {id}`, `countdown_reset {id}` (full time, stopped) and `countdown_restart {id}`
  (full time, running); the overlay's state item has `countdown.state` (`auto`, `running`, `paused`) and
  `countdown_clock {running, paused, left_us, at_zero}` for the buttons and the time left. A ticker's
  `direction` is `left` (the default, as news scrolls) or `right`. Every overlay kind can be deleted with
  `overlay_delete {id}`; social `handle`, `platform`; comment `author`, `text`, `platform`; images use
  `image` (png, svg, webp or gif). The cue action is `{"type":"overlay","overlay":id,"on":bool}`.
  The compositor draws `Studio::overlay_layers(now, output)`: each `OverlayDraw` has `phase`
  (`In`, `Hold`, `Out`), `alpha`, the slide offset `dx`, `dy` and `scale`, `lines` (lower third
  `[title, subtitle]`, banner `[text]`, countdown `[label, "MM:SS"]`, social `[handle, platform]`,
  comment `[text, author]`), the ticker's text and how far it has scrolled (in widths), and
  `rect(canvas, content_px)` to place it (width as a percentage of the canvas, kept inside the
  safe area). State items `{"kind":"overlay", id, name, overlay_kind, preset, fields, image, anchor,
  margin_pct, size_pct, opacity, anim_in, anim_out, hold_ms, outputs, countdown, ticker, on,
  alpha, lines}`. The edit list keeps `overlay_events` (set, show, hide, clear; ripple delete
  carries the state; `EditList::overlay_draws_at(t, safe_area)` gives a re-render the overlays on the recording output at program time `t`, in the animation phase they were in, bottom first), the EDL gets `* OVERLAY <id> UP|DOWN` comments and FCPXML markers.
- **Which stage a title or overlay belongs to.** Every overlay (and so every designed title) has an
  optional `scene`: the scene (stage) it belongs to. It is drawn only while that scene is on air, on
  every output (stream, recording, virtual camera, network, preview) and in a re-render from the edit
  list; one with no `scene` is shown on every stage. `overlay_add` and `design_add` give a new one the
  scene on air (none, hence every stage, when nothing is on air yet); `{"global": true}` makes it
  every stage's, `{"scene": "<id>"}` names a stage, `{"scene": null}` or `{"global": true}` frees it,
  and `{"global": false}` on one that has a stage keeps it, on one that has none gives it the scene on
  air. The same keys are taken by `overlay_edit` and `design_edit`. State items gain `scene` (id or
  null), `global` (bool) and `on_stage` (whether it is on the picture's stage now); an old engine sends
  none of them and a client reads that as every stage. Files and edit lists written before this have
  no `scene` and read as every stage, so nothing that showed before is gone. Being on air is the
  overlay's own state and stays when its stage goes away: it is back, with its animation clock as it
  stood, when the stage returns (a hold that ran out meanwhile has taken it down). A transition
  between two stages fades an overlay that belongs to the outgoing one out and one that belongs to the
  incoming one in over the transition's length (whatever its style; a cut is instant); an overlay on
  every stage does not move. `scene_duplicate {id, name?}` copies a scene with its layers, layout and
  its own overlays (copied under new ids; the ones on every stage are not copied); `scene_delete {id}`
  removes a scene that is not on air, in preview, in transition or the standby return together with
  its own overlays (and cue actions that named them); removing a source's scene does the same.
  Both are the computer's own presses (a paired phone is refused). `StageView` (`studio-core/src/overlay.rs`)
  holds the rule; `EditList::stage_at(t)` is the same view for a re-render.
- **Designed titles.** One place to make a title: a stack of layers (text, shapes, pictures) in a
  box, with named fields a design reuses by typing new words, and an entrance and an exit animation.
  A designed title is an overlay of kind `design`: it is saved with the project, switched per output
  (`outputs`), shown and hidden with the overlay's animation, cued with the overlay cue action
  (`{"type":"overlay","overlay":id,"on":bool}`), and recorded in the edit list, so a re-render draws
  it as it was. Code: `studio-core/src/design.rs` (model and animation maths), `design_presets.rs`
  (the shipped designs), `design_press.rs` (the presses); drawn by `studio-video/src/designrender.rs`.
  - **The model** (state item `overlay` with `overlay_kind: "design"` carries it as `design`):
    `{fields: [{id, label, default}], aspect (box height over width), anim_in, anim_out, layers: [...]}`.
    The box is `size_pct` of the canvas wide at `anchor` (`top_left`, `top_right`, `bottom_left`,
    `bottom_right`, `top_center`, `bottom_center`, `center`) with `margin_pct` and the safe area, as for
    every overlay. Every layer is `{id, type, rect: {x, y, w, h}, opacity, step, ...}` with `rect` in
    fractions of the box and `step` the stagger group (0 comes first on the way in, last on the way out).
    `type: "text"`: `field` (or literal `text`), `family`, `bold`, `italic`, `size` (a fraction of the
    box height), `color`, `align` (`left`, `center`, `right`), `letter_spacing` (em), `line_height`,
    `uppercase`, `shadow {dx, dy, blur, color}`, `outline {width, color}`, `fit` (`none`, `shrink`).
    `type: "shape"`: `shape` (`rect` the default, `circle` the biggest round one in the layer's box,
    `ellipse` an oval filling it, `line` a thin bar with round ends along the longer side), `fill`
    (`{kind:"solid", color}` or `{kind:"gradient", angle, stops:[[0..1, color]]}`),
    `radius` (rects only; 0.5 is a pill), `border {width, color}`. `type: "image"`: `path` (a file, or `{field}` to
    take it from a field), `fit` (`contain`, `cover`), `radius`. Colours are `#rgb`, `#rrggbb` or
    `#rrggbbaa`. Animations are `{kind, duration_us, easing, stagger_us}` in state and
    `{kind, duration_ms, easing, stagger_ms}` in presses; kinds `cut`, `fade`, `slide_left`,
    `slide_right`, `slide_up`, `slide_down` (the edge it comes from), `wipe_left`, `wipe_right`,
    `wipe_up`, `wipe_down`, `scale`, `rise`, `drop` (a short move with a fade), `zoom_out` (starts
    large), `pop` (grows from nothing; with `back` it overshoots), `split_h` and `split_v` (open from
    the middle); easings `linear`, `ease_in`, `ease_out`, `ease_in_out`, `back`
    (listed by the `design_anim` state item). Slides travel the box's own size again, so a bar then its
    text can follow one another. Total time in is the duration plus one stagger per step after the first.
  - **State items.** `{"kind":"design_preset", id, name, group (lower_third, strap, headline, bug,
    card, quote, or own), own, place: {anchor, margin_pct, size_pct, aspect}, fields}` for every shipped
  - **Free placement.** A title's box sits at its `anchor` unless it has `x` and `y` (left and top of
    the box, 0 to 1 of the frame). Send both with `design_edit` or `overlay_edit`; `"x": null`, or
    sending an `anchor`, goes back to the anchor. A free box is placed exactly (the safe area is a
    snap guide for it, not a fence) and only kept inside the frame. Program, preview and re-render
    use the same rule, and presets you save keep the place. A designed title's state item has
    `x`, `y` and `place_box {x, y, w, h, anchors: [{anchor, x, y}]}`: where the box is now on the
    program canvas and where each of the seven anchors would put it (the snap targets).
    and saved design; `{"kind":"design_safe_area", current, options:[{id, inset_pct}]}` (the margins in percent, so an editor snaps without constants); every `design_preset` item and its gallery entry carries `thumbnail`, a ready `design_preview` request (send it as is for the picture); `{"kind":"design_font", family, style, bold, weights: [400, 700], source:"bundled"}` (the real weights: regular, and bold where the family has a bold file; a text layer takes `bold`, and other weights wait for more font files) (eight open-licence
    families, listed in `studio-video/assets/fonts/README.md`; any other family name draws in Noto
    Sans, and any letter a family lacks comes from the next font that has it, including the platform's
    CJK font); `{"kind":"design_anim", anims: [{id, label}], easings: [{id, label}]}`; one
    `{"kind":"design_layer_kind", id, label, add: {press: "design_layer_add", layer}}` per kind a
    person can add to a design (`text`, `box`, `rounded-box`, `circle`, `line`, `image`): send
    `design_layer_add {id: <title>, layer: add.layer}`; the layer has no id and the engine numbers it
    (`circle-1`, `text-2`); and
    `{"kind":"titles", gallery: [...]}`, the one list of everything a person can put on screen.
  - **The gallery.** Each entry has `source` (`design_preset`, `design`, `overlay`, `overlay_preset`,
    `template`, `bug`), `type` (the group or kind), `id`, `name`, and the presses to use: presets have
    `add: {press, arg}` (own presets also `delete`); things already in the project have `show`, `hide`,
    `on` and `outputs` (program stream, recording, virtual camera, NDI, SRT, preview). Order: the shipped
    designs, the person's own, what is in the project, then the older overlay presets worth keeping
    (banner, ticker, countdown, comment, picture), HTML templates the person added, and the logo bug.
    The older lower thirds, the social handle and the two built-in HTML titles are replaced by designs
    in the gallery; projects that use them load and play as before.
  - **Presses** (all refuse in words and change nothing when something is wrong):
    `design_add {preset, id?, name?, fields?, anchor?, margin_pct?, size_pct?, opacity?, outputs?,
    hold_ms?}` (the preset is a shipped or saved design id), `design_edit {id, name?, fields?, anchor?,
    margin_pct?, size_pct?, opacity?, outputs?, hold_ms?, anim_in?, anim_out?, design?: {aspect?, fields?,
    layers?}}` (`design` is merged: objects key by key, lists and values replace),
    `design_layer_add {id, layer, at?}`, `design_layer_edit {id, layer, patch}` (merged into the layer; any
    property above, so a font, size or colour is one patch), `design_layer_delete {id, layer}`,
    `design_layer_move {id, layer, to}` (0 is the bottom), `design_apply_preset {id, preset, keep_place?}`
    (the words in fields both designs have are kept), `design_save_preset {id, name, preset?}` (the words
    typed become the defaults; the shipped ids cannot be overwritten), `design_delete_preset {preset}`,
    `design_delete {id}`, `design_show {id, fields?}` and `design_hide {id?}` (same as `overlay_show` and
    `overlay_hide`; hide with no id takes every overlay down). The `overlay_*` presses work on a designed
    title too.
  - **Live preview.** While the person edits, the editor asks for a picture of its draft on every
    change: the wire request `{"op":"design_preview", "overlay": <the draft overlay, as in the state item>
    | "preset": "<design id>", "fields"?: {...}, "width"?: 640, "moment"?: "in"|"hold"|"out", "at_ms"?,
    "bg"?: "#rrggbb" | "none", "safe_area"?: "off"|"action"|"title"}` answers `{"ok":true, "width", "height", "png": "data:image/png;base64,..."}` (16:9,
    over the `bg` colour, 43 47 58 by default; `bg` `none` (or any colour with alpha 0) returns straight RGBA with the title's own alpha to draw over anything; `safe_area` places it as the project's safe area will on air), and the C function
    `snapeye_studio_design_preview(request_json, &w, &h, out, len)` writes the RGBA. It needs no engine
    (it never starts it) and no saved title, so the draft can be unsaved.
    The op draws **any overlay kind**, not only designed titles: a lower third, a banner, a news
    ticker, a countdown, a picture, a social handle and a comment are drawn with the same placement,
    look and animation they have on air. The name of the op and of the C function is unchanged.
    `overlay` is accepted **as the state item, unchanged**: `overlay_kind` is read as the kind (the
    item's own `kind` is `"overlay"`), `anim_in` / `anim_out` `duration_ms` and `hold_ms` are read as
    the stored `duration_us` and `hold_us` (a `hold_ms` of 0 or null means none), the top-level
    `text_color`, `bg_color` and `text_scale` are read as the stored `style`, and
    `countdown.duration_ms` as `countdown.duration_us`. Each of these applies only when the stored
    name is absent, so a request already in the stored form (`kind`, `duration_us`, `hold_us`,
    `style`) draws exactly as before. Other members of the state item (`on`, `alpha`, `lines`,
    `countdown_clock`, `place_box`) are ignored, and nothing in the engine's state changes.
    `moment` `in` and `out` draw `at_ms` into the entrance or exit, which is how an editor scrubs an
    animation. In the `hold` moment a designed title ignores `at_ms`; any other kind is drawn `at_ms`
    after it has come fully in, so `at_ms` moves a news ticker along and runs a countdown down (the
    preview's countdown always counts from the moment it is shown, whatever the live clock is doing).
    Refusals are words: a picture overlay with no file answers `{"ok":false,"error":"choose a picture first"}`,
    and a draft that breaks one of the overlay's rules answers with the first rule it breaks.
- **Guests.** A guest is a remote person whose picture arrives as a source (the transport is the
  io worker's); its id is also the id of its source and its full-canvas scene, and the source name
  is the guest's name, which is what a layout tile's name label shows. `guest_add {name, id?,
  peer?}` (waits in the green room), `guest_admit {id, on?}` (`on: false` sends them back; refused
  while on air), `guest_preview {id}` (the green-room view, allowed before admitting), `guest_take
  {id}` (to the program; refused until admitted), `guest_mute {id, on?}`, `guest_rename {id,
  name}`, `guest_remove {id}` (refused while on air or in preview). The transport is told through
  host cues for target `guests`: `{"type":"admit"|"hold"|"mute"|"remove", id, on?}`. State items
  `{"kind":"guest", id, name, status: waiting|ready|live|muted, admitted, muted, live, preview,
  scene}`; `muted` wins over `live` in `status`, and `live` means the guest's source is on the
  program.
- **Comments.** The host pushes what the chat says: `comment_add {text, author?, platform?, at?,
  id?}` (text up to 1000 characters; the feed keeps the newest 500, pinned ones last to go).
  `comment_pin {id, on?}`, `comment_hide {id, on?}` (out of the list, off the screen, and a host
  cue for target `comments`: `{"type":"hide", id, platform}`), `comment_ban {id}` (hides it and
  sends `{"type":"ban", id, author, platform}`), `comment_show {id}` (puts it on screen as the
  `comment` overlay, replacing the one up, taken down after its hold), `comment_clear`. State items
  `{"kind":"comment", id, author, text, platform, at, pinned, hidden, on_screen}`, pinned first.

## Shows, presets, pausing and going live

All local to the project file; no accounts and no network.

- **Shows.** A planned show is `{id, title, description, starts_at (seconds since 1970, UTC),
  duration_min (1 to 1440), destinations[], thumbnail, preset, notes}`. `show_add {title, id?,
  ...fields}` (the id is made from the title and kept unique), `show_edit {id, ...fields}` (only
  what is given changes; `null` clears `starts_at`, `duration_min`, `thumbnail`, `preset`),
  `show_delete {id}`, `show_duplicate {id, title?}` (a copy with no date), `show_open {id}`
  (applies the show's preset, tells the host the show's destinations with a host cue
  `destinations` `{"type":"enable","only":[...]}`, and marks the show open). The host only **selects**
  them for the next Go Live: opening a show or applying a preset never starts a stream and never
  stops one that is running. `wall_clock {unix}`
  (or `Studio::set_wall_clock`) gives the engine the time so the state can say `upcoming`.
  State items `{"kind":"show", id, title, description, starts_at, duration_min, destinations,
  thumbnail, preset, notes, open, upcoming}` in time order (undated last). The calendar file is
  `Studio::shows_ics()`: one VEVENT per dated show (UTC times, escaped text, lines folded at 75
  octets). A bad value, a repeated id or an unknown preset is refused and changes nothing.
- **Presets.** `preset_save {name, id?, audio?, destinations?}` keeps the scenes, scene layouts,
  custom layouts, the bug, the rundown and the default transition, plus the audio state and the
  destinations the host hands over (opaque to the engine); the same id saves over. `preset_apply
  {id}` brings it back and gives the host the audio state (host cue `audio`
  `{"type":"restore","state":...}`) and destinations; refused (nothing changes) when a scene needs a
  source that is not here or the scene on air or in preview is not in the preset. `preset_delete
  {id}` also clears shows' links to it. State items `{"kind":"preset", id, name, scenes, cues,
  active}`. Sources are not in a preset: devices differ between machines.
- **Pause.** `pause {on?, scene?, recording?: "pause"|"continue"}` holds the program on a scene (the
  given one, else the project's `pause.scene`, else the standby scene; a scene that shows a clip
  plays it) without ending the show: the stream goes on, and the recording either stops advancing
  (nothing of the pause is in it, its length and edit list skip the pause) or goes on with the
  holding scene in it. Pressing again, or `on: false`, returns to the scene that was on. `pause_set
  {scene?: id|null, recording?}` is the project's default (saved). Key Ctrl+H. State item
  `{"kind":"pause", paused, scene, recording, recording_paused}` and the control `pause`.
- **Pause card.** When nothing is set to pause on and there is no `standby` scene, `pause` makes a
  `pause-card` scene over the engine's own `pause_card` picture (a `generated` source: `SourceKind::Generated
  {name}`), so pausing always shows something. `builtin_scene_add {source: "pause_card"|"visualizer"}` makes
  that scene (`pause-card`) or the audio-only one (`audio-only`, over the `visualizer` picture) on request, once.
  `pause_card_set {message?, logo?: path|null, countdown_s?: seconds from now|null}` sets what the card says
  (message up to 200 characters, logo png, svg, webp or jpg, countdown 0 to 86400 s; 0 or null clears it): the
  message and logo are saved in the project (`pause.card`), the countdown is of the running show. State item
  `{"kind":"pause_card", message, logo, countdown_to_us}`; the compositor reads `Studio::pause_card()`, which
  replaces the host's own `pause_card_set`.
- **Built-in scenes.** `Project::add_builtin_scenes()` (what a starter project calls) adds, once, the scene
  `pause-card` named "Paused" over `pause_card` and `audio-only` over `visualizer`; scene items carry
  `hidden: true` for these two until they are used (on air, in preview, named by a cue or by `pause.scene`), so a
  strip can leave them out. `visualizer_set {style: bars|wave}` is the audio-only picture's style (project
  `visualizer`; state item `{"kind":"visualizer", style}`; `Studio::visualizer_style()`).
- **Before going live.** The host gives the facts only it knows with `preflight_inputs {mode:
  "stream"|"record"|"both", destinations:[{id, name, enabled, key_present}], disk_free_bytes,
  record_kbps, expected_minutes?, audio_peak_db, sources_live:{source id: bool}, upload_kbps,
  stream_kbps}`; the state item `{"kind":"preflight", ready, known, checks:[{id, status:
  pass|warn|fail, title, detail}]}` then lists: `program` (something on air), `destinations` and `keys`
  (stream modes: one turned on, each with its key), `disk` (recording modes: free space against
  the bitrate for the show's length, fail below it, warn below twice it), `audio` (peak under
  -60 dB fails, under -40 dB warns), `cameras` (a camera, phone, NDI, screen or window source in a
  scene that is on air or in preview fails when it is not sending, warns when it is not on air or
  not checked), `network` (stream modes: upload under the stream's rate fails, under 1.5 times
  warns) and `project` (the project's own problems). Without facts it is not `known` and cannot be
  `ready`. `ready` is true when nothing fails; the details are plain sentences for the operator.

## Authoring the rundown

The rundown is the project's list of cues; each cue has an `id`, a `name`, a list of `actions` and
an optional `timer_us` (the show goes on to the next cue that long after it fires: wait and
follow). It is saved with the project. Cues are made and changed with these presses, each of which
checks what it is given and, when it refuses, changes nothing (and adds nothing to undo):

- `cue_add {name, actions?, timer_us?, id?, after?}`: `after` is a cue index or id (the end when
  left out); `id` is made up (`cue-1`, ...) when left out and may not repeat.
- `cue_add_many {cues: [{name, actions?, timer_us?, id?}], after?}`: all of them or none, in order,
  as one edit, so one `rundown_undo` takes them all away (an example rundown).
- `cue_remove {index|id}`, `cue_move {index|id, to}`, `cue_rename {index|id, name}`,
  `cue_set_actions {index|id, actions, timer_us?}` (`timer_us` absent keeps the timer, `null`
  takes it away). The place in the show stays on the cue that fired last, whatever moves. A time
  set or changed on the cue that fired last counts from that moment, not from when the cue fired.
- `cue_media`, `cue_layout` and `cue_bug` are rundown edits like the others: each can be undone.
- `cue_arm {index|id}` chooses the cue `go` fires next and fires nothing (the program does not
  change); `cue_arm` with `null` or no argument, or naming the cue that is next anyway, goes back to
  the plain order. Firing any cue (`go`, `back`, `cue:<id>`, a timer) forgets the choice; a timer
  fires the chosen cue; at the end of the rundown a chosen cue makes `go` work again. It is a place
  in the show, not an edit: nothing is added to undo, and the choice is kept (by id) through edits,
  undo and redo, which also keep the place in the show on the cue that fired last.
- `rundown_new {name?}` (an empty rundown), `rundown_save {name}`, `rundown_load {name}` (refused if
  a cue names a scene, title, layout, clip or mark that is gone), `rundown_delete {name}`: named
  rundowns are kept in the project (`rundowns`, with `rundown_name` the one in use); loading starts
  the show from its top. `rundown_undo` and `rundown_redo` step through up to 50 rundown edits
  (a refused press adds none; a new edit drops what could be redone).
- State: each cue item has `index`, `timer_us`, `actions` (the JSON below), `media` and `bug` (the
  cue's clip and bug action, when it has one); a saved rundown is `{"kind":"rundown", name, cues,
  active}`. One item `{"kind":"rundown_run", "arm": true, "add_many": true, "armed": cue id | null,
  "next_in_us": number | null}` says this engine takes `cue_arm` and `cue_add_many` (an older engine
  sends no such item: a client then offers neither, and never falls back to `cue:<id>`, which would
  put the cue on air), which cue was chosen by hand, and how long until a timed cue moves the show
  on by itself. The `go` and `back` controls are labelled "Next step" and "Previous step".

An action is an object with a `type`: `scene {scene, transition?}`, `title {template, values?}`,
`hide_title`, `layout {scene?, layout, motion?}`, `media {clip, command}`, `bug {mark?, on}`,
`standby`, `resume`, `record {on}`, `slides {action}` (the slides engine's own command), `host
{target, action}` (a command for something outside the engine: `camera` (a preset), `audio` (a
mixer snapshot or fader), `stream` or `ndi` (start and stop), whatever the host listens for; it
takes them with `Studio::take_host_cues`), and `note {text}`. A scene, title, layout, clip or mark
named in an action must exist.

## The bug

A bug is a corner brand mark drawn over the program: not a scene, so it stays when scenes change.
It belongs to the project (saved with it, so a project opens as it was left). Up to two marks (a
logo and a "LIVE" tag), each with its own settings. The compositor draws what
`Studio::bug_layers(now, output)` returns for each output (`Stream`, `Recording`, `VirtualCamera`,
`Ndi`, `Srt`, `Preview`) over that output's program, in order, and places each with
`BugDraw::rect(canvas_px, image_px)` (canvas units 0 to 1, the picture keeps its shape) at the
alpha given.

- **Mark.** `{id, image, anchor, margin_pct, size_pct, opacity, fade_in_us, fade_out_us,
  only_while_live, outputs, enabled}`. `image` is a path to a PNG, SVG or WebP with transparency
  (a media pool id is resolved to its file). `anchor` is `top_left`, `top_right`, `bottom_left`,
  `bottom_right`, `top_center` or `bottom_center`. `margin_pct` (0 to 20) and `size_pct` (1 to 50,
  the picture's width) are percentages of the canvas width. `opacity` 0 to 1; fades up to 5 s.
  `outputs` has a true or false for each of `stream`, `recording`, `virtual_camera`, `ndi`, `srt`,
  `preview` (all true by default), so the mark can be on the stream and off the recording, or the
  other way round, or on the preview only. `only_while_live` waits for `Studio::set_live(true)`
  (the host's streaming state). Project-level `safe_area` is `off`, `action` (3.5% in from every
  edge) or `title` (5%), added to the margin.
- **Presses.** `bug_set {mark?, image?, anchor?, margin_pct?, size_pct?, opacity?, fade_in_ms?,
  fade_out_ms?, only_while_live?, outputs?: {stream?, ...}, enabled?, safe_area?}` adds a mark
  (id `bug` when `mark` is left out and none exists; a new one needs `image` and starts down) or
  changes the named one (only what is given); a third mark, a bad picture type or a setting out of
  range is refused and changes nothing. `bug_enable {mark?, on?}` puts a mark (every mark when
  left out) up or down with its fade; without `on` it toggles (down if any is up). A fade that is
  interrupted turns round from where it was. `bug_clear {mark?}` takes a mark (or all) away,
  with the cue actions that named it. The key is Ctrl+B (`bug_enable`).
- **Cue.** `{"type":"bug","mark":id?,"on":true|false}`; the press `cue_bug {index, on: true|false|null, mark?}` sets cue `index`'s one bug action (`null` takes it away) and the cue's state item carries `bug: {mark, on}`; the press `live {on?}` sets or toggles the live state for a host with no stream of its own (the state's `bug_settings.live` shows it); a cue naming an unknown mark is a project
  problem.
- **State.** One item per mark: `{"kind":"bug", id, image, anchor, margin_pct, size_pct, opacity,
  fade_in_ms, fade_out_ms, only_while_live, outputs, enabled, alpha, visible}`, and
  `{"kind":"bug_settings", safe_area, live}` once there is anything to show. The control
  `bug_enable` is offered (disabled until a mark exists).
- **Recording.** The bug is a program overlay, so the recording has it only if the mark's
  `recording` output is on. The edit list keeps every change as `bug_events` (`set` with the whole
  mark, `enable`, `disable`, `clear`; each recording opens with a `set` per mark) so a re-render
  draws the marks as they were on the recording output; `EditList::bug_at(t)` gives the marks at a
  time. Ripple delete carries the state where the range ends. The EDL gets `* BUG <mark> UP|DOWN`
  comments and FCPXML markers; the picture itself is not an editor's clip.

## Media clips

A clip plays a video file with its sound. The engine owns the pool, the clip clock and the rules;
the video engine decodes the picture (`Studio::clip_view`: file path, state, position, length,
black) and the audio engine mixes the sound (`Studio::clip_audio`: one mixer input per clip, named
with the clip's id, with position, playing and volume). Positions inside the engine are
microseconds into the file; the state also carries milliseconds for the window.

- **Import.** `media_import {path, id?, name?, duration_us, size_bytes?, has_audio?, width?,
  height?, thumbnail?, clip?}`: the host probes the file first (the engine cannot decode). The id
  is the file name made safe when absent. It puts the file in the pool (`project.media`) and, unless
  `clip: false`, makes a clip of the same id with the default rules and no scene. Refused: no path,
  a length of zero, the same id or path twice. `media_scene id` makes a full-canvas scene over the
  clip (once; asking again is fine).
- **Remove.** `media_remove {id}` (the file's id, or the id of a clip that plays it) takes the file
  out of the project with everything that plays it: every clip of the file, the scenes made only of
  those clips, the steps' actions that took them or played them, and the clip's place in other
  scenes (a layer among others, a layout slot), which is left empty; a clip that went to a removed
  scene when it ended now holds. The engine closes nothing on disk: the host lets the decoders go
  (`ClipHost::close_gone`, before the press returns) and the app deletes only its own copy. Refused,
  with nothing changed, while a scene that shows the file is on air, moving on or off the program,
  or picked as the next scene, while one of its clips plays or is preparing, or while a recording
  runs and the file has a clip (the recording keeps a file for each source and an edit list that
  names them). Each `clip` item says so beforehand: `media` (the file's id) and `remove_blocked`
  (`media_on_air`, `media_in_preview`, `media_playing`, `media_recorded`, or null), so an app can
  put the reason in the person's words instead of asking.
- **Clips.** A source of kind `media`: `{"type":"media","path","loop","start_at_us","end_at_us",
  "volume" (0 to 1.5),"audio","on_end","play_on_take"}` (older `looped` still reads). `on_end` is
  `hold`, `black`, `previous`, `next_cue` (also `next`) or `scene:<id>`. `media_clip_add {id, media,
  name?, loop?, start_at_us?, end_at_us?, volume?, audio?, on_end?, play_on_take?, scene?,
  scene_name?}` makes a second clip of a pool file (a range, a different rule set), with a scene
  unless `scene: false`; `source_add` takes the same kind. `media_set {id|clip, loop?, volume?,
  playOnTake?|play_on_take?, onEnd?|on_end?}` changes the rules of a clip (a playing one keeps its place). A clip with
  no known length (file not in the pool, no `end_at_us`) cannot play.
- **Play on take.** Taking a scene that shows a clip (a visible layer or a layout slot) starts the
  clip from its start. The scene leaving the program stops it (after the fade, for a fade).
  `play_on_take: false` leaves it to a press or cue.
- **Presses**, each taking `{"clip": id}`, `{"id": id}` or the bare id (left out: the clip on the
  program, else the only clip): `media_play` (from where it is, from the start when idle or
  ended), `media_pause` (refused when not playing), `media_stop` (back to the start, idle),
  `media_restart`, `media_toggle` and `media_toggle:<id>` (play or pause; what the keys use),
  `media_seek {position_us}` or `{ms}` (inside the clip's range, keeps playing or pauses),
  `media_set_volume {volume}` (0 to 1.5). `cue_media {index, op: play|pause|stop|restart|null,
  clip}` sets the media action of cue `index` (null takes it away). The cue action is `{"type":
  "media","clip":id,"command":{"type":"play|pause|stop|restart|seek|volume", ...}}`; a cue state item
  carries `media: {op, clip}` when it has one.
- **State.** One item per clip: `{"kind":"clip", id, name, path, durationMs, hasVideo, hasAudio,
  width, height, thumb, sceneId (null until it has a scene), state: idle|playing|paused|ended,
  positionMs, loop, volume, playOnTake, onEnd, error (null), position_us, duration_us, black}`. A
  file imported with `clip: false` shows as `{"kind":"media_item", id, name, path, duration_us,
  size_bytes, has_audio, width, height, thumbnail, in_use}`. Position is as of the last tick or
  press the engine saw; extrapolate while `playing`.
- **Decoder health.** The host tells the engine how a clip's picture is doing each tick
  (`Studio::set_clip_health(now, clip, Preparing|Ready|Failed(reason))`, or the press `clip_health
  {clip, state: preparing|ready|failed, reason?}`); a clip with no report is taken as ready. A clip
  asked to play while `preparing` waits in state `preparing` (its clock and sound do not run, so it
  never plays at wall speed with a frozen picture) and starts when it turns `ready`, which is when
  its play is recorded. A playing clip that turns `preparing` holds its place until ready. A clip
  that turns `failed` goes to state `error` with the reason in words in the item's `error`, a clip
  event `Failed`, and does what its `on_end` says (hold, black, back to the previous scene, to a
  scene, or the next cue); playing, seeking or restarting it is refused with the reason, stop does
  nothing, and `ready` makes it idle and playable again.
- **The end.** A clip that does not loop reaches the end of its range once: state `ended`, a clip
  event `Ended` stamped when it got there (`Studio::take_clip_events`, also started, paused,
  stopped, sought), then `on_end`: `hold` keeps the last frame, `black` sets `black`, `previous`
  returns to the scene that was on air before the clip's scene was taken, `scene:<id>` goes to that
  scene (both only if the clip is still on air), `next_cue` advances the rundown, so a cue list
  chains bumper, clip, bumper. A looping clip never ends.
- **Recording.** The clip's scene cuts are shots credited to the clip's source id. Its plays,
  pauses, seeks, volume changes and ends are `media_events` in the edit list (program time; the
  position says where in the file), kept by ripple delete, written to the EDL as `* CLIP <id> ...`
  comments and to FCPXML as markers. `EditList::media_at(clip, t)` says where a clip was. The
  clip's sound is the audio engine's to record as an ordinary input.
- **Keys.** Ctrl+P `media_toggle`, Ctrl+Shift+P `media_restart`, Ctrl+. `media_stop`; a binding
  can name one clip with `media_toggle:<id>`.

## Sharing an engine between parts

A surface is not always the owner of what it drives. The video engine owns the `Studio` it
renders, the audio engine owns its `Mixer`, and the app keeps each behind a lock. So:

- `studio_auto::Autopilot` is the director, voice-activity detectors and spoken-command state
  without a studio; every call takes the `&mut Studio` to act on. `AutoStudio` is just a `Studio`
  plus an `Autopilot` for when one owner is enough.
- `studio_core::Projected` and `studio_auto::PilotSurface` turn "a part inside an engine behind an
  `Arc<Mutex<_>>`" into a `Surface` the control door can merge with the others.
- A lock that a failed plugin or thread poisoned reads as "The engine stopped" and refuses
  presses; it never panics the control door.

`crates/studio-integration` drives the real pieces together (director into the compositor,
protocol ids against this document, the audio engine's mixer) and fails if this document lists an
id that no part understands.

## Inputs and channels

`studio_audio_rt::inputs::InputsSurface` is the mixer's surface (it delegates the mixer's own
controls above) plus the editing of channels and which system input feeds each one. It is in every
host (`studio-host`, so the desktop apps and the C interface); the macOS, iOS, iPadOS and Android
apps reach it through `snapeye_studio_dispatch` like everything else. `arg` is an object.

**What the engine does and does not do.** The engine never opens a sound device here. The app
captures (Windows and Linux: the host's own capture; macOS and iOS: Core Audio / `AVAudioSession`;
Android: `AudioRecord`), takes the device channel or channels a channel is bound to, averages them
to mono at 48 kHz and feeds `snapeye_studio_feed_audio(handle, <channel id>, samples, count)`. The
protocol is the agreed description of *what to capture* and of *what is missing*.

Presses:

| Press | Arguments | Does |
|---|---|---|
| `input_devices` | `devices`: `[{id, name, channels, default?}]` | The app reports the system's inputs whenever the list changes (start, plug, unplug, route change). `id` is the app's stable id for the device. Replaces the list and clears every `input_state` override. |
| `channel_add` | `name`, `id?`, `channels?` 1 or 2, `input?` `{device, channels: [n]}`, `demo?` `"voice"` or `"music"` | Makes a mixer input with gain, pan, mute, solo, a clean-up and a plug-in chain. `channels: 2` makes a stereo pair: two linked mono channels `<id>` (pan -100, "Name L") and `<id>-r` (pan +100, "Name R"); `input.channels` then names the two device channels, left first. `demo` makes a channel the host feeds with a built-in sample (no device). `id` is 1 to 32 of `a-z 0-9 - _`; without one it is made from the name. At most 32 channels. |
| `channel_remove` | `id` | Removes the channel (and its pair), its clean-up and plug-ins. Only channels made here (and `mic1`, `mic2`); a guest's or a clip's channel belongs to its source. |
| `channel_rename` | `id`, `name` | 1 to 40 characters. A pair keeps its L and R. |
| `channel_input` | `id`, `device`, `channels: [n]` | Binds the channel to one or two channels of a device, counting from 1 (one: "mono from channel 3"; two: those summed to mono, or on a pair one for each side). `device: null` unbinds. Binding a real input to a sample (demo) channel takes it over: its sample sound stops and its meter follows the input. Refused when the device is known and has fewer channels. A device that is not listed (unplugged right now) is accepted: the channel reads `missing`. |
| `input_state` | `id`, `state`: `ok` or `missing` | For a platform that knows better than the list (a route change it can see): overrides one channel's `device_state` until the next `input_devices`. |
| `plugin_add` | `channel`, `plugin` | Appends a plug-in from the catalogue (`plugin_catalog` item) to the channel's chain. Refused when it fails to load. At most 8 slots, the clean-up included. The chain is rebuilt: the clean-up keeps its settings but re-learns the room. |
| `plugin_remove` | `channel`, `slot` | Removes a slot. Slot 0 (the clean-up) stays: `cleanup_bypass` is its switch. |
| `plugin_bypass` | `channel`, `slot`, `on?` | Bypasses a plug-in (toggles when `on` is missing); latency compensation follows. |
| `monitor:<channel>` (option, toggle) | `true` / `false` | Sends the channel to the monitor bus. `busgain:monitor` is the monitor's level and `mutebus:monitor` its mute. Refused on a host with no monitor output. |

Slot numbers are the chain indices the plug-in editor presses use (`plugin_editor_open`).

State. The mixer's `channel` items (`id`, `name`, `peak_db`, `hold_db`, `mute`) gain:

- `device_state`: `ok` (the device is there and has the channels), `missing` (it was bound but the
  device is not in the list, or has fewer channels now: show a "missing" badge; nothing else to
  do, it rebinds by itself when the device returns), `unassigned` (no input chosen yet),
  `demo` (a built-in sample), `none` (somebody else feeds it: a paired phone, a clip).
- `input`: `{device, channels}` or `null`. This is what to capture.
- `input_name`: the bound device's name from the `input_devices` list (its id when it is not listed), `null` when none. Show it on the row.
- `source`: where the channel's sound comes from: `input` (a real device), `sample` (built-in sample sound: label it "Sample sound"), `unassigned` (silent until an input is chosen), `fed` (a guest or a clip).
- `slots`: `[{slot, plugin, name, bypass, builtin}]`; slot 0 is `builtin: true`, "Clean-up".
- `monitor`, `pair` (the other side's id, or null), `demo`, `removable`.

Other items: `input_device` `{id, name, channels, default, present}` (every reported device, and a
bound one that is not reported with `present: false`) and one `plugin_catalog` `{plugins: [{id,
name, vendor, format}]}` (VST3 and Audio Unit plug-ins the host found; empty where a platform has
none). Options: `monitor:<channel>` for each channel when the host has a monitor output.

Per-channel settings, and where each lives: name (`channel_rename`), level (`gain:<channel>`),
pan, mute, solo, the clean-up (`cleanup_*` presses) and the plug-in chain (`plugin_*`), monitoring
(`monitor:<channel>`) are all in the protocol. Plug-in parameters and automation are engine calls
(`Engine::parameters`, `set_param`, automation) for the plug-in editor panel. There is no input
trim: the clean-up's leveller and the fader are the level controls.

**Capture on Windows and Linux** is the host's own (`studio_host::capture`, on with
`HostConfig::capture_inputs`; the desktop app turns it on): it reports the machine's devices
(`input_devices` is not needed from the page), opens each device a channel is bound to, averages the
bound channels to mono, brings them to 48 kHz and feeds the channel. A device's `id` is its name on
Windows and its PulseAudio source name on Linux. macOS, iOS and Android apps capture themselves.

**Monitor playback** (Windows and Linux, `HostConfig::monitor_playback`): the monitor bus plays on
the system's default output, or the one chosen with the option `monitor_output` (a `select`; `""` is
the default). `busgain:monitor` is its level and `mutebus:monitor` its mute. Nothing is monitored
until switched on, and no output is opened until something is. It runs about 70 to 120 ms behind, so
it is for checking sound, not for a singer's own voice. **A host with nothing to play it has no
monitor bus**: no `monitor:<channel>` options and no `monitor` field on channels, so apps show no
switch (macOS, iOS and iPadOS today; Linux without `pacat`).

**Hands-on check** for capture and monitor on a real or virtual device (not done by any test):
1. Open Studio, add a channel, choose a microphone and channel 1: speak and its meter moves.
2. Headphones on, switch that channel's Monitor on: you hear yourself a moment late; switch it off: silence.
3. Unplug the microphone: the channel says its input is missing; plug it back: the meter moves again by itself.

On a runner, a virtual device does 1 and 3 (Linux: a PulseAudio null sink with a remapped source,
removed and re-added with `pactl`); 2 is checked by recording the output sink's monitor.

Host side: `HostConfig::on_monitor(left, right)` receives the monitor bus (not delayed) to play on
the host's headphone output; `HostConfig::on_audio` stays the program.

### Listening (monitor, solo, program)

The monitor bus is separate from the program, so nothing here can reach a stream or a recording.
- `monitor:<channel>` sends a channel to the monitor, after its fader and mute, as the program has it.
- `solo:<channel>` is a listen (PFL): while any channel is soloed the monitor carries only the soloed
  channels, **before their faders and mute**, centred, so a muted microphone can still be checked.
  It changes nothing on the program. A host with no monitor bus has nothing to hear a solo with: its
  `solo:` controls come back `disabled` and the press is refused.
- `monitor_program` (toggle option): the program mix is also heard in the monitor. A solo overrides it
  while it is active. There is one audio mix, so "preview" sound is the program's.
- `busgain:monitor` and `mutebus:monitor` set the monitor's level and mute.
- Where the monitor plays: Windows and Linux hosts play it themselves on the system default or the
  output `monitor_output` names. An app that plays it itself (macOS through
  `snapeye_studio_new_monitored`) reports its outputs with the press
  `output_devices {devices: [{id, name}]}` (whenever they change; a chosen output that disappears falls
  back to the default) and plays on the output the option `monitor_output` (a `select`, `""` is the
  default) names. These two are not in the `ids` block above because only hosts that play offer them.

## Layouts

A layout is a template over named slots (`content`, `cam1` .. `camN`): tiles with a rectangle in
canvas units (0,0 top left to 1,1), a stacking order and a style (border, rounded corners, shadow,
name label, speaking highlight, mirror, crop, zoom). Built-in presets (`studio_core::layout::presets`):
full screen, side by side, picture in picture in each corner, speaker and strip (2 to 4 cameras),
gallery grid (any count from 1 to 16, `gallery-N`), content and sidebar. Custom layouts are saved in
the project as `layouts`.

- **Project:** `layouts` (custom ones) and `scene_layouts`: for each scene the layout it starts with
  and which source fills each slot (`{"talk": {"layout": "pip-br", "slots": {"content": "deck", "cam1": "closeup"}}}`).
  A scene without an entry draws its own layers as before. Both fields are additive; older files load.
- **Drawing:** the compositor asks `Studio::scene_tiles(scene, now)` for the tiles of a scene: resolved
  from its layout, and part-way between two layouts while a change is in progress (slots in both glide
  with the easing, a new slot fades in, a removed one fades out, style switches at the start). Each
  `TileLayer` has the source layer and the `TileStyle` to draw. A plain scene returns its layers.
- **Switching:** press `layout:<id>`, a rundown cue `{"type": "layout", "scene"?, "layout", "motion"?}`,
  or the automatic rules. An interrupted move continues from what was on screen.
- **Edit list (version 2):** `layout_events`: `{at, scene, layout, duration_us, easing, origin}`. A layout
  change does not switch the scene, so shots and exports are unchanged. `studio_core::layout::tiles_at`
  reproduces the tiles at any time of a recording, with the same blend the live show used, for the
  re-render. Version 1 edit lists still load.
- **Auto layout** (`studio_auto::AutoLayout`, driven by `Autopilot`): armed and held off like the
  auto-director. It decides the layout *and* which source fills each slot. While content plays: the
  playing layout (picture in picture by default) with the content in `content` and the first feed
  (or the leading speaker) in `cam1`. Otherwise, with two or more feeds, a gallery sized to them
  (`gallery-2`, 3, 4, 6, 9, 16); a guest joining or leaving changes it at once and a new guest takes
  the next `camN` slot. More feeds than a page holds (9) rotate through pages every 8 s. With
  `speaker_enlarge` and two to four feeds it uses `speaker-strip-N` with the person who has held the
  floor for the dwell time (3 s) as `cam1`, so a quick interjection does not rearrange the screen.
  Content and speaker changes wait at least 3 s between them; a manual `layout:` press holds all of
  it off for 15 s. The host reports `LayoutInputs {content_playing, content, feeds, speaking}` each
  frame and sets `LayoutRules` once. State: `preview.auto_layout {armed, overridden}`.
- **Model helpers** (`studio_core::layout`): `snap(rect, grid, safe_margin)` for dragging and
  resizing, `auto_assign(layout, content, cameras, guests)` to fill slots, `unused_slots` for slots a
  layout has no tile for. A tile style can also carry `zoom_at [x, y]` (the zoom centre, kept inside
  the picture) and `luma_key {threshold, softness, invert}` (a deck with its black keyed out).
- **Editor presses** (arguments in the `arg` object): `layout_save {id?, name, tiles}` (with an `id` of
  a custom layout, update it; without, add one under a new id `custom-N`; a saved layout is always
  the last `layout` item), `layout_delete {id}` (custom only, and only if no scene or screen uses
  it), `layout_assign {scene, slot, source | null}` (fill or empty a slot; a scene with no layout yet
  starts as `full-content`), `layout_clear {scene}` (the scene as built), `cue_layout {index,
  layout | null}` (set or remove the layout action of a rundown cue). Tiles on the wire:
  `{slot, rect {x, y, w, h}, z, style {border {width, color [r,g,b]} | null, corner_radius, shadow,
  label, highlight_speaking, mirror, crop [left, top, right, bottom], zoom}}`; every style field
  is optional. A layout that does not fit the canvas, or has two tiles for one slot, is refused
  with the reason.
- **State:** items of kind `layout` (`id`, `name`, `active`) for every built-in and project layout;
  `preview.layout {scene, current, progress}`; each `layout` item also has `custom` (a project layout, not a preset) and `tiles` in the wire shape above (presets first, then the project's own); items of kind `scene_layout` `{scene, layout, slots}` list the scene assignments (progress 0 to 1 while moving, otherwise null).

- **Speaking highlight:** `Studio::set_speaking(now, slot, on)` (the autopilot does it from the
  voice-activity detectors when `Autopilot::set_speaker_slots` maps microphones to slots, at program
  time) marks `TileLayer.speaking`; the edit list keeps `speaking_events` so a re-render shows the
  same highlights (`layout::tiles_at` sets the flag).
- **Slides and other outside parts:** the cue action `{"type": "slides", "action": {...}}` carries the
  slides engine's own JSON untouched; `Studio::take_host_cues()` hands the host each fired command
  once (`HostCue {at, target: "slides", payload, origin}`). A scene source of kind
  `{"type": "presentation_overlay"}` is the transparent lyrics layer the slides engine draws.

What exports as what: an editor cannot rebuild tiles from an EDL or FCPXML, so the shot is credited
to the scene's primary source as before and each layout change inside it is noted. The EDL gets
`* LAYOUT <id> <frames>F AT <timecode>` (a comment line); the FCPXML gets a `marker` on the clip with
the value `Layout: <id>`. The picture as the audience saw it is the program recording; the
re-render from the edit list (studio-video) reproduces it tile by tile.

## Pushed pictures (phones, tablets, platform cameras)

A source whose pictures come from outside the engine: a phone or iPad camera over WebRTC, a
camera the platform API owns (AVFoundation on iOS and macOS). The engine never opens the device;
the owner pushes pictures and the compositor reads the newest like any other source.

Engine (`studio-video`):

- `Engine::add_push_source(id, name) -> PushHandle`; `PushHandle` is `Clone + Send`.
- `PushHandle::set_frame(Frame)`: any size, newest wins, each picture delivered once. The
  frame's `pts` is on the show clock (`Frame::new(w, h, rgba, pts)`, or
  `Frame::from_bgra(w, h, bgra, stride, opaque, pts)` for top-down BGRA/BGRX buffers with row
  padding). A change of size is handled: the next picture simply has the new size, and an ISO
  recording's file for the source keeps the size of its first picture.
- `Engine::set_source_frame(id, Frame) -> bool` is the same by id (false: not a push source).
- Stale detection: `Engine::push_age_us(id, now)` (or `PushHandle::age_us(now)`) is the time
  since the newest picture's stamp. The program keeps showing the last picture; the host decides
  when to call the source stale (suggested: show the "no signal" state after 1 s).
- Removal: `Studio::remove_source(id)` (refused while the source's scene is on program, in
  preview, mid-transition or the standby return; cut away first) and then
  `Engine::remove_source(id)`, which also drops the handle.

Runtime add (host, `source_add` press) is `Studio::add_source_scene(source, name)` (a source plus
a full-canvas scene over it, so it can be cut to or put in other scenes by the layout presses)
followed by `Engine::add_push_source`.

Host (`studio-host`): `StudioState::set_source_frame(id, &Frame) -> Option<bool>` stamps the
picture with the show clock at arrival. The macOS and iOS apps call it through the C ABI
`snapeye_studio_source_frame`. The Windows and Linux phone-as-camera WebRTC source uses the same
call.

Tested (`studio-video/tests/sources_outputs.rs`): newest wins and once-only delivery; a thread
pushing at 30 fps is shown by the program, a change of size follows, the age grows when it
stops, and the source is removed mid-run; BGRA buffers with padding.

## Files

All JSON, versioned, readable by the browser build and the apps alike.

- **Project** (`studio_core::Project`, `"version": 2`): canvas, frame rate, sources, scenes
  (layers with transform, opacity and optional luma key), title templates, the rundown and the
  default transition. Other crates keep their own sections under `extensions` and the loader
  preserves them. Older files are migrated on load (version 1 is understood); a newer file than
  the app knows is refused rather than guessed at.
- **Edit list** (`studio_core::EditList`, `"version": 2`; version 1 loads): every switch of the program with its
  time (microseconds from the start of the recording, the same clock as the ISO files), the
  scene, the source it is credited to, the transition into it and who decided it (`manual`,
  `auto`, `cue`, `voice`).
- **Activity** (`studio_auto::Activity`): who spoke when, per microphone, as
  `{"mics": {"mic": [[start_us, end_us], …]}}`. Used to replay a past service through the
  auto-director.
- **Grammar** (`studio_auto::Grammar`): attention word, phrases with their actions, confidence
  and similarity thresholds, cancel window.

## Sources pushed while the show runs

`source_add {id, name?, kind?, scene?, scene_name?}` adds a source (a phone's camera, a window)
and, unless `"scene": false`, a full-canvas scene over it that appears in the state as a scene
(`preview:<id>`; the scene id is the source id, made unique). `kind` is a source kind in JSON
(`{"type":"phone","peer":"p1"}`; a phone when left out). The picture itself arrives through the
video engine's `set_source_frame`. `source_remove {id}` (or just the id) removes the source and
the scenes that show only it, drops cue actions that named those scenes, and is refused while
such a scene is on program, in preview or fading, or while another scene or a layout slot still
uses the source. A refusal changes nothing. Edit lists recorded while the source was on air keep
their cuts (the exports use the recorded source), so a removed phone does not break them.
Rust: `Studio::add_source_scene`, `add_source`, `remove_source`.

## Keyboard cues

`studio_core::keys::KeyMap` maps key chords to control ids (`Space` -> `take`, `Enter` -> `go`,
`1`-`9` -> `preview:<scene>`). The host reports a chord and the map presses it on any surface;
chords have one spelling (`Ctrl+Shift+F5`), a chord bound twice is refused, and the map is JSON
(`{"bindings":[{"chord":"F1","press":"take","arg":null}]}`) so it can be rebound. MIDI notes use
the router in `studio-io`.

## Titles in the edit list

While recording, `title_events` keep every title shown (template and field values) and hidden
(an empty template means all titles came down). `EditList::titles_at(t)` returns what was up at `t`,
for a re-render. The EDL notes them as `* TITLE <id> UP|DOWN AT <timecode>` and FCPXML as markers.

## Editing a finished recording

`studio_core::editor::EditSession` takes the edit list a recording produced, the recorded length and
the project (for scene names and the source each scene credits), and is a surface of its own. All
times are microseconds on the recording clock and snap to whole frames; every shot stays at least
one frame long; no two neighbouring shots share a scene; a refused edit says why and changes
nothing; every successful edit can be undone. State: `items` hold `{"kind":"shot","index","scene",
"source","start","end","transition","origin"}` and `{"kind":"title","index","template","values",
"start","end"}`; `preview` holds `{"end","fps"}`.

```edit-ids
edit:undo
edit:redo
edit:move_cut
edit:trim_in
edit:trim_out
edit:delete_cut
edit:delete_range
edit:add_cut
edit:set_shot
edit:swap_scene
edit:set_transition
edit:add_title
edit:move_title
edit:delete_title
```

| press | argument |
|---|---|
| `edit:move_cut` | `{"index": n, "at": us}` moves the start of shot n (shot 0: the program start) |
| `edit:trim_in` | `{"segment": n, "at": us}` the same as moving the cut that starts shot n |
| `edit:trim_out` | `{"segment": n, "at": us}` moves the next cut; for the last shot, the end of the program (back from the recorded end, never past it) |
| `edit:delete_cut` | `{"index": n}` the shot before runs on; deleting cut 0 starts the next shot at the program start; the last cut cannot go |
| `edit:delete_range` | `{"from_us": us, "to_us": us}` ripple delete: takes that stretch of program time out of the middle and closes the gap (see below) |
| `edit:add_cut` | `{"at": us, "scene": id, "transition": {...}?}` cut to a scene inside an existing shot |
| `edit:set_shot` | `{"index": n, "scene": id}` shows another scene in shot n (same scene as a neighbour merges the shots) |
| `edit:swap_scene` | the same press as `edit:set_shot`, under the name the editor UI uses |
| `edit:set_transition` | `{"index": n, "transition": {...}}` |
| `edit:add_title` | `{"template": id, "values": {...}, "start": us, "end": us}` a span of one title; the same title may not overlap itself |
| `edit:move_title` | `{"index": n, "start": us, "end": us?}` keeps the length when `end` is left out |
| `edit:delete_title` | `{"index": n}` |
| `edit:undo`, `edit:redo` | none |

**Ripple delete.** `edit:delete_range` removes program time `[from_us, to_us)` (snapped to frames;
`from < to <= end`; the whole program cannot go). The program gets that much shorter. Cuts, layout
changes, speaking changes and titles after the range move earlier by its length; cuts inside it go
and the shot in force where it ends carries on from where the range began (so a range ending
inside a shot leaves that shot's tail, a range covering whole shots leaves none of them); neighbours
on one scene merge. A title overlapping the range is shortened to what is left: one that spans the
range stays one span, one inside it goes, one half in loses that half. Undo restores everything,
including the program length. The deleted stretch is recorded in the list as `removed` (recording
clock, sorted, apart), and `EditSession::kept_ranges()` (or `EditList::kept_ranges(source_end)`)
returns what is left: `[{from_us, to_us}, ...]` on the recording clock, in order, adding up to
`end()`. Playing those stretches one after another is the edited program, so the re-render reads
the ISO files, audio and cue times through them. `edit:delete_cut` is different: it removes a cut
and lets the shot before run on through it, so no time is lost and `removed` is untouched.

Export is a call, not a press (a press returns no data): `EditSession::to_edl(&EdlOptions)` and `to_fcpxml(&FcpxmlOptions)`. The exports (`to_cmx3600`, `to_fcpxml`) and the re-render read the same list, so they follow every
edit. Layout and speaking events are time-based and are left as recorded (a ripple delete shifts them with the cuts).

## Exports

From an edit list and the length of the recording:

- **CMX3600 EDL** (`studio_core::edl::to_cmx3600`): video events, one reel per ISO file (names
  uppercase, at most eight characters, unique). Record timecode starts at 01:00:00:00 by default;
  source timecode equals show time because every ISO file starts together. Fades and dips become
  dissolves (`D`), wipes `W001`, slides and stingers cuts (with a comment). Non-drop and
  29.97 drop-frame.
- **FCPXML 1.9** (`studio_core::fcpxml::to_fcpxml`): one project, a primary storyline of
  asset clips pointing at the ISO files, with cross dissolves where the show faded. Times are
  exact fractions (29.97 is 1001/30000).

Both are checked against golden files in CI. They have not yet been opened in Final Cut Pro,
Premiere or DaVinci Resolve; that is a manual check recorded in `RELEASE-GATE.md`.

## Speech

`studio_auto::Recogniser` is the interface a speech engine implements (grammar-limited Vosk or a
small whisper.cpp model): audio in, `Hypothesis {text, confidence, at}` out. The engine is not
part of these crates. `FakeRecogniser` replays a script so the whole chain (phrase matching,
the cancel window, the switch to standby and back) is tested without a model.

## Plug-in editors

A plug-in's own window (a VST3 editor, an Audio Unit view) is shown by the app, in a native window
or panel of its own. The audio engine and the plug-in host are built; the app only places the
window. The contract, for the Studio window code (`studio-host`, `snapeye-app`):

| Command | Arguments | Does |
|---|---|---|
| `plugin_editor_open` | `channel`, `slot` | makes the native parent (`studio_plugin_window::EditorWindow::create(title, 100, 100)`, or the app's own panel handle), calls `Engine::open_editor(channel, slot, handle)` (through the device `Control` while audio runs), resizes the parent to the returned size, shows it |
| `plugin_editor_close` | `channel`, `slot` | `Engine::close_editor(channel, slot)`, then drops the window |

Events from the engine side the app must pump on the UI thread:

| Event | When | What the app does |
|---|---|---|
| `plugin_editor_size` `{channel, slot, width, height}` | `Engine::editor_resize_request(channel, slot)` returns `Some((w, h))` (a plug-in resizing its own editor; poll it with the UI tick, a few times a second) | `window.resize_client(w, h)`, then `Engine::editor_resized(channel, slot, w, h)` so the plug-in knows |
| `plugin_editor_closed` `{channel, slot}` | the user closes the window | `plugin_editor_close` |

On macOS an editor that runs in a plug-in worker process cannot be embedded in the app's view: call
`Engine::open_editor(channel, slot, u64::MAX)` (`OWN_WINDOW`) and the worker makes the window itself;
the app only shows, hides and places it with `set_editor_window(channel, slot, visible, x, y)` and
does not need to follow resize requests (the worker does).

Handles: `HWND` on Windows, an `NSView*` on macOS (all editor calls on the main thread), an X11
window id on Linux (`X11EmbedWindowID`). Audio Units use the same calls: their view is Apple's
generic one unless the unit supplies its own. Parameters and automation are the other half of the
same panel: `Engine::parameters(channel, slot)`, `set_param`, `start_automation_recording`,
`stop_automation_recording`, `play_automation`.

Tested: the test plug-in's editor opens in a real window on Windows (HWND), Linux (X11 under
Xvfb) and macOS (NSView), with the size, a painted child view and a plug-in-requested resize;
Apple's AUDelay view opens on macOS with a size. Not tested: real third-party editors.

## Autopilot and slides (`studio-pilot`)

One surface (`PilotSurface`, mounted by `studio-host`), one state item `{"kind":"follow", ...}`. Details and
the reasoning are in `design/STUDIO-FOLLOW.md`.

| Press id | Argument | Effect |
|---|---|---|
| `follow_load` | `{mode:"songs"\|"speech", slides:[{id, group, lines[], notes}], reference?, lead_ms?, script?}` | load the slides to follow |
| `follow_arm` | `true`, `false`, none (toggle) | start/stop following; refused with a reason without slides or a speech engine |
| `follow_undo` | none | take back the last automatic move |
| `follow_sensitivity` | 0..1 (also `set_option`) | sooner or surer |
| `follow_install` | none | download the speech engine (Windows, Linux); progress is `install{phase,item,done,total,error}` |
| `follow_external_speech` | `{on: bool}` | the host recognises speech and sends words (iOS, Mac App Store): arming needs no engine, `speech:"external"`, `canInstall:false`, `listening:false` |
| `follow_words` | `{words:[{text,start_ms,end_ms,confidence?,final?}], at_ms?}` | words from the host, show-clock ms (relative to `at_ms` when given); `final:false` is a partial hypothesis |
| `slides_next`, `slides_prev`, `slides_action` | a slides `Action` | operator triggers; autopilot pauses 4 s and resumes from the slide on air |

State item fields: `loaded, hasModel, speech ("external"|"vosk"|"none"), canInstall, install, mode, state ("off"|"armed"|"paused"), listening, shown, total, stage, audienceInMs, believed, line, confidence, sensitivity, undoUntilMs, lastMove, refusal, heardWords, error`.

## Streaming out (`studio-host` stream surface over `studio-io::broadcast`)

Destinations are RTMP(S), SRT or WHIP addresses, each with its own picture size, frame rate and
bitrate, started and stopped one by one. Addresses and sizes are kept in `stream.json` beside the key
map; **keys are in the operating system's credential store only** (account `stream-key/<id>`) and are
never in state, the settings file, a message or a log. The show is marked live (`Studio::set_live`,
what a brand mark with `only_while_live` waits for) while any destination is `live`.

State item `{kind:"stream", id:"stream", live, destinations:[...], backup:{on, dir}, ndi:{on, name,
note}, notice}`. A destination is `{id, name, kind: "rtmp"|"srt"|"whip", url, width, height, fps,
video_kbps, audio_kbps, keySet, state: "idle"|"connecting"|"live"|"reconnecting"|"error", message,
kbps, dropped, uptimeSecs, reconnects, backupPath}`. `message` is plain words (a refused key, a lost
connection with the next try, an encoder that stopped, a missing encoder); empty when there is
nothing to say. `notice` is the last start's refusal.

Presses (arguments in the usual object):
- `stream_dest_save {id?, name, kind, url, width?, height?, fps?, video_kbps?, audio_kbps?, key?}`
  adds or changes a destination (the id is made from the name when absent; a `key` goes to the
  credential store). Sizes must be even; refusals say why.
- `stream_dest_remove {id}` stops it, forgets it and deletes its key. `stream_key {id, key}` stores
  or (empty key) removes a key.
- `stream_start {id?}` and `stream_stop {id?}`: one destination, or all. Starting opens an encoder, a
  local backup (`<dir>/<id>-<time>.mp4`, fragmented MP4, playable up to the last whole fragment) and a
  supervisor that reconnects with backoff and resumes on a keyframe. A refused key is not retried
  (`state:"error"`).
- **Selection.** `stream_start` with no id (Go Live) starts the selected destinations. A show or preset
  that names destinations selects exactly those; `stream_select {ids?}` sets the selection, and with no
  `ids` selects everything again. A destination added later joins the selection. Each destination has
  `selected`; the stream item has `selection: {limited, pending}` (`pending`: something is on air and the
  selection differs from it, so it applies from the next Go Live). The selection is not saved: after a
  relaunch everything is selected.
- `stream_backup {on}` (applies to the next start), `stream_ndi {on, name?}` (NDI out of the program;
  refused in words when the NDI runtime is not installed). The state's `ndi` is `{available, on, name,
  note}`: `available` is false where NDI cannot exist at all (iOS, iPadOS, tvOS, visionOS, watchOS, Android: the
  app cannot load the runtime), which is different from "not installed" (a computer, where the note says so and
  where to get it). Every UI hides NDI when `available` is false: no toggle, no note, no sources, no brand-mark
  output choice, and the slides NDI output is not offered. A build that may not load the runtime (the sandboxed
  Mac App Store build) says so with `snapeye_studio_set_ndi_allowed(0)` (C) / `studio_io::ndi::set_allowed(false)`
  and then looks exactly like a phone. Pasting a full RTMP address that already ends in the key
  (`rtmps://host/app/KEY`) into `url` with no `key` is split into address and key (never shown back). Stream
  keys live only in the system credential store (macOS and iOS/iPadOS Keychain, this device only and not synced;
  Windows Credential Manager; Linux Secret Service through `secret-tool`); where none is available the key is held in
  memory until SnapEye closes. The stream item's `keyStorage` is `"system"` or `"session"` so each screen words the
  key field truthfully. Keys are never in the state, the destinations file, set-ups or logs. (`studio-keys.json` is
  the keyboard-shortcut map, not stream keys.) An address that is itself the credential (a WHIP address with a
  token in its path, an SRT address with a stream id or passphrase, any address with a user name or a query) is
  kept whole in the same store and only its redacted form (`scheme://host:port/…`, `addressSecret: true`) is in
  the state and the destinations file; saving the form with the redacted address keeps the stored one, and a
  destinations file from before this is migrated once when it is read.

The picture sent is the program at the canvas size scaled to each destination; the sound is the
program mix at 48 kHz stereo. Encoders: Media Foundation on Windows; Linux and Mac have none in the
product yet (a start is refused with a plain message); tests use the `ffmpeg-tools` encoder.

**Multistream.** Any number of destinations can be on at once. Destinations whose size, frame rate and
bitrates match share **one encode** (the picture is encoded once and sent to each); destinations that
differ get an encoder each. A local MP4 backup is written once per encode. Each destination can be
started or stopped while others are live (a destination joining a running encode starts from the
next keyframe, within 2 seconds). `stream_dest_save` also takes `preset` (a service id from the
state's `presets` list) and, for a service with server choices, `region`; the preset fills kind, address, size,
rate and bitrates, and other fields override it. The state's `presets` is the one table every UI shows
(`studio_io::presets`): `{id, name, kind, url, regions:[{id, name, url}], where_to_find, width, height, fps,
video_kbps, audio_kbps, keyframe_secs, sources:[{url, read, how}]}`, where `where_to_find` and region `name` are
objects with the nine languages (`en, de, es, fr, it, ja, ko, pt-BR, zh-Hans`), `pasteAddress` is the same kind of
sentence for services whose address is not filled in, and `sources` names the pages and the date each service's
facts were read (empty only for the three Custom entries: `rtmp`, `srt`, `whip`). Services: youtube, twitch,
facebook, linkedin, kick, vimeo, restream, cloudflare, mux. `url` is filled only where a read page gave one fixed
address for everybody (Twitch, Cloudflare, Mux with regions); for the others the person pastes the address with the
key. Left out: X, Instagram, TikTok, Dailymotion, Rumble (no readable official page with a fixed address). A UI starts
adding a destination by choosing a service or Custom. Each destination also reports `targetKbps` and `health`
(`idle|good|poor|bad`, from dropped pictures and the bitrate against the target); network round-trip
time and latency are not measured yet.

## Slide kinds and labels (presentation state)

Ids are internal; no user-visible string is made from an id. Every presentation item in the state carries
`kind` (the id) and `kindLabel` (the neutral label); shells show `kindLabel` and never derive a label from `kind`.
The table lives in `studio_slides::KIND_LABELS` (`kind_label`, `PlaylistItem::kind_label`) and is tested for neutral words.

| `kind` | `kindLabel` |
|---|---|
| `announce` | Announcement |
| `song` | Song |
| `scripture` | Reference |
| `deck` | Deck |
| `media` | Media |
| `countdown` | Countdown |

Stage roles carry `role` (`worship_leader`, `preacher`, `band`, `tech`) and `roleLabel` (Lead, Speaker, Band, Tech)
from `StageRole::label`. The word list every wording lint reads is `design/forbidden-words.txt`.
## Live chat (comments)

`studio-io::chat` reads chat into one feed. **Twitch** is read anonymously over IRC (no account, no
password). **YouTube Live** needs the owner's own API key (Settings; kept in the credential store
under `chat-key/youtube`, never in state; reading chat uses that key's API quota, an owner item to
check). Facebook and others offer chat only through their official APIs with the user's token and are
not built.

State item `{kind:"chat", id:"chat", sources:[{id, platform:"twitch"|"youtube", target,
state:"connecting"|"connected"|"reconnecting"|"error"|"stopped", message}], messages:[{seq, id,
platform, author, text, at_ms}] (newest 100, oldest first), youtubeKeySet}`. Presses:
`chat_connect_twitch {channel}` (a name, `#name` or the channel's address),
`chat_connect_youtube {video, key?}` (an id or a watch, share or live address; a `key` is stored),
`chat_disconnect {id?}` (no id: all). Twitch reconnects by itself; YouTube follows the polling
interval the service gives. Refusals and errors are plain words (a missing key, a video that is not
live, an exhausted quota).

## Guests (transport, `studio-host` guests surface)

The engine owns the guest model (`guest_add`, `guest_admit`, `guest_preview`, `guest_take`,
`guest_mute`, `guest_remove`; see "Overlay library, guests and comments"). The host's guests surface is
the transport: each invite is a WebRTC link (the phone-camera path) from the browser guest page
(`/guest/` in the web app).

State item `{kind:"guests", id:"guests", guests:[{id, name, state:"invited"|"connecting"|"green_room"|
"on"|"lost"|"failed"|"removed", offerCode, error, admitted, muted, pictureAgeMs, thumb (a small PNG
data URL), source}]}`: the link and its green-room preview; the engine's `guest` items carry the
status. Transport presses: `guest_invite {name?}` (gives `offerCode`; the guest opens
`<web app>/guest/#o=<offerCode>`), `guest_answer {id, code}` (the answer code the guest's page shows;
the name the guest typed travels in it), `guest_reconnect {id}` (a fresh `offerCode` for the same
guest after the link dropped). When a guest is really there the host presses the engine's `guest_add`
(a source and scene named for them, a mixer input) and pushes their picture; their sound is heard only
while admitted and not muted. Host cues for target `guests` (`admit`, `hold`, `mute`, `remove`) drive
the transport; `remove` hangs up. Reaching a guest outside the local network needs a route for the
media (a VPN or an open port); no relay server is built, and the answer code is carried back by hand (there is no mailbox).

**Host work the engine asks for.** The tick drains `Studio::take_host_cues` into a bus read by
target: `guests` as above; `destinations` `{type:"enable", only:[ids]}` turns on exactly those
destinations and stops the others; `comments` hide and ban stay on the screen (reading chat is anonymous or
read-only, so nothing is sent back to the platforms). Chat from the readers becomes `comment_add`
presses (id `<platform>:<message id>`). About every 2 seconds the host presses `preflight_inputs` with
the mode `stream`, each destination's enabled and key facts, and the stream's bitrate; disk space,
upload speed and which sources are live are not measured yet, so those checks stay unknown. Streaming
sets `Studio::set_live`.

## Presentation surface (`studio-host` `present`)

One state item `{"kind":"presentation", ...}` (shape in `STUDIO-UI.md` "Presentation presses", with `kindLabel` on every
playlist item and `roleLabel` on every role) and the presses the page already sends. It owns the library and playlist,
builds the `Show` and installs it into the same `PilotHost` the autopilot surface uses, so `slides_next` and `pres_step`
move one show. Additions to the page's list:

- `pres_import {name, data (base64) | text | path}`: `.pptx`, `.pdf`, `.pro`, `.pro6`, `.probundle`, `.proplaylist`; the
  report is in `importReport {name, counts, items:[{severity, area, detail, source, count}], text}`.
- `pres_resource_add {name, data|text|path}` (a `.txt` or `.vpl` reference text file), `pres_resource_remove id`.
- `pres_project_save {path}`, `pres_project_open {path}`: the library, playlist, looks and edits as one JSON file.
- `pres_cast_scan`: search the network for Chromecasts; each is listed as an output of kind `cast` (`note` says whether it
  proved to be a Chromecast). `pres_output {id, on, content, role}` turns an output on; an output that cannot start stays off
  and says why in `problem`.
- `pres_program {on, mode: full|lower|luma}`: the program layer, delivered to every `presentation_overlay` source of the
  project (lower = transparent lyrics over video, full and luma = the whole slide).
- `pres_clock_offset {minutes}`: minutes east of UTC from the page's time zone, for the stage clock.
- `auto_arm {on}`, `auto_undo`, `auto_sensitivity {event: lyrics|scripture|points, value}`; `autopilot` in the state carries
  `status` (`disarmed|waiting|listening|paused`), the believed position, the undo window and the sensitivity.
  `auto_test` answers that rehearsal from a recording is not available yet.

Outputs of the page's own kinds: `browser` (built in: `browser-slides`, `browser-stage`, with `address`), `ndi`, `cast`, `display`
and `airplay`. A shell registers screens it can reach with `PresentationSurface::register_output`; AirPlay is listed only where it
cannot work, with the reason and the alternatives (`STUDIO-AIRPLAY.md`). The engine tick calls `PresentationTicker::tick`.

### Screens: what a shell calls to show slides on a display it can reach

The page lists outputs and the operator turns them on (`pres_output {id, on, content, role}`); a shell supplies the ones only it can
reach (external displays, a window on another monitor). One registration per screen, from any thread, before or after the host starts:

- **Rust** (Windows/Linux app, tests): `studio_host::present::register_screen(id, name, kind, content, maker)` where
  `maker: Box<dyn FnMut() -> Result<Box<dyn PresentationOutput>, String> + Send>` runs each time the operator turns the screen on (return
  `Err` with a sentence if the display is gone) and the returned output is dropped when it is turned off.
  `unregister_screen(id)` when the display is unplugged. `PresentationOutput` (from `studio_slides::output`): `label()`, `size()`
  (called before every draw: return the screen's current pixel size, a resize is just a new answer), `present(&Frame, seq)`,
  optional `identify(on)`. Per instance (tests) `PresentationSurface::register_output(OutputSpec, content, maker)`.
- **C** (macOS and iOS apps), `studio_host.h`: `se_screen_register(id, name, kind, content, w, h, user, present, identify)`,
  `se_screen_resize(id, w, h)`, `se_screen_unregister(id)`.

Rules for all of them:

- `kind`: `display` (a monitor or window; only this kind can identify itself), `ndi`, `cast` or `browser`. `content` is the default
  the page starts it with: `slides` (the audience picture), `stage` (the stage view, with the output's `role`) or `key` (white where
  content is, black elsewhere); the operator can change it, you just draw what `present` receives.
- **Frame format**: RGBA, 8 bits per channel, straight (not premultiplied) alpha, top row first, tightly packed (`width * height * 4`
  bytes), at the size you reported. The buffer is valid only during `present`; copy it if you draw later. Return an error (Rust) or non-zero (C)
  when the screen is gone: the output shows the problem and stays listed.
- **Timing**: `present` is called on the engine's tick thread, only when the picture changed (the stage view also once a second for its clock),
  so it must not block; hand the pixels to your UI thread and return.
- **Resize**: report the new size (`size()` or `se_screen_resize`); the next picture is drawn at that size.
- **Identify**: `pres_identify {id}` calls `identify(true)`: show the screen's own number large until `identify(false)` (`pres_identify_stop`).
- **Order**: an id is stable per physical display (use its OS identifier). Registering an id again replaces it.

Examples. Windows/Linux (Rust):

```rust
studio_host::present::register_screen("display-2", "Screen 2 (1920x1080)", "display", "slides", Box::new(|| {
    let window = open_fullscreen_window(2).map_err(|e| e.to_string())?;
    Ok(Box::new(WindowOutput::new(window)))   // implements PresentationOutput
}));
```

macOS / iOS external display (Swift):

```swift
let user = Unmanaged.passRetained(screen).toOpaque()      // screen: an object owning the NSWindow or UIWindow on the display
se_screen_register("display-\(id)", "External display", "display", "slides", UInt32(w), UInt32(h), user,
    { user, w, h, rgba, seq in
        let screen = Unmanaged<Screen>.fromOpaque(user!).takeUnretainedValue()
        screen.enqueue(Data(bytes: rgba!, count: Int(w * h * 4)), Int(w), Int(h))   // draw on the main thread
        return 0 },
    { user, on in Unmanaged<Screen>.fromOpaque(user!).takeUnretainedValue().identify(on != 0) })
// the window changed size: se_screen_resize(id, w, h)      // unplugged: se_screen_unregister(id), then release `user`
```

On a Mac an AirPlay display chosen in System Settings is just another monitor: register it like any display (`STUDIO-AIRPLAY.md`).
On iPhone and iPad register the external `UIScreen`'s window when `UIScreen.didConnectNotification` fires and unregister on disconnect.

## Slim state and catalogs

**Usual values.** The `static` catalog carries `defaults: {"controls": {…}, "items": {kind: {…}}}`.
A slim state leaves out a plain value or a list that equals its default; a client puts the missing
ones back (going into objects, never adding an object that is not there). Every client does this
from the table it was sent, so the table can grow without client changes.

The full state is large and almost all of it is the same on every poll. A client that sends
`"slim": true` with `state`, `press` or `set_option` gets the live part only. Without the flag the
reply is the whole state, as before.

A slim state has one `{"kind":"catalog","name":N,"rev":R}` item per catalog. Fetch a catalog with
`{"op":"catalog","name":N}` when `R` differs from the one held; the reply is
`{"ok":true,"name":N,"rev":R,"catalog":{...}}`. `R` is only compared for equality.

| name | `catalog` | how to put it back |
|---|---|---|
| `layouts` | `{layout id: tiles}` | set `tiles` on each `layout` item |
| `titles` | `{"items":[...], "gallery":[...]}` | append `items` (design_preset, design_font, design_anim, design_layer_kind, overlay_preset); put `gallery` before the `titles` item's own `gallery` |
| `static` | `{"stream_presets":[...], "plugin_catalog":item, "kind.field":value}` | `stream_presets` is the `stream` item's `presets`; append `plugin_catalog`; `kind.field` sets `field` on the item of that kind |

`studio_core::catalog::expand` is the reference implementation: after it, the state has the full
shape again (item order differs; the `catalog` items are gone). A client that reads items by kind
needs no other change.


## Projects

The `projects` state item: `{available, list:[{id,name,saved_at}], current:[id,name]|null, launch:"last"|"blank"|<id>, has_last, first_run, samples:"chosen"|"cleared"|null}`. Presses: `project_save {name?}` (saves under the open project's name, or a new one), `project_open {id}`, `project_new` (blank studio), `project_delete {id}`, `project_launch {id}` (what opens at start: `last`, `blank` or a project id), `project_first_run {done, samples?}` (`samples: false` is the blank choice: any sample in the set-up goes), `project_samples {on}` (`true`: the person asked for the sample production, sent by the shell as it loads it; `false`: every sample is taken out of the running set-up and nothing else, refused while recording or streaming). Open and new are refused while recording or streaming. The file holds the engine project JSON and the audio channels; opening starts the engine over, adds the sources and channels with the same presses a person uses, then `project_apply {project}` puts the rest in place. "Last session" is kept automatically and is what opens by default. A person's Studio with nothing to open starts blank: one empty scene (`scene-1`), no channels, no cues (the colour test rig is `HostConfig::starter_rig`, for tests and tools). Samples are in a set-up only when chosen: a file saved after `project_samples {on: true}` says `"samples": "chosen"`; one that holds `demo-` items without saying so is opened without them (`studio_core::samples`: a sample the person renamed, bound to a real input or shows in a scene of their own stays), and so is what is left untouched of the colour rig older builds started on. The last session is rewritten that way once, with the old file kept as `last-session.before-samples-cleanup.backup`.

## Turning, mirroring and cropping a source

Every source has a `source_orient` state item: `{kind, id, name, turn_deg, mirror, crop:{left, top, right, bottom}}`
(turn clockwise in degrees, crop as fractions of the source's own picture, before turning). The
engine applies it before layout, to the source wherever it is shown (program, preview, thumbnails,
recordings re-rendered later). The picture is turned about its tile and scaled evenly to cover the
tile, so nothing is stretched and no background shows; a screen or window is shown whole instead.
A layout tile's own crop is not used for a turned source.

Press `source_orient {source, turn_deg? | turn_by?, mirror? (true | false | "toggle"), crop? {left?, top?, right?, bottom?}, reset?}`.
`turn_by` adds (use 90 and -90 for Rotate right and left), `turn_deg` sets any angle, values wrap
into 0 to 360, an unmentioned crop side keeps its value, and a crop that leaves under a tenth of
the picture is refused. A source with nothing set carries nothing in the project file.

The item also says what the source is and where it is used, so the Effects panel never guesses:
`source_kind` (the source's type: camera, phone, ndi, screen, window, image, media, text, color,
generated, presentation_overlay), `scenes: [{id, name}]` (every scene that draws it in a visible
layer or layout tile, in project order), `on_air` and `next` (the program or the preview scene draws
it) and `adjustable`. Every slim poll carries these items and its byte budget is tight, so a source that is not
adjustable carries none of `source_kind`, `scenes`, `on_air` and `next`, and on an adjustable one
`scenes`, `on_air` and `next` are left out when empty or false: read a missing one as empty or false. A source is adjustable when its kind is camera, phone, ndi, screen, window,
image or media and it is not a leftover placeholder (a source in no scene whose id is a scene's, as
`source_add {scene: true}` leaves behind for a scene that was then given other layers). The engine
decides `adjustable` once; shells read it. An older engine sends none of these: a shell then offers
every source except `pause_card` and `visualizer`.

Every source asked for with `thumbnails_watch` is also kept under `source:<id>`: `{"op":"thumbnail",
"id":"source:cam1"}` is the raw picture of the source (not turned, mirrored or cropped), even where a
scene has the same id and the bare id is that scene's picture. Its version in the `thumbnails` item
goes up under the same `source:<id>` key.


## Overlay colours and text size

Every `overlay` state item also carries `text_color` (`#rrggbb` or `#rgb`, null when the preset's own),
`bg_color` (the same, for the box or strip behind the words) and `text_scale` (0.5 to 2, 1 when unset).
`overlay_edit {id, text_color?, bg_color?, text_scale?}` sets them; null puts the preset's own look
back, and anything that is not a colour or a size in range is refused. They apply to lower thirds,
banners, tickers, countdowns and the social and comment cards (not to image and design overlays,
whose colours are their own). A bigger `text_scale` makes the ticker's strip taller, and the other
boxes grow around their words.
