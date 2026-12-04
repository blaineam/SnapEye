# Studio UI

The interface of Studio mode: `crates/snapeye-app/ui/studio/`. One page, used by the app window
and (served at `/studio/`) by a paired phone or tablet.

## Architecture

- `studio.js`: tabs, hotkeys, banners; renders a view only when what it shows changes and patches
  fast values (meters, countdowns) in place.
- `views.js`: one module section per screen. Every action is `engine.press(id, arg)`.
- `transports.js`: three engines with one shape (`state()`, `press`, `setOption`, `subscribe`): the
  Tauri command `studio_dispatch`, HTTP `/api/studio` (phone), and the **fake engine**.
- `protocol.js`: adapts the wire format of `STUDIO-PROTOCOL.md` (a `StateView`) to the page's
  richer snapshot and maps the page's actions to control ids. What the engine does not have yet is
  empty, and pressing it says "The Studio engine doesn't have this yet".
- `fake-engine.js`: deterministic stand-in with a manual clock (a pretend service with who-speaks-when,
  director rules, standby with confirm and undo, edit list, exports). It defines the snapshot the
  page needs and is the spec for what the real engine must grow into (scene and layer editing,
  plugin chains, edit-list editing, stream keys, speaking levels, hold countdown, backup status).

## Chroma key presses (page to engine)

Layer state carries `chroma` (`on`, `keyer`: builtin | neural | external, `color` [r,g,b], `similarity` 0-0.6,
`smoothness` 0-0.6, `despill` 0-1, `erode` 0-6, `feather` 0-6, `garbage` [x0,y0,x1,y1], `holdout` (-1s = off),
`lightWrap` 0-1, `wrapRadius` 1-6) and `keyers` says which are available. Presses: `chroma_on`,
`chroma_set` (a patch), `chroma_preset` (green|blue), `chroma_pick` (x, y as fractions of the layer's
picture; the engine answers with `pick_key_color`), `chroma_keyer`, `chroma_external` (program path).
All take `{scene, index, ...}`. Over the wire format (`protocol.js`) the surface adds `{"kind":"layer","scene","index","chroma":{...}}` items and one `{"kind":"keyers","keyers":{...}}` item to the StateView, and the presses go through unchanged as `press(id, arg)` (`chroma_external` sends `{program}`). `engine.chroma_press` / `chroma_state` / `keyers_state` in `studio-video` are what the app's surface must expose that way; the app does not host the GPU engine yet. Mattes are fractions of the layer's picture.

## Clean-up presses (page to engine)

Items: `{"kind":"cleanup","channel":<id|"master">,"source":"voice|instrument|music|room|unknown","bypass","frozen","learn":"idle|learning|learned","features":{<id>:{"on","strength":0..1,"working":0..1}},"loudness"?:{"preset":"broadcast|web|podcast","lufs","truePeak"}}`.
Presses (all `{id:<channel>,...}`): `cleanup_feature {feature,on?}`, `cleanup_strength {feature,value}`,
`cleanup_bypass {on?}`, `cleanup_learn`, `cleanup_freeze {on?}`, `cleanup_loudness {preset}` (id "master").

## Captions presses

Item `{"kind":"captions",...}` (see `studio.rs`); presses `captions_on|burn|hide|sidecar|stream`,
`caption_position`, `caption_size`, `captions_delay`, `caption_say` (rehearsal line), `caption_correct {id,text}`.

## Cameras presses

Items `{"kind":"camera","id","name","kind":"uvc|ip|ndi","online","health":{"latencyMs","fps","level":"good|ok|poor|offline"},"controls":{<id>:{"label","min","max","step","value","auto":true|false|null,"unit"}}` (only what the camera reports; ids zoom, focus, exposure, gain, shutter, iris, wb, brightness, contrast, saturation, sharpness, wdr, daynight, flip), `"ptz":{"pan","tilt","moving"}|null`, `"presets":[{"id","name"}]`, `"ip"?:{"address","model","firmware","tls":{"state":"pinned|needs-trust|none","fingerprint"},"credentialsSaved","dashboardUrl"}`, `"shown":{"luma","warm","sat"}`, `"scope":{"luma":[16 bins],"rgb":[r,g,b]}`, `"matchState":"reference|matched|drifted|unmatched"`, `"delta"}`; `{"kind":"match","reference","locked"}`; `{"kind":"discovered","id","name","address","protocol"}`; `{"kind":"iptest","address","ok","model","firmware","latencyMs","tls"|"error"}`.
Presses (`{id,...}`): `cam_set {control, value?|auto?}`, `cam_ptz {dir}` (held) and `cam_ptz_stop`, `cam_preset {action: save|recall|delete, name?|preset}`, `ip_discover`, `ip_test {address,user,password}`, `ip_add {address,user,password,name}` (the password goes in once and is never in state), `ip_remove`, `ip_trust`, `match_reference {id}`, `match_run`, `match_lock {on}`, `match_clear`.

## Presentation presses

One item `{"kind":"presentation","available","enabled","playlist":[{id,kind:"announce|song|scripture|deck|media",name,songId?,slides:[{id,text,notes}]}],"live":{item,slide,cleared:{text,media,props},black},"looks":[{id,name,font,bg,color}],"look","songs":[{id,title,author,ccli,sections:[{id,name,text}],arrangement:[ids]}],"translations":[{id,name}],"outputs":[{id,name,kind:"display|browser|ndi|cast|airplay",on,content:"slides|stage|key",address?,identify?}],"stage":{"elements":[{id,kind:"current|next|notes|clock|timer",rect:[x,y,w,h]}]},"program":{on,mode:"full|lower|luma"},"triggers":[{id,label,item,slide}],"usage":[{item,title,at}],"countdownLeft"?}`.
Also in the presentation item: `autopilot:{armed,status:"disarmed|waiting|listening|paused",position:{item,slide,confidence,why,source:"singers|speaker|you"}|null,undo:{from:{item,slide},until,why}|null,holdMs,holdTotal,sensitivity:{lyrics,scripture,points},test:{recording,advances,results:[{at,confidence,why,event,advanced,to}]}|null,notice}`, `roles:[{id,name,lead:{slides,lines},elements:[{id,kind,rect}]}]` (outputs of content "stage" carry `role`), `resources:[{id,kind:"bible|songbook",name}]`, `translations` from the reference files added. Presses: `auto_arm {on}`, `auto_undo`, `auto_resume`, `auto_sensitivity {event,value}`, `auto_test {recording}`, `pres_role_lead {role,slides?,lines?}`, `pres_stage_set {role,elements}`, `pres_resource_add {name}`, `pres_resource_remove id`, and
`pres_enable`, `pres_goto {item,slide}`, `pres_step ±1`, `pres_clear text|media|props|all|black`, `pres_slide_edit {item,slide,text}`, `pres_item_remove id`, `pres_item_move {index,by}`, `pres_announce_add text`, `pres_import {name}`, `pres_song_save song`, `pres_song_add id`, `pres_scripture_add {ref,translation}`, `pres_look_apply id`, `pres_look_save {name,font,bg,color}`, `pres_output {id,on?,content?}`, `pres_identify id` / `pres_identify_stop`, `pres_stage_set elements`, `pres_program {on?,mode?}`, `pres_trigger id`, `pres_countdown seconds`.

## Layouts presses

Follows `STUDIO-PROTOCOL.md` "Layouts". The page additionally needs: `layout` items carrying `tiles:[{slot,rect:{x,y,w,h},z,style:{border:{width,color}|null,corner_radius,shadow,label,highlight_speaking,mirror,crop:[l,t,r,b],zoom}}]` and `custom`; items `{"kind":"scene_layout","scene","layout","slots":{slot:source}}`; presses `layout_save {id?,name,tiles}` (id = update a custom layout, none = new), `layout_delete id`, `layout_assign {scene,slot,source|null}`, `layout_clear`, `cue_layout {index,layout|null}`; options `layout_ms`, `layout_easing`; `auto_layout`, `auto_layout_resume`.

## Virtual camera presses

Item `{"kind":"vcam","available","enabled","state":"off|serving|...","source":"program|preview|layout|slides","layout","format":"1280x720@30","formats":[[id,label]],"mirror","flip","capabilityText","approval":bool,"mic":{"mode":"switch|cable","on"?,"cable":{"found","name"}?,"guidance"}}`. Presses `vcam_on`, `vcam_source {source,layout?}`, `vcam_format id`, `vcam_mirror`, `vcam_flip`, `vmic_on`.

## Principles in the UI

Every automatic action has a visible indicator (Auto pill, "Last change: Auto-director: why",
standby banner with countdown) and a manual override (a cut pauses the director with a countdown
and Resume now; Cancel and Undo for standby). Keyboard first (Enter, C, 1-9, Space, B, Shift+S,
Alt+1-9), 44 px touch targets on the remote, `prefers-reduced-motion`, light and dark, no yellow.

## Tests

`cd web-tests && npm run studio` (Chromium; set `CHROMIUM_PATH` locally). Screens land in
`web-tests/studio/shots/`. On Windows `scripts/ci/windows-app.ps1` opens Studio with `--studio`.

## Still to do

Wire what the real engine lacks (see the list above); compositor frames in the monitors; Start Menu
entry and start-at-login with a saved show; pixel-diff gate for the baselines; Firefox and WebKit legs.


## Media (video and sound files played on cue)

The Media tab appears when the engine reports clips. The page speaks this shape (proposed to the core worker; the fake engine implements it):

- State: one item per clip, `{kind:"clip", id, name, path, durationMs, hasVideo, hasAudio, width, height, thumb (data URI or empty), sceneId (null until the clip has a scene), state: idle|playing|paused|ended|error, positionMs, loop, volume (0..1.5), playOnTake, onEnd: "hold"|"black"|"next"|"scene:<id>", error}`; cues may carry `media: {op, clip}`.
- Presses: `media_import {path}`, `media_remove id`, `media_scene id` (make a full-canvas scene for the clip), `media_play id`, `media_pause id`, `media_stop id`, `media_restart id`, `media_seek {id, ms}`, `media_set {id, loop?, volume?, playOnTake?, onEnd?}`, `cue_media {index, op: play|pause|stop|restart|null, clip}`.
- Keys: a bindable `media_toggle:<id>` per clip (play or pause).
- Refusals are plain words: not a media file, already in the pool, on air so it can't be removed.
