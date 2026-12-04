# SnapEye Studio (design)

A free, open-source production tool for churches, small studios and solo creators: mix
several cameras and screens, switch between them cleanly, clean up the sound with the plugins you
already own, and record or stream the result. It aims to be easier to set up than OBS and to
cover the same ground as Ecamm Live, with a **pre-recorded and edit-afterwards workflow as
first-class as going live**.

Studio is a **mode of SnapEye, not a separate app**: one download, one install, one Store
listing. SnapEye has two modes:

- **Quick mode** (the default): the invisible tray app. Screenshots, screen recording, webcam
  overlay. Light on memory and processor, nothing running that you did not ask for.
- **Studio mode**: a full broadcast workspace (sources, scenes, switcher, mixer, rundown, stream).
  Opened from the tray ("Open Studio"), from the Start menu, or with `SnapEye.exe --studio`. A
  broadcast computer can be set to start straight into Studio at login, optionally with a saved
  show loaded, and can still be driven from the phone remote.

The two share settings, shortcuts, the recorder and encoders, the phone remote and the installer.
Studio's engine (the `studio-*` crates) is not started until Studio mode is opened, so quick mode
pays nothing for it: no threads, no GPU compositor, no audio graph. Leaving Studio returns the
app to the tray. Quick captures still work while Studio is open (Studio can also record its own
screen sources).


## Principles

- Setup in minutes: pick sources, pick a layout, press record. No scene-collection archaeology.
- Local and private: no accounts, no cloud, no telemetry. Speech recognition runs on the machine.
- Never surprise the audience: every automatic decision has a safe default, a visible indicator
  and a manual override.
- Record first, decide later: every source is kept as its own file, plus a log of every switch,
  so a mix can be changed after the fact.
- Open formats out (MP4, WAV/FLAC, FCPXML/EDL, plain JSON for scenes and rundowns).

## What the request maps to

| Wish | Approach | Notes and risks |
|---|---|---|
| Mix several cameras, switch between them | Sources (camera, capture card, screen, window, NDI, image/media, text) composed into scenes on the GPU; Preview and Program like a switcher | Capture cards are just cameras to the OS (Media Foundation), so they come for free |
| NDI cameras | Load the NDI runtime at run time; do not bundle it | NDI's SDK is royalty-free and its headers are MIT, and NDI's docs anticipate open-source projects using dynamic loading, but the binary has its own terms and the GPL community has disputed bundling it. Ask NDI licensing before shipping |
| Edit a mix or the timing of switches | Record every source as an "ISO" file and the switches as an edit list (JSON). A small editor moves cuts, changes shots and re-renders; export to FCPXML/EDL for Resolve and Premiere | The editor reuses the live compositor, so the render looks identical |
| Sound plugins (Sonible and others) | A VST3 host: plugin chains per input and on the master bus, running in a separate process so a crashing plugin can't take down the stream | The VST3 SDK has been MIT-licensed since 3.8 (October 2025), so hosting is open to us. Sonible's smart:EQ, smart:comp and similar are VST3 and load in any host; their licences activate per machine and stay the user's own. Audio Units (built-in Apple effects and AUv3 plug-ins) are hosted on macOS by `studio-au` through the same chain interface, with parameters and automation. AAX is Pro Tools-only |
| Music recording | Multitrack audio: one WAV/FLAC per input, monitoring with plugin chains, overdubs | WASAPI on Windows, CoreAudio on macOS, ALSA on Linux, through `cpal`. **ASIO is intentionally not included:** no CI runner can exercise a driver, so it would ship untested. (cpal has no WASAPI exclusive mode either; shared mode is what is tested.) |
| Live-event workflow: slides plus a capture-card camera, black made transparent | A luma key ("black to transparent") effect on the slides source; the program feed is separate from what the monitor screens show, with a window per output | The slides desktop can stay a normal desktop. The key runs on the GPU |
| Cue controls | A rundown: an ordered list of cues (scene, camera, title, music bed, standby), advanced with a key, MIDI, Stream Deck, or a phone browser page on the local network | The same cues can run on a timer for scripted shows |
| Title banners, transitions, effects | Lower thirds and titles as small HTML/CSS templates with fill-in fields (name, role), animated in and out; transitions: cut, fade, dip to colour, slide, wipe, stinger (video with alpha) | HTML rendering reuses the webview already in the app |
| Switch cameras by who is talking, smoothly | Auto-director (below) | The hard part is not disorienting viewers |
| Lag behind real time so it can choose better | A deliberate delay of the program (audio and video together), 5 to 30 seconds. The director sees the present while the viewer sees the past, so it can choose each 5 to 10 second block with knowledge of what is about to happen | Costs memory: every source is held for the delay length, compressed in hardware |
| "Please stand by" on a spoken phrase, resume on another | Always-listening local speech recognition for configurable phrases | Below |
| Stream to YouTube | RTMP(S) out with a hardware H.264 encoder and AAC; SRT and WHIP later; keys held in the OS credential store | Always record the program locally at the same time as a backup |

## Auto-director

Goal: choose the camera by who is speaking and how fast, without whiplash.

- **Inputs.** Each person on their own microphone makes this simple and reliable: a voice-activity
  level per mic with hysteresis. One shared microphone needs speaker identification, which is
  harder and comes later; a face and mouth-movement signal from the cameras can sharpen either.
- **Rules a viewer finds natural.** Minimum shot length (about 4 seconds), a cool-down before
  returning to a shot, a wide shot when several people talk at once or nobody does, and a
  preference for the camera that has been cut to least recently, so it doesn't ping-pong.
- **Look-ahead.** Because the program is delayed, the director scores the next 5 to 10 seconds
  per camera (who spoke how much, how often the speaker changed) and commits to a shot for that
  block, switching on a natural pause rather than mid-word.
- **Manual always wins.** A human cut overrides the director for a set time, then it resumes.
- **Tuning.** A "pace" slider from calm to lively, and a test mode that replays a recording so the
  rules can be tried on a past service.

## "Please stand by" by voice

- A small speech recogniser listens (to the program, or to a dedicated control microphone) for
  phrases the user configures, such as "cut the feed" and "we're back".
- Recognition of a handful of known phrases is far easier and more reliable than free dictation:
  grammar-limited recognition (Vosk) or a small whisper.cpp model, both permissively licensed and
  fully offline. Avoid Porcupine (proprietary) and openWakeWord's pre-trained models (their
  licence is non-commercial); a custom phrase would need training there anyway.
- **Safety.** An attention word first ("Studio, cut the feed"), a confidence threshold, an on-screen
  confirmation that can be cancelled, and the delay buffer gives a second to undo before it airs.
  Going to standby switches to a standby scene, can duck the microphones, and plays a music bed;
  resuming returns to the scene that was on.

## Live captioning (owner idea, 2026-12-02)

Local, offline speech-to-text turned into captions: for a church stream or a studio show, and for
ordinary recordings in quick mode. It reuses the recogniser interface that standby-by-voice uses
(Vosk or whisper.cpp loaded dynamically with a model the user downloads; no cloud service, nothing
leaves the device). Outputs: a caption overlay burned into the program (styled, positioned, with
a short look-ahead from the program delay so captions line up with speech), a WebVTT/SRT sidecar
file per recording, and caption data sent to the stream (CEA-608/708 in the video, or YouTube's
caption ingest). Quick mode shows a floating caption window while recording and saves the sidecar.
Accessibility is the point: captions are on by default for Studio's stream when a model is present,
and every automatic caption has a way to hide or correct it.

## Chroma key and background removal (owner idea, 2026-12-02)

Clean green-screen keying and background removal for any camera source, live and in the edit
re-render. Three layers, so it always works and gets better where the machine allows:

1. **Built-in keyer (always available, real time, our own code).** Key in a chroma space (not
   RGB distance), soft matte with adjustable tolerance and softness, spill suppression (despill),
   edge erode/feather, garbage and holdout mattes, a colour picker for the screen, and light
   wrap. Runs in the wgpu compositor, deterministic, golden-image tested.
2. **Optional neural matting with a permissively licensed model** (candidates to verify before
   choosing: MODNet, Apache-2.0; BackgroundMattingV2, MIT; Robust Video Matting, GPL-3.0, which is
   compatible with AGPL but check the weights' terms). Runs through ONNX Runtime (MIT) on the GPU
   where present, with the model downloaded by the user, never bundled; gives background removal
   without a green screen and cleaner hair and edges with one.
3. **Bring your own keyer.** A documented external-process hook (frames in, alpha and foreground
   out over a pipe or shared memory) so a user can plug in a heavier tool they install themselves.

**CorridorKey (Corridor Digital, released March 2026) cannot be bundled.** It is a neural green
screen keyer that reconstructs clean foreground colour and a linear alpha, but its licence is CC
BY-NC-SA 4.0 with Corridor's own terms: non-commercial, share-alike, not OSI-approved, and not
compatible with distributing SnapEye under AGPL or on the app stores. (Corridor licenses it
commercially through Beeble.) It also needs a rough alpha hint and a capable GPU, so it suits
offline re-render better than live streaming. What we can do: support it through layer 3 when a
user has installed it themselves under its own terms, and say so plainly in the app; never ship
its code or weights. Read its LICENSE before any change to this position. **Decided by the owner, 2026-12-02: hook only;
no commercial licence will be sought.**

## Self-tuning audio clean-up (owner idea, 2026-12-02)

Our own adaptive audio processing, as check boxes: tick what you want on a microphone, a camera's
sound, a music feed or the master, and it tunes itself live to the audio it is assigned to. No
knobs required, a Learn button for a first pass, and the plugin route (VST3 chains, for example
Sonible's commercial plug-ins that a church already owns) stays available beside it. These are our own
algorithms built from published techniques; we do not copy any vendor's code or models.

Per-feed check boxes (each has a visible "working" meter showing what it is doing, a bypass for A/B,
and a strength control that defaults to a sensible value):
- **Tone balance**: running-spectrum analysis against a target curve for the detected source type
  (voice, instrument, music, room), with narrow cuts where a feed has resonances or masks another
  voice, bounded and smoothed so it never "breathes".
- **Level and dynamics**: loudness-aware leveller plus a self-adjusting compressor (threshold, ratio and
  release follow the feed's level distribution and crest factor).
- **Noise reduction**, **hum removal** (auto-detected mains and harmonics), **gate/expander** that follows
  the noise floor, **de-ess**, **room/reverb reduction**, **feedback guard**.
- **Voice or music detection** switches the profile; **auto-ducking** lowers music under speech; a
  mic-to-mic **masking** pass keeps simultaneous speakers clear.
- **Master**: loudness target (broadcast, web, podcast presets by LUFS), true-peak limiter, and a master
  tone check; always last in the chain.

Rules: real-time and allocation-free on the audio thread, latency reported and compensated with the
other feeds, every change rate-limited, nothing runs on a feed that is silent, a freeze button holds
the learned settings, and the same engine runs offline in the edit-list re-render so a mix sounds the
same afterwards. Candidate building blocks to licence-check before use: RNNoise or nnnoiseless
(BSD-3), DeepFilterNet (MIT/Apache-2.0), WebRTC audio processing (BSD-3: noise suppression, gain
control, echo cancellation), the `ebur128` crate (MIT) for BS.1770 loudness and true peak.

## Camera control and colour matching (owner idea, 2026-12-02)

Studio drives the cameras themselves and makes several different cameras look like one set.

**Camera control** (per camera, live, with presets that recall instantly): optical zoom, pan and tilt,
focus (auto and manual), exposure, gain/ISO, shutter, iris, white balance, brightness, contrast,
saturation. Routes, each hidden when a camera does not offer it (the opportunistic-features rule):
UVC controls through the operating system (Media Foundation `IAMCameraControl` and `IAMVideoProcAmp` on
Windows, AVFoundation on Apple, V4L2 on Linux), **VISCA** over IP and serial for broadcast PTZ cameras,
**ONVIF** and **NDI PTZ** control for network cameras, and digital zoom/crop in the compositor as the
fallback when no optical control exists. Smooth moves (speed-limited zoom and PTZ with ease in/out),
position presets per scene, and a cue can recall a camera preset together with the scene.

**Colour matching**: pick a reference camera and every other feed is corrected toward it, so skin
tones, whites and exposure look cohesive in the program. Methods, in order of preference: (1) automatic
statistical match (white balance from neutral-area detection, exposure and contrast from the luma
histogram, saturation and a per-channel curve from the colour distribution of the same scene);
(2) a one-shot chart match using a colour chart (ColorChecker-style) held in view of each camera, solving
a 3x3 colour matrix plus curves; (3) manual lift/gamma/gain with scopes (waveform, vectorscope,
histogram, RGB parade) and a split or side-by-side comparison. Output as a CDL or 3D LUT applied in the
compositor (live) and in the edit-list re-render (so the final mix matches). Where the camera accepts
hardware control, the match first tries white balance and exposure on the camera itself (cleaner than
fixing it afterwards) and only corrects the remainder in software, with a lock so the match does not drift
while it is on air.

## IP cameras with a web dashboard (owner idea, 2026-12-02)

Interpreted as: cameras on the network whose settings live in their own web dashboard (PTZ and
broadcast cameras, security-style cameras, many "pro webcams"). Studio treats them as first-class
sources and lets you adjust them from Studio, so nobody has to switch to the camera's own page.

- **Find and add**: automatic discovery (ONVIF WS-Discovery, mDNS/Bonjour, SSDP, NDI discovery) plus
  adding by address, with test-connection, model/firmware read-back and credentials kept in the OS
  credential store (never in project files or logs). Self-signed camera certificates are handled with an
  explicit trust-on-first-use prompt and pinning.
- **Video in**: RTSP (H.264, H.265, MJPEG, with RTP over UDP/TCP/interleaved and low-latency settings),
  plus RTMP/SRT/HLS where a camera offers them, plus NDI. Reconnect with backoff, a visible latency and
  health indicator, and the same timestamps and ISO recording as any source.
- **Adjust from Studio**: image settings (exposure, gain, shutter, iris, white balance, brightness,
  contrast, saturation, sharpness, WDR, day/night, flip) and PTZ/zoom/focus presets through ONVIF
  (Media, Imaging, PTZ services) first, then documented vendor HTTP APIs where ONVIF falls short (for
  example Axis VAPIX, Reolink, Dahua/Amcrest CGI, Hikvision ISAPI, PTZOptics), implemented as small
  profile files so adding a brand is data plus tests. Each control appears only if the camera reports it.
- **Dashboard fallback**: an in-app panel that opens the camera's own web dashboard (embedded web view,
  credentials handed over from the credential store) for anything we do not model.
- **Colour match** and **presets** from the camera-control section apply to these cameras like any other.

## Presentation mode: slides, songs and screens (owner idea, 2026-12-02)

For a organisation or any event that would otherwise need ProPresenter: Studio can run the whole presentation.
Import a deck, build a service from slides, songs, reference text and media, and send it to the screens in the
room and to network displays, in step with the camera switching and the rundown. Optional: a user who
only wants the cameras never sees it.

- **Import, formatting preserved (owner: ideal)**: PowerPoint (.pptx) parsed from its open file format into
  our own slide model, keeping the author's formatting by default: element positions and sizes, fonts,
  sizes, weights, colours, outlines and shadows, paragraph and line spacing, bullets, text boxes with their
  auto-fit behaviour, shapes and gradients, pictures with crop and effects, backgrounds, theme colours
  and fonts from the master, speaker notes, slide order and basic transitions. Embedded fonts are used when
  the file carries them; a missing font is reported with a metric-compatible substitute chosen, never
  silently. The model is a layout model (positioned elements), not just reflowable text, so slides look
  like the original and can still be restyled or reflowed on request (for example a lyrics style for all
  song slides); a flattened-image fallback through a headless
  LibreOffice run (MPL-2.0, used as a separate program) for anything the parser cannot draw faithfully;
  PDF import; Keynote and Google Slides via their PPTX/PDF export (stated honestly in the UI).
- **No bundled content (owner decision, 2026-12-02)**: SnapEye ships no songs, no lyrics and no reference text
  text. Everything is parsed from the user's own decks and files (lyrics from song slides, verses from
  reference slides, key points from slide text and notes), so there is nothing to license on our side and
  nothing to keep current. An optional "add a Bible or songbook file" lets a user bring their own text
  for references that are not on a prepared slide.
- **ProPresenter library import** (so a organisation can move over): ProPresenter 7 documents (`.pro`, the
  protobuf format), ProPresenter 6 (`.pro6`, XML), exported bundles (`.probundle`, with their media) and
  playlists, read from files the user has (no ProPresenter install needed), mapped into the same slide
  model with groups/arrangements, backgrounds, media references, fonts and text styling, licence-number metadata,
  and cues/macros listed in an import report as not carried over where we have no equivalent. Format
  knowledge must come from openly licensed community documentation or protobuf definitions with licences
  checked (never from ProPresenter's own software or proprietary files we are not entitled to), and the
  importer reads only the user's own files. Each import ends with a report of what was preserved,
  approximated and dropped.
- **Content**: song library with lyrics sections and arrangements (verse/chorus order), licence-number-friendly
  metadata and a usage log the user can report from (SnapEye does not hold any licence for the user),
  reference text, announcements, countdown and clock, lower thirds, backgrounds and motion
  loops, video and audio cues, props and messages.
- **Outputs**, each chosen per output and hidden when the platform cannot do it: **physical displays**
  (a borderless full-screen window on each selected monitor, with a live preview and identify), **stage
  or confidence display** (current and next slide, notes, timer) on its own output, **alpha/key output**
  for lower thirds over camera, **NDI** out, **any browser or smart TV** at a local address (a web page
  that follows the show over WebSocket: the universal fallback and the easiest way to reach tablets,
  smart TVs and streaming sticks), **Chromecast** (Google Cast CASTV2 protocol, sending the slides as
  images or a local low-latency HLS stream to the default media receiver), **AirPlay** (native system
  APIs on Apple platforms; on Windows and Linux only where a receiver and an open protocol path exist,
  to be researched and reported honestly), and **Miracast/wireless displays** where the OS presents them
  as ordinary monitors.
- **Running it**: triggers with keyboard, clicker, phone remote, MIDI, Stream Deck; groups and
  playlists; "looks" (a saved arrangement of backgrounds, fonts and screens); live edit of a slide; clear
  layers (text, media, props, all); the presentation output can be composited into the program feed as
  a layer (organisation livestream with lyrics or a luma-keyed deck) and driven by the rundown cues.

## Autopilot: follow the singers and the speaker (owner idea, 2026-12-02)

Once an event is loaded it can run itself, like an automatic teleprompter: the slides follow whatever
the people on stage actually do, in whatever order and wording they use.

- **Songs**: follow the singers through the lyrics. Inputs are the lead and vocal microphones (not the
  mix), recognised locally and aligned to the song's lyric lines with tolerance for harmonies, ad-libs,
  repeated choruses, skipped or added verses, bridges taken out of order, slightly different wording and
  words lost to the band. The tracker keeps a position estimate with confidence, advances the audience
  slide when the singers reach the next section, handles jumps (back to the chorus, "again", a tag
  ending), and falls back to staying put, never guessing wildly. Tempo and section timing priors help
  when words are unclear.
- **Speaking** (talks, announcements, readings): the speaker's microphone is recognised and matched
  against the content parsed from the user's slides: spoken **references** ("turn to John chapter 3, verse 16") show
  that verse when it is in the loaded deck or in a Bible file the user added (nothing is bundled; with
  neither, the tracker only notes the reference and does not invent text), **quoted reference text** is
  recognised from its words against the loaded content, tolerant of wording differences, and **key points** advance the prepared
  slides when the spoken content matches a slide's text or notes, in the prepared order or close to it
  (allowing skips, going back, and tangents without losing the place). Local sentence-level matching
  (small embedding model run through ONNX, with keyword and phrase evidence) plus an order prior.
- **Teleprompter**: speaker notes or a script scroll to follow the speaker's place.
- **Safety, the owner's principle**: a clear Autopilot armed/disarmed switch, a visible "where I think we
  are" with confidence on the operator and stage views, a short undo window, manual triggers always win
  and pause autopilot for a moment then it resumes from the new place, per-event sensitivity, and a
  replay test mode that runs a recording of a past service through the tracker and shows where it would
  have advanced. Everything stays local; nothing is sent anywhere.

**Audience view and stage view**: every output is a "view" of the same show with its own content and
timing. The audience view shows the current slide. The **stage view shows ahead**: the current slide
with the position marked, **the next slide or lines before the audience sees them**, the one after if
wanted, notes, the clock and a countdown. A configurable **lead** lets the stage show the next slide a
set time before the audience advances (or as soon as the current one is reached), and the audience
advance follows the tracker with the program delay taken into account. Stage layouts are editable per
role (lead singer, speaker, band, tech) and can show different content per role.

## Multi-view layouts: picture-in-picture and Zoom-style (owner idea, 2026-12-02)

Show everything at once. When the presenter plays a video, a deck or any unkeyed content, it can fill
the screen while one or a few camera feeds stay visible, and the show can switch between layouts live,
like a Zoom or Teams call.

- **Layout presets** that any scene can use and any cue can switch to: picture-in-picture (content with
  one camera in a chosen corner, or a few cameras in a row or stack), side-by-side, speaker plus strip,
  gallery grid (2 to 16 tiles, automatically arranged), content plus gallery sidebar, full-screen
  content, full-screen camera. Each is a template over named slots (content, cam 1..n, guests), so the
  same layout works with whichever feeds are assigned.
- **Custom layouts**: drag and resize tiles on the canvas, snap to a grid and safe areas, save as a
  layout; per-tile style (border, rounded corners, shadow, name label with the person's name, speaking
  highlight, mirror, crop/zoom to the face region).
- **Live switching with motion**: layout changes animate (tiles glide and resize with easing, or cut);
  every layout change is logged in the edit list like any other switch, so the re-render reproduces it.
- **Auto layout** (optional, with the same armed/override rules as the other autopilots): switch to a
  PiP layout when a video or deck starts playing and back when it ends, highlight or enlarge whoever is
  speaking (from the existing voice-activity detection), add a guest tile when a remote guest joins
  (phone or browser camera link already supported), rotate through gallery pages when there are more
  feeds than tiles.
- **Guests as tiles**: remote people join from a browser link or the phone app, appear in the layout
  like local cameras, with a mix-minus return option left for later if needed.
- Works with keying: a keyed (luma/chroma) presenter can sit over content as one tile while other
  cameras stay in the gallery.

## Virtual camera and virtual microphone (owner idea, 2026-12-02)

SnapEye's program output (any scene, layout, the slides, the clean-up chain's audio) can appear as an
ordinary webcam and microphone in other programs: Zoom, Teams, Meet, OBS, browsers, a phone's cast target
on the same computer. So a church or presenter can run SnapEye as the production desk and send the result
into a meeting or a stream tool with no extra hardware.

- **Windows**: the Windows 11 Media Foundation virtual camera (`MFCreateVirtualCamera`, a user-mode
  camera source with no driver) as the main route, with a documented fallback for older Windows only if
  one can be done without shipping an unsigned driver. Virtual microphone: needs a virtual audio device;
  research honestly (a signed driver we cannot ship cheaply, or recommend a user-installed virtual cable
  as the sink while SnapEye routes the program audio to it, and say which).
- **macOS**: a CoreMediaIO camera extension (system extension, user approval needed once) and, for audio,
  an Audio Server plug-in or recommending a user-installed virtual device; both need signing and
  notarisation, which the release process already covers.
- **Linux**: a PipeWire video node (preferred) and `v4l2loopback` where the user has it installed;
  virtual microphone as a PipeWire/PulseAudio virtual source.
- Not on phones or in the browser (the platforms do not allow it); state that in the UI.
- Behaviour: choose which output feeds it (program, preview, a custom layout, slides only), resolution and
  frame rate (up to 1080p60, with a conservative default), a "no signal" card when idle, mirror and flip
  options for apps that mirror, and a clear on/off with a visible indicator. Cleans up after itself
  (never leaves a device registered after uninstall).

## Architecture

New crates beside the existing ones, so the capture app and Studio share what they can:

- `studio-core`: sources, scenes, layers, transforms, effects, the rundown and cue model, the edit
  list. Pure and fully testable.
- `studio-video`: the GPU compositor, written once on wgpu (Metal, Vulkan, Direct3D 12) so the same
  shaders run on every platform, plus transitions, keys, titles and delay buffers. Only importing
  a camera frame as a GPU texture and encoding are platform-specific.
- `studio-audio`: the mixer graph (inputs, buses, gain, mute, meters), recorders and latency
  compensation, with plugin hosting behind a `PluginHost` interface: VST3 on desktop, AUv3 on
  Apple devices, none on Android. The VST3 host runs in its own process.
- `studio-io`: camera and capture-card input, NDI, screen sources, RTMP/SRT out, ISO and program
  recording (reusing the recorder and encoders from the capture app).
- `studio-auto`: the auto-director, voice-activity detection and keyword spotting.
- The same Tauri shell and tray gain a Studio window (switcher, mixer, rundown, source list),
  created on demand. One binary, one process; the `studio-*` crates are linked in but idle until
  the mode is opened.

## Network and device I/O (`studio-io`)

- **NDI.** The runtime is loaded when needed (`LoadLibrary`/`dlopen` of `Processing.NDI.Lib.x64.dll`,
  `libndi.dylib` or `libndi.so.6`, found through `NDI_RUNTIME_DIR_V6` or the system path) and is
  never linked, bundled or redistributed by SnapEye. We use NDI's public `Processing.NDI.*.h`
  headers (MIT licensed) only as the description of its function table. Where it is missing,
  Studio says so and links to NDI's download; the user installs it and accepts NDI's own terms. SnapEye must show
  the "NDI is a registered trademark of Vizrt Group" notice if NDI is mentioned in the app.
  This is our reading of NDI's published terms, not legal advice; ask NDI before shipping (open question above).
  CI uses a fake runtime built from the same function table, so no NDI binary is needed.
- **Streaming out.** RTMP(S), SRT (MPEG-TS, caller mode) and WHIP (H.264; WebRTC audio needs Opus, which Studio does not encode yet). The program is written to a local backup
  first, then streamed; the stream drops frames rather than stalling the show, reconnects with
  backoff, and resumes on a keyframe. Keys are kept in the OS credential store and are redacted from messages.
- **Captions in the stream.** Embedded CEA-608 (CC1) in H.264 SEI is the documented route
  (YouTube: "Embedded 608/708", one track, H.264); it is built and tested against our own
  ingest. YouTube also accepts captions POSTed to a signed ingestion URL, whose layout YouTube
  gives only to caption vendors; the POST client is built to deliver without loss or repeats but
  its body format is unverified. Neither has been tried against YouTube.
- **Phone sources and remote control.** A mailbox on the remote server lets a phone's answer return
  by itself; `POST /api/studio` carries cues, the switcher, faders and standby; MIDI and Stream Deck
  map to the same presses and options. All of them go through one `SurfaceController`.

## The browser is a second client

Studio is a native app first. The browser follows, and can run as much of Studio as it allows in a tab: scenes, switching, titles,
transitions, keys, the mixer (Web Audio), recording, the rundown and the auto-director logic (the
pure crates compiled to WebAssembly), with cameras from `getUserMedia` and phones joining over
WebRTC. The installed app adds what a tab cannot: NDI, VST3 plugins, capture cards the browser
does not list, RTMP/SRT output, running in the background, and hardware encoder control. Same
engine, same project files, so a show built in the browser opens in the app and the reverse. See
`ARCHITECTURE.md` (Web first) for the capability table.

## Platforms: desktop, iPhone and iPad, Android

One Rust engine, native shells on top: the pattern Blip and Glint already use (a Rust core, a JNI
`cdylib` for Android, native apps elsewhere). Desktop uses the Tauri shell; **iOS is a native SwiftUI
app and Android a native Kotlin/Compose app (owner decision, never web views)**, each over the shared
Rust core. A browser is another client of the same interface; see `ARCHITECTURE.md` (Clients). The pure crates (scenes, rundown,
auto-director, edit list, speech phrases, mixer maths) contain no OS code and are built for the iOS
and Android targets in CI from the first day, which is the cheapest way to keep them portable.

What a phone or tablet is good for, in order of value for effort:

1. **A camera and microphone for the studio.** The phone sends its picture to Studio over WebRTC
   (WHIP) or SRT (SRT copes with weak Wi-Fi and cellular), or NDI where the user has it. Two
   levels: a **web page with no install** (any iPhone or Android phone opens a link and becomes a
   camera, using the browser's own camera and WebRTC), and a **native app** for better quality,
   lens choice, running in the background, and recording a full-quality copy on the phone itself
   (a safety net, and ideal ISO footage for the editor).
2. **A remote control.** Studio serves a local web page with the cues, the switcher, the mixer and
   the standby button, so a phone or tablet at the back of the room runs the show. No app needed.
3. **The full Studio on an iPad** (or a strong Android tablet): realistic for a light setup (a few
   cameras, a screen, titles, record, stream). Not for the plugin story: VST3 does not exist on
   iOS or Android, iPad plugins are AUv3 only when the vendor ships one, and Android has no
   plugin standard. Clean-up chains such as Sonible's stay on the Windows or Mac streaming desktop.

The capture app (screenshots and screen recording) is not planned for mobile: both systems
already do that well themselves.

Limits to design around:

- **iOS:** system-wide screen capture only through a ReplayKit broadcast extension with a strict
  memory limit; camera use in the background is restricted; several cameras at once only on
  devices that support it; a local-network permission prompt; App Store review for streaming and
  background audio. USB cameras work on iPadOS.
- **Android:** screen capture needs the user's consent each session and a foreground service;
  multi-camera support, hardware encoders and audio latency differ by device; playback capture is
  opt-in per app.

Engine choices that keep this possible: capture and encode behind interfaces, as the capture app
already does (Media Foundation, ScreenCaptureKit, ReplayKit, VideoToolbox, MediaCodec, VAAPI);
WebRTC and SRT as the open transports with RTMP for YouTube and NDI optional; audio input through
a cross-platform layer.

Order: the remote-control page and the phone-camera web page (plain web technology, no app
review) come right after the church MVP, then the native camera apps, then the iPad Studio.

## Testing without a studio

The same approach that tests the capture app on a hosted runner:

- Cameras: the built-in test-pattern camera, extended to several with distinct patterns, plus a
  virtual NDI source (the NDI runtime has a test tool).
- Audio: the virtual speaker and microphone, plus generated speech clips on separate channels so
  the auto-director can be replayed against known "who spoke when" answers.
- Plugins: a minimal VST3 test plugin built in CI (a known gain or tone) to prove loading,
  chains, bypass and crash isolation.
- Keyword spotting: text-to-speech clips of the configured phrases, plus near-misses and
  background talk that must not trigger.
- Delay and sync: the flash-and-beep test already used for the recorder, run through the delay.

## Order of work

1. **Church MVP (Studio 0.1).** Scenes with screen, capture-card/camera and image sources; luma key
   for the slides; cut and fade with keyboard cues and a rundown; program recording with a local
   backup; RTMP to YouTube; a mixer with VST3 chains (the Sonible plugins) on microphones and the
   master; a program delay for A/V sync; separate output windows. This alone fixes the
   "cleaner live stream sound and clean slide/camera switching" case.
2. Titles and lower thirds; the full transition set.
3. ISO recording plus the edit list, then the editor and export to FCPXML/EDL.
4. NDI in and out.
5. Auto-director with look-ahead.
6. Standby and resume by voice.
7. Multitrack music recording.
8. SRT/WHIP, a phone remote, Stream Deck and MIDI control.

## Open questions

- Decided: one app with two modes (quick and Studio), not two apps. The cost to manage is install
  size and a clear first run: quick mode stays the default and Studio is offered, not forced. If
  size ever matters, Studio's engine can be loaded as a separate module on first use.
- Windows first (the church machine), then macOS and Linux, then the phone camera app and the iPad
  Studio. Only the texture import and the encoders are platform-specific; the compositor is shared.
- Which plugins and capture hardware does the church use, so the first version is tested against
  the real thing (a VST3 scan of the streaming desktop and the capture card's model)?
