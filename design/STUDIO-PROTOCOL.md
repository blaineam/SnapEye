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

The phone remote (`snapeye-remote`) serves `GET /api/state` and `POST /api/press {"id"}` today.
Carrying `arg`, `set_option` and `now` over it is a small extension still to do; until then a
remote can press ids but not pass arguments.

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

Options: `transition` (`cut`, `fade`, `dip`, `slide`, `wipe`) and `duration_ms`.

Automatic parts (`studio_auto::AutoStudio`, adds to the above): `auto` (director on or off),
`auto_resume` (hand control back to the director now), `voice_cancel` (stop a pending spoken
standby or resume). Option `pace` (0 calm to 100 lively). A manual cut holds the director off
for the override time; pressing `auto_resume` ends that early.

Mixer (`studio_audio::Mixer`): `mute:<channel>`, `solo:<channel>`, `mutebus:<bus>`; options
`gain:<channel>` (dB), `pan:<channel>` (-100 to 100), `busgain:<bus>` (dB).

Cameras (`studio_camera::surface::CameraRig`, merged like the mixer; `arg` is an object that
carries the camera `id`): `cam_set` (`{control, value | auto}`), `cam_ptz` (`{dir, speed?}` with
`dir` one of up, down, left, right, the four diagonals or home, or `{zoom: -1..1}`), `cam_ptz_stop`,
`cam_preset` (`{action: save | recall | delete, name | preset}`), `match_reference` (`{id}`),
`match_run`, `match_lock` (`{on}`), `match_clear`. State items have kind `camera` and `match`
(shape in `design/STUDIO-UI.md`). Scene-to-shot lists belong in the project's `extensions`.

Following the scenes: `Studio::take_scene_changes()` returns, once, every scene that went to the
program or the preview since the last call (`SceneChange {at, scene, target, origin}`; the program
swap a take does to the preview is not reported). The host calls it after each tick or press and
tells whatever follows scenes, for example `CameraRig::recall_scene(scene)` for a program change.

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

## Files

All JSON, versioned, readable by the browser build and the apps alike.

- **Project** (`studio_core::Project`, `"version": 2`): canvas, frame rate, sources, scenes
  (layers with transform, opacity and optional luma key), title templates, the rundown and the
  default transition. Other crates keep their own sections under `extensions` and the loader
  preserves them. Older files are migrated on load (version 1 is understood); a newer file than
  the app knows is refused rather than guessed at.
- **Edit list** (`studio_core::EditList`, `"version": 1`): every switch of the program with its
  time (microseconds from the start of the recording, the same clock as the ISO files), the
  scene, the source it is credited to, the transition into it and who decided it (`manual`,
  `auto`, `cue`, `voice`).
- **Activity** (`studio_auto::Activity`): who spoke when, per microphone, as
  `{"mics": {"mic": [[start_us, end_us], …]}}`. Used to replay a past service through the
  auto-director.
- **Grammar** (`studio_auto::Grammar`): attention word, phrases with their actions, confidence
  and similarity thresholds, cancel window.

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
