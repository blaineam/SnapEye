# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow SemVer.

## [Unreleased]

- Studio media: the `gst-launch-1.0` clip and source decoders no longer outlive SnapEye. Each live decoder is recorded and killed by an exit hook when the process exits, and on Linux it also dies with its parent. (A decoder left behind after a hard kill on macOS still ends only when its pipe closes.)

- Release day runbook (`design/RELEASE-RUNBOOK.md`) and per-store release notes (`design/store-notes/`, tested); Play's beta notes now come from the Play text, not the first 500 characters of the changelog.

- Studio: the pause card in the model (`pause_card_set`: message, logo, countdown; `Studio::pause_card()`), `pause` makes a pause-card scene when nothing is set, `builtin_scene_add` for the pause-card and audio-only scenes (`SourceKind::Generated`). Pending wave.
- Studio: per-output formats (`output_format_set`, `output_format_clear`; vertical, square, portrait or a size, cut by centre, a rectangle or following a source or the top layer; saved in the project and presets) and thumbnail requests for the source strip (`thumbnails_watch`, versions in the state). Pending wave.
- Studio media: clip decoder health. `Studio::set_clip_health` / press `clip_health`: a clip waits in `preparing` until its decoder is ready (no wall-speed play with a frozen picture), a failed clip goes to `error` with the reason and falls back per its `on_end`. Pending wave.
- Studio: the overlay library (lower thirds, banners, tickers, countdowns, social handles, images, comments; presets, animations, holds, per-output, cue action, recorded in the edit list), guests (waiting, ready, live, muted; green-room preview; host cues for the transport) and a comments feed (pin, hide, ban, show on screen). Pending wave.
- Studio: shows and scheduling (`show_*`, calendar file), presets (`preset_*`), pause (`pause`, `pause_set`; a paused recording skips the pause), pre-flight checks (`preflight_inputs` and a `preflight` state item), neutral words in engine tests and docs with a lint test. Pending wave.
- Studio: rundown authoring through presses: `cue_add`, `cue_remove`, `cue_move`, `cue_rename`, `cue_set_actions`, `rundown_new`, `rundown_save`, `rundown_load`, `rundown_delete`, `rundown_undo`, `rundown_redo`, a `host` cue action for camera, audio, stream and NDI commands, cue state items with their actions, named rundowns saved in the project. Pending wave.
- Studio: the bug (a corner brand mark over the program): up to two project-level marks with anchor, margin, size, opacity, fades, safe areas, per-output switches (stream, recording, virtual camera, NDI, SRT, preview), only-while-live, presses `bug_set`, `bug_enable`, `bug_clear`, a `bug` cue action, Ctrl+B, and `bug_events` in the edit list. The compositor and the window are the video and UI workers'. Pending wave.
- Studio media: adopted the Studio window's names. `media_import {path, ...}` makes the clip, `media_scene`, `media_set {loop, volume, playOnTake, onEnd}`, `cue_media`, `media_toggle:<id>`, `media_seek {ms}`, `clip` state items in milliseconds (with the microsecond fields), volume up to 1.5, `onEnd` `scene:<id>`. Pending wave.
- Studio: media clips. A video file with its sound plays on a cue: a media pool (`media_import`, `media_remove`), clip sources (loop, start/end, volume, sound, on end: hold, black, previous scene or next cue, play on take), presses `media_play`, `media_pause`, `media_stop`, `media_restart`, `media_seek`, `media_set_volume`, `media_toggle`, `media_clip_add`, a `media` cue action, clip state items and events, Ctrl+P, Ctrl+Shift+P and Ctrl+. keys, clip plays recorded in the edit list (`media_events`, in the EDL and FCPXML, kept by ripple delete). The picture, the mixer input and the window are the video, audio and UI workers'. Pending wave.
- Studio editor: ripple delete (`edit:delete_range {from_us, to_us}`, `EditSession::delete_range`). Takes a stretch of program time out of the middle: later cuts, layout/speaking changes and titles move earlier, titles overlapping it are shortened, undo restores the length. The list records the stretches in `removed`, and `EditSession::kept_ranges()` / `EditList::kept_ranges(source_end)` gives the kept stretches of the recording for the re-render. Covered by editing tests incl. random sequences; pending wave.
- Browser guest page (`docs/app/guest/`) for "invite a guest by link": name, permissions explained, self-view with device pickers, green room, mute, camera off, leave, rejoin with a new invite; the answer code can carry the guest's name.
- Release pipeline: the draft release and candidate assembly are scripts with tests against a fake `gh` (publishing is impossible from them); App Store Connect steps are pinned to the SnapEye Studio record and add builds to the internal TestFlight groups; every store job now also checks that the run is live.

### Changed
- Linux mic clean-up check: records 12 s, leaves out the first 3 s (settling) and asks for 14 dB; it prints the hiss level second by second (cleaned/plain) so a failing run shows when the level was lost. A new test runs the same speech-over-hiss source through real GStreamer and the feeder: 18 dB lower in every run, measured the way the job does (AAC, ffmpeg highpass 4 kHz: plain -38.2, cleaned -55.3).
- Quick-mode microphone clean-up reduces noise harder (noise strength 0.6 to 0.9, floor about -22 dB instead of -17): the Linux recording check had only about 2 dB of margin on the ARM runner (8.2 dB against 10 asked, x64 11.8). Offline the same hiss test now measures about 14.5 dB, speech-first and rumble results unchanged.
- Noise clean-up starts at its working point: the noise estimate begins from the average of the first 300 ms (at the level the follower settles to) instead of diving far below the real floor and taking seconds to climb back. Hiss above 4 kHz is cut 10 dB or more from the first second (was about 5 dB over a 10 s recording); the Linux recording job now uses speech-like bursts (a steady tone is rightly taken for noise) and asks for 10 dB.
- Licence is now AGPL-3.0-or-later (was GPL-3.0-or-later), matching the owner's other open-source
  projects. Contributions come with a grant so the owner can also distribute on app stores.
- Browser camera page is now the phone side of Studio pairing: paste or scan the code (vendored jsQR, Apache-2.0), H.264 preferred, answer as text and QR (vendored qrcode-generator, MIT), Disconnect and reconnect with a new code.

### Added
- Words lint in the web tests: `words.test.mjs` checks everything under `docs/` against the shared `design/forbidden-words.txt`; the guest and Studio tests use the same list. The guest page now clears its code and mailbox slot when a call ends.
- iOS and iPadOS: video clips in Studio (import from Files and Photos, clip scenes, transport, seek and volume), with `MediaProbe` and `TestClip` in SnapEyeKit.- Studio can play a video file's sound on a cue: `Engine::add_clip` and the `clip_*` transport (play, pause, seek, loop, volume, mute, trim, state), mic ducking under a clip, in the program mix and recording.
- Studio streaming from the host: destinations (RTMP(S), SRT, WHIP) with their own size and bitrate, keys in the credential store only, local MP4 backup, reconnect, per-destination state, and the show marked live while streaming (`studio-io::broadcast`, host stream surface).
- Studio can play a video file's sound on a cue: `Engine::add_clip` and the `clip_*` transport (play, pause, seek, loop, volume, mute, trim, state), mic ducking under a clip, in the program mix and recording.
- Studio recordings can carry sound: `Engine::start_audio_recording` sends the program mix (before the program delay, matching the live picture) and each dry input to `studio_audio::track::AudioSink`s as timestamped PCM, gap-free (silence fills a stalled device, overlap is trimmed, time zero is the recording start); the MP4 writers in studio-video encode and mux it.
- Studio: `source_add` and `source_remove` presses (and `Studio::add_source_scene`, `add_source`, `remove_source`) bring a pushed source such as a phone camera into a running show and take it out cleanly.
- iOS and iPadOS: native SwiftUI Studio tab ("light setup") over the shared engine: scenes, take and cut, program and preview pictures, mixer with microphone clean-up, record, cues, titles and the autopilot. The typed protocol client (`StudioClient`, `StudioModel`) and the views (`StudioView`) are in SnapEyeKit.- Studio: `EditSession` edits a finished recording through protocol presses (move, trim, add and delete cuts, add, move and delete title spans, transitions, undo and redo), keeping the edit list valid so the EDL, FCPXML and re-render follow every edit.
- Studio audio: lock-free device run (output callback owns the engine, input through a lock-free ring, control commands between blocks), a program sink with the virtual cable as one (`vcam-out`), VST3 parameters, sample-exact automation recording and replay, and attaching a plugin's editor to a native window.
- Quick-mode "Clean up microphone" now exists on Linux (capture process, clean-up thread, `fdsrc` into the recorder; `snapeye-cli record --clean-mic`) and macOS (the Swift recorder links the Rust engine through `snapeye-micclean-ffi`), with a hissy-microphone check in the Linux recording job and Swift tests.
- Studio cameras on Linux and macOS (`studio_video::gstcamera`, not released): V4L2 cameras on Linux and AVFoundation cameras (including a phone as Continuity Camera) on macOS as Studio video sources, through GStreamer in its own process, with a device list, sizes and frame rates, a test-pattern camera for CI, and `default_cameras()` choosing the right provider per platform.
- One-click "Match cameras" press on the Studio Cameras surface (`match_auto`, not released): picks the camera on air (else the first) as the reference and starts matching; a words lint keeps studio-camera and studio-color free of venue-specific wording.
- Studio audio: streaming 24-bit FLAC multitrack recording (`Format::Flac24`), engine input taps, live spoken standby from a microphone (`LiveStandby`) and live voice activity for the auto-director (`LiveActivity`); `[unk]` noise marks around a spoken phrase no longer block it, and look-alike phrases in the standby grammar catch near misses.
- Studio clean-up: the app drives the real chains through the shared `CleanRig` surface (stereo master clean-up), a closed acoustic-loop test for the feedback guard, and the quick-mode "Clean up microphone" toolbar option is shown only where the recorder supports it (Windows).
- iOS and iPadOS: Present tab with the system AirPlay route picker and an external-display scene (slide on the TV, controls on the device), plus `PresentationModel`, `SlideSource` and `SlideFrame` in SnapEyeKit; slides are drawn by the shared Rust engine through `StudioHost.xcframework`.- Studio clean-up: the app drives the real chains through the shared `CleanRig` surface (stereo master clean-up), a closed acoustic-loop test for the feedback guard, and the quick-mode "Clean up microphone" toolbar option is shown only where the recorder supports it (Windows).
- Studio I/O gaps closed: a fragmented-MP4 backup writer with recovery of a torn file (`studio-io::mp4`), Stream Deck key labels, ONVIF HTTP Digest sign-in, and a Linux Secret Service store through `secret-tool`; all tested locally, CI wave pending.
- Studio: titles shown while recording are kept in the edit list (`title_events`, `titles_at`) and noted in the EDL and FCPXML; a keyboard cue map (`studio_core::keys`) turns key chords into protocol presses, rebindable as JSON.
- Browser interop test: a real browser's camera page answers the Rust receiver Studio uses for phone and browser sources (`studio-io` example `browser_receiver`, `web-tests/interop.mjs`, CI job `web-interop`); the screenshot test no longer assumes the engine hands back the stand-in screen at exactly 1280x720.
- Studio camera control and colour, second pass (not released): a Linux V4L2 webcam back end (control mapping, automatic switches, pan/tilt/zoom and speeds, tested against a fake driver; real `ioctl` device for Linux), a real serial port for VISCA (termios on macOS and Linux, Windows COM), tested through a pseudo-terminal; fixed the V4L2 white balance control id; Display P3, Rec.2020, PQ and HLG conversions and a hue-keeping gamut compress; scopes rendered to pictures with graticules; side-by-side, split and difference views with CIEDE2000 numbers.
- Automated release pipeline (`design/RELEASE-PIPELINE.md`): a `VERSION` file with `scripts/version.sh` writing and checking every version consumer, semver from Conventional Commits with a release pull request, a tag-triggered `release.yml` (gate, builds for every platform into a draft release, approval environments `release` and `release-promote`, dry-run store steps for Microsoft Store, Google Play, App Store Connect, Flathub), and a single-file Windows installer `SnapEye-Setup-X.Y.Z.exe`. Replaces the `windows-v*` tag trigger.
- Studio engine host moved into its own crate (`studio-host`, no window toolkit) shared by the desktop apps; the tray app keeps only the window and its settings, and the host's protocol tests now run on every system (not released).
- Studio window: keyboard focus (and the caret in a field) now survives a redraw on every tab, so keyboard and screen-reader users keep their place; checked on all 14 tabs (not released).
- Studio: an Autopilot tab to arm and disarm the slide autopilot, see where it thinks the singers or speaker are and how sure it is, undo its last move, set sensitivity, load slides from pasted text and read from a teleprompter view (not released).
- Studio keyboard: keys run controls through the engine's key map (Space takes, Enter goes to the next cue, 1-9 choose the preview), with a Keyboard card in Setup to change, add or remove keys; the note after recording lists anything the recorder could not finish; Record uses the same encoder choice on every system (not released).
- Studio presentation mode (`studio-slides`, `studio-slides-out`, not released): a slide, song and scripture model with a deterministic text and layout engine; PowerPoint (.pptx) import into editable slides, PDF import and a headless-LibreOffice flattened fallback; OpenLyrics and plain-text songs with arrangements and a usage log; no bundled songs or scripture (everything is read from your own slides, or a Bible or songbook file you add), with song sections, repeated choruses and scripture references detected for the autopilot; a stage display that runs ahead of the audience with per-role layouts, playlists, triggers, clear layers, messages and countdown; outputs to selected monitors, stage and key displays, NDI, any browser or smart TV over WebSocket, and Chromecast (CASTV2). AirPlay is documented honestly in `design/STUDIO-AIRPLAY.md`. PowerPoint import also keeps embedded fonts, line and paragraph spacing, text outline and shadow, picture crops, tables, bar/column/line/pie charts, SmartArt drawings and the common entrance/exit animations (played click by click), with a report of what was approximated; motion backgrounds (animated GIF/APNG or a decoded video); emphasis effects and motion paths, paragraph- and word-level builds, per-run outline and shadow, table styles, area/scatter/3-D charts and SmartArt drawn from its data; Chromecast device-authentication check and next-slide preloading for faster changes.
- Studio autopilot (`studio-follow`): slides follow the singers and the speaker. Song tracker (fuzzy/phonetic word model with repeat, skip and reorder tolerance), spoken scripture references, quoted verses, key-point matching with an optional local embedding model (ONNX Runtime, downloaded by the user), teleprompter scrolling, armed/undo/manual-override controller with a status for the UI, stage-view lead scheduling, and a replay test mode. Nothing is bundled: all content comes from the user's own slides or Bible file. `studio-pilot` joins it to the slides show (slide changes with the stage lead, operator triggers as overrides, undo, JSON controls).
- Studio presentation mode (`studio-slides`, `studio-slides-out`, not released): a slide, song and scripture model with a deterministic text and layout engine; PowerPoint (.pptx) import into editable slides, PDF import and a headless-LibreOffice flattened fallback; OpenLyrics and plain-text songs with arrangements and a usage log; built-in public-domain scripture (WEB, KJV, ASV) and your own licensed translations; playlists, triggers, clear layers, messages and countdown; outputs to selected monitors, stage and key displays, NDI, any browser or smart TV over WebSocket, and Chromecast (CASTV2). AirPlay is documented honestly in `design/STUDIO-AIRPLAY.md`. Neutral wording (owner direction 2026-12-03): playlist and slide labels say "Reference", the usage log says "license_number", fixtures and sample text are neutral, and a word lint (`tests/words.rs`) guards the visible strings. Reachable from the real Studio host (`studio_host::present::PresentationSurface`, shares the autopilot's show): import (PowerPoint, PDF, ProPresenter), playlist, songs, reference text, goto/step/clear/edit, looks, countdown, built-in browser, Chromecast scan, NDI and program-layer outputs, stage roles, autopilot state, project save/open; tested through the host. Autopilot rehearsal (`auto_test` on typed words or a WAV, without moving the live show), hold and continue (`auto_hold`, `auto_continue`), lyrics-file import, and screens a shell registers (`register_screen`, C `se_screen_*`); an end-to-end test drives a deck and a lyrics file to the browser audience and stage pictures.
- Studio virtual camera and microphone (`studio-vcam`, `studio-vcam-mf`, `studio-vcam-ffi`, macOS `CameraExtension`, not released, not yet reachable from the Studio window): the program, preview or a chosen output as a webcam for other apps through a shared-memory frame ring with a no-signal card, mirror/flip and a conservative 720p30 default up to 1080p60. Windows uses the Media Foundation virtual camera (Windows 11, a small per-user registered DLL, no driver); macOS a CoreMediaIO camera extension (needs one-time approval); Linux a PipeWire video node or v4l2loopback and a PipeWire/PulseAudio virtual microphone. Windows and macOS microphones go through a virtual audio cable you install (no driver is shipped). Not possible on phones or in the browser. Ring, pixel work, and Linux camera and microphone read-back are tested in CI; macOS approval, Windows read-back on a hosted runner, and meeting apps are manual. See `design/STUDIO-VCAM.md`.
- Studio ProPresenter import (`studio-import-propresenter`, not released): read ProPresenter 7 (`.pro`) and 6 (`.pro6`) documents, `.probundle`/`.pro6x` bundles with their media, `.proplaylist` playlists and whole library folders, keeping groups, arrangements, CCLI data, positioned text with fonts, sizes, colours, outlines and shadows, backgrounds, notes and transitions, with a report of what was preserved, approximated and dropped. Tested against synthetic files only (no real ProPresenter file has been tried); format definitions are our own, derived from MIT-licensed community documentation. See `design/STUDIO-PROPRESENTER.md`.
- Studio camera control and colour matching (`studio-color`, `studio-camera`, not released): control cameras over VISCA (IP and serial), ONVIF, NDI PTZ and the operating system's webcam controls, with smooth eased moves, presets that come with a scene, and a digital zoom fallback; match several cameras to a reference camera (white balance, exposure, contrast, saturation, or a colour chart), adjusting the camera itself first and correcting the rest in the picture, held while a camera is on air; CDL and 3D LUT grades applied in the compositor and the re-render. Tested against protocol simulators and synthetic feeds with known colour errors; no real camera has been tried. See `design/STUDIO-CAMERA.md`.
- Self-tuning audio clean-up (`studio-clean`, not released): our own adaptive DSP as check boxes per feed and on the master: tone balance, level and dynamics, noise reduction, hum removal, gate, de-ess, room reduction, feedback guard, voice/music detection, auto-ducking, mic masking, BS.1770 loudness presets and a true-peak limiter, with Learn, Freeze and A/B bypass. Allocation-free, bit-identical live and offline, hosted in the audio engine as a built-in plug-in beside VST3. Tested by objective measures in CI (loudness, true peak, SNR, intelligibility, hum, sibilance, pumping, stability, latency). Quick mode gets a "Clean up microphone" option for recordings. See `design/STUDIO-CLEAN.md`.
- Studio IP camera settings (not released): adjust cameras configured through a web dashboard from Studio: image settings and PTZ over ONVIF, and vendor HTTP profiles for Axis, Reolink, Dahua/Amcrest, Hikvision and PTZOptics kept as data files, with Basic and Digest sign-in, brand detection, adding cameras from a form, and a descriptor for opening the camera's own dashboard. Tested against simulated cameras; no real camera has been tried.
- Studio IP cameras (`studio-io`, not released): discovery (ONVIF WS-Discovery, SSDP, mDNS), add by address with a connection test, RTSP receive of H.264, H.265 and MJPEG with reconnect and a health indicator, logins in the operating system's credential store, and trust-on-first-use for self-signed camera certificates. Tested against pretend cameras; no real camera has been tried.
- Native macOS app (Swift, SwiftUI and AppKit, `apple/macOS`, not released): menu bar app that mimics and extends
  Apple's Screenshot app. Screen, area and window stills with ScreenCaptureKit, Apple-style names, Desktop, folder
  or clipboard, preview thumbnail, countdown; screen recording up to 60 fps with hardware HEVC/H.264, system audio
  and microphone (one mixed track or two), webcam overlay and a separate full-resolution camera file, the phone as
  a camera (WebRTC receive side) and the phone remote (off by default). Global shortcuts Ctrl+Shift+3/4/5/6/7 work
  sandboxed. Builds as a sandboxed Mac App Store app and a Developer ID app; see `design/RELEASING-MACOS.md`.
  CI (`macos.yml`) tests the capture pipeline, written video files, the remote and parity with the Rust core, and
  runs real ScreenCaptureKit on GitHub's macOS runners.
- Studio captions in the stream (not released): CEA-608 captions embedded in the H.264 video of the stream and its backup, re-sent after a reconnect, and a sequenced retry-safe HTTP caption poster. Tested against a local ingest; not yet against YouTube.
- Studio video engine (`studio-video`, not released): a GPU compositor on wgpu (Metal, Vulkan, Direct3D 12 from one shader) with layers, crops, rotation, opacity, luma and chroma key and cut, fade, dip, slide, wipe and stinger transitions; the program renderer shared by the live show and the re-render; sources (test pattern, colour, images, screens and windows, Windows cameras and capture cards); the 5 to 30 s program delay buffer with a memory bound; ISO and program recording with the edit list, and re-rendering a mix from it; output windows. Tested on software GPU adapters in CI. Also: a caption layer burned into the program and the delayed stream, stinger animations, an independent monitor output, and a chroma keyer (despill, erode, feather, garbage and holdout mattes) with a bring-your-own-keyer pipe hook, and multi-view layouts (picture-in-picture, side-by-side, speaker plus strip, gallery, content plus sidebar) with styled tiles, animated changes logged for the re-render, and auto layout rules.
- Studio audio: a real-time engine (plugin chains per input and per bus, mixer, program delay up to 30 s, multitrack recorder with overdub alignment), a VST3 plugin host that runs each plugin in its own process so a crashing plugin is bypassed and the stream carries on, and spoken standby and resume through Vosk loaded at run time with a model you download. Not released.
- Studio live captions: local speech-to-text turned into readable timed captions (line breaking, reading speed, minimum and maximum time on screen), written as WebVTT and SRT, with a buffer that delays them to match the program. Not released.
- Studio I/O (`studio-io`, not released): NDI in and out by run-time loading with a friendly missing state, an RTMP publisher with a crash-tolerant local backup, reconnect and keyframe resume, stream keys in the OS credential store, phone-connection signalling on the remote server, the Studio remote API, MIDI and Stream Deck control. Tested in CI against fakes and an in-repo ingest; see `design/RELEASE-GATE.md` for what is not yet exercised.
- Studio mode interface (work in progress, not released): `SnapEye.exe --studio` or the tray's
  "Open Studio" opens a Studio window with a setup wizard, a switcher (Preview and Program, cut,
  fade and other transitions, hotkeys, cue advance), a scenes canvas with drag-and-resize and luma
  key controls, titles and lower thirds, a rundown editor, a mixer with plugin chains, an
  auto-director panel (pace, who is speaking, manual override with a countdown, test mode), standby
  by voice with a confirm window and undo, an edit-list editor (move cuts, change shots, re-render,
  export FCPXML and EDL), record and stream panels with an on-air indicator and local-backup status.
  The same page is served to a paired phone at `/studio/`. The engine does not start until Studio
  is opened and stops when its window closes. Tested in Chromium against a fake engine
  (`web-tests/studio`) and against the real engine on Windows (`windows-app.ps1`). A Captions
  panel controls live captions (burn-in, position, size, delay, caption file, stream data, hide now,
  correct a line).
- Windows: replay buffer (keep the last 5 s to 10 min of screen and sound in memory; save with
  Ctrl+Shift+7, the tray, the phone remote or `snapeye replay`), game mode (`record --game-mode` and a
  setting: GPU encoder first, one fixed frame rate, no pointer or webcam, low priority, and a printed
  measure of what the recorder used), recording one program's sound (`--audio-app NAME|PID`, an app
  picker in settings, `snapeye audio-apps`) and a tested GPU-encoder choice with software fallback.
  Live captions while recording (`record --captions`, Settings > Live captions): a local recogniser
  (Vosk, with a model you download) hears the recorded sound, a caption strip shows on your screen
  without being recorded, and `.srt` and `.vtt` files are saved beside the video.
  CI: `.github/workflows/windows-game-capture.yml`.
- Linux: screenshots (X11, and Wayland through the desktop portal or `grim`), the display and
  window lists, the clipboard, global shortcuts (X11 grabs, the GlobalShortcuts portal, or a
  printed "bind this command" hint), video recording through GStreamer with system sound,
  microphone and webcam overlay, the tray app (a normal window on desktops without a tray) and
  packages: .deb, .rpm, AppImage, Flatpak, AUR and a Nix flake. Tested on real X11, Wayland
  (headless Sway) and PipeWire sessions in CI. See `design/RELEASING-LINUX.md`.
- Native iOS and iPadOS app (Swift, SwiftUI, in `apple/iOS`) and the shared `apple/SnapEyeKit` package:
  the phone as a camera and microphone for SnapEye on a computer (scan or paste the link, WebRTC answer
  code to copy, share or scan back), the phone remote (pair by QR or link, buttons from the computer),
  and screen capture (in-app ReplayKit recording with microphone and camera bubble, a whole-screen
  broadcast extension that writes straight to a file, screenshots to Photos). Nothing is uploaded.
  Not released; see `design/RELEASING-IOS.md`. The iOS icon set (light, dark, tinted) is generated from the
  brand master by `apple/scripts/make-ios-icons.sh`.
- Browser client tests on Chromium, Firefox and WebKit: end-to-end flows, service worker and offline, axe
  accessibility in light and dark, keyboard and reduced-motion, phone-sized screens, visual regression
  (baselines made in CI), the shared phone-code vectors, and the remote engine against the real
  `snapeye-remote` server. The page now says why a feature is unavailable, keeps keyboard focus in the
  stage, and passes axe (landmarks and headings, contrast, target sizes, focus rings).
- Android app (Kotlin, Jetpack Compose, `android/`, not released): phone as a camera and microphone over
  WebRTC (same code format as the browser client, kept in step by shared golden vectors), pairing with
  the Windows phone remote and pressing its buttons, screen video and screenshots saved to the
  gallery, nothing uploaded. CI: JVM and Compose tests, emulator tests on API 30 and 35.
- Studio multi-view layouts (logic): picture in picture, side by side, speaker and strip, gallery grids, content and sidebar as slot templates with per-tile style; switching with easing (live, from a cue, or by automatic rules), recorded in the edit list (version 2) and noted in EDL and FCPXML exports. See `design/STUDIO-PROTOCOL.md`.
- Studio engine (logic only, not usable yet): `studio-core` (scenes, transitions, titles, rundown,
  edit list, EDL and FCPXML export, versioned project file, state/press surface), `studio-auto`
  (voice-activity detection, auto-director with look-ahead, keyword spotting, standby/resume state
  machine, recogniser interface) and `studio-audio` (mixer, meters, delay and latency compensation,
  plugin chain description). Built for WebAssembly, iOS and Android as well as the desktops. See
  `design/STUDIO-PROTOCOL.md`.
- VR per-eye capture on Windows (SteamVR, no OBS): `snapeye shot --vr left|right|both` and
  `snapeye record --vr left|right|both` capture exactly what one eye sees, lens-corrected as shown
  in the headset, with the black hidden-area border cropped off. `both` writes two files
  (`name-left-eye`, `name-right-eye`). The tray menu and the toolbar's options panel list the VR
  entries only while SteamVR is running. SnapEye loads `openvr_api.dll` at run time (never
  bundled) and connects as a background application, so it never starts SteamVR or takes the
  headset over; without it, or with SteamVR off or no headset, it says so in plain words. Tested in
  CI against a fake `openvr_api.dll` that serves a known, different, moving picture per eye.
- Windows: mark up a screenshot. The preview after a capture has a Mark up button (also in the
  tray menu, or `SnapEye.exe --markup FILE`): arrows, boxes, ellipses, text, highlight, pixelate
  and blur to hide things, crop, undo and redo; Save writes a copy next to the original (the
  original is never changed), Copy puts it on the clipboard. The pictures are drawn by one
  deterministic rasteriser in `snapeye-core`, tested pixel by pixel.
- Windows: trim a recording. The preview after a recording has a Trim button (also in the tray
  menu, or `SnapEye.exe --trim FILE`, or `snapeye-cli trim`): frame-accurate preview, start and end
  on a timeline marked with keyframes, a saved copy that is instant and lossless when the cut
  starts on a keyframe and a quick re-encode otherwise. Sound stays in step. CI records a clip
  with sound, cuts it both ways and decodes the results.
- Browser client (`docs/app`): screenshots with drag-to-crop; recording with microphone, system
  sound where the browser offers it, a webcam overlay and a separate camera file. Each feature
  appears only where the browser supports it. Tested in a real Chromium in CI.
- Phone as a camera: open a link on a phone and it sends its camera and microphone to the
  computer over WebRTC with no server (a code goes back by hand). Used as the webcam and
  microphone in recordings. Native iOS and Android apps will speak the same codes.
- Windows release workflow: push a `windows-vX.Y.Z` tag for x64 and ARM64 portable zips with
  checksums on a GitHub release, plus an unsigned MSIX bundle for the Microsoft Store (see
  `design/RELEASING.md`). The zip is portable: settings stay beside the program.
- Phone remote (`snapeye-remote`): switch it on in Settings, scan the code with a phone, and a
  page opens with buttons to take a screenshot and start or stop a recording. Off by default; a
  random secret in the link (kept in a cookie after the first visit), a safety header on every
  press, and only the buttons the app lists. The same page and server will drive Studio.
- Audio recording on Windows: system sound (WASAPI loopback) and the default microphone,
  encoded to AAC in the same MP4, on one mixed track or two separate tracks (falling back to
  one mixed track if the MP4 writer refuses two). Each source is kept on the recording clock:
  silent loopback gaps are filled, jitter and overlap are trimmed, a fast device clock is caught
  up. `snapeye record --audio none|system|mic|both [--separate-tracks]`.
- Video recording on Windows (see below), a `probe` tool that decodes recordings and checks
  size, frame spacing, motion, audio tracks, tone, and audio/video sync, and CI scenarios
  including a virtual speaker and microphone.
- Design for VR eye capture (SteamVR left/right eye, lens-corrected) in `design/ARCHITECTURE.md`; not built yet.
- Windows screenshot backend (0.2, in progress): screen, window and region capture
  through Windows.Graphics.Capture, per-display and multi-monitor stitching (including
  displays left of or above the primary), global hotkeys through `RegisterHotKey`.
  Verified in CI on a Windows desktop: full screen, region, window, JPEG, clipboard, display
  scaling at 100/150/175 percent, two displays with the second left of, above, or offset from
  the primary (negative coordinates), and the global hotkeys pressed with real key events.
- `snapeye selftest`: checks capture sizes equal display sizes in physical pixels, that the
  stitched desktop agrees with each display alone, regions across display seams and off a
  display's edge, and the active window. Optional `--expect-*` flags prove the scenario.
- CI scripts (`scripts/ci/`) that change resolution and scale, add a virtual display (driver
  and installer pinned by SHA-256), place it, and press hotkeys.
- `snapeye-output` crate: PNG, JPEG and WebP encoding, Desktop/folder saving with
  Apple-style names that never overwrite, and clipboard copy.
- CLI: `snapeye list`, `snapeye shot` (display, window, region; Desktop, folder,
  clipboard or an exact file) and `snapeye daemon` (screen and active-window hotkeys).
- CI job that takes real screenshots on a Windows runner and uploads them.
- Rust workspace: `snapeye-core` (targets, settings, hotkeys, file naming,
  `CaptureBackend` trait), `snapeye-platform` (placeholder backend),
  `snapeye-cli` (`snapeye doctor`).
- Design docs in `design/`: architecture, platform matrix, roadmap.
- Marketing site in `docs/` (landing, features, download, FAQ), with a checker
  (`scripts/check-site.py`) that keeps it mirrorable under a sub-path.
- Repository security: Dependabot (cargo, actions) with guarded auto-merge,
  CodeQL (Rust and workflows), cargo-deny, dependency review, OpenSSF
  Scorecard, zizmor, secret scanning with push protection, private
  vulnerability reporting, `SECURITY.md`.
- CI on Windows, Linux x64 and arm64, macOS, plus an MSRV (1.92, the Tauri app needs it) check.
