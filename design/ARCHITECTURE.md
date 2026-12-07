# SnapEye architecture

SnapEye is an open-source (AGPL-3.0-or-later) screenshot and screen-recording
tool modeled on Apple's Screenshot utility, for Windows and Linux first,
macOS later.

## Decisions

| Area | Choice | Why |
|---|---|---|
| Language | Rust | One memory-safe codebase for all three OSes; direct access to Win32/WinRT, PipeWire, GStreamer, ScreenCaptureKit; small, fast binaries that suit game capture. |
| UI shell | Tauri 2 (Rust + web UI) | Tray, settings, editor and the capture toolbar share one UI across OSes. Packages to MSIX, Flatpak, deb/rpm/AppImage. Region overlay uses transparent per-monitor windows. |
| Capture | Native per-OS backends behind `CaptureBackend` | Each OS has one right answer (below). No lowest-common-denominator library. |
| Encoding | OS-provided encoders first | Media Foundation on Windows, GStreamer on Linux. Avoids bundling x264/x265 (patent and Store-policy burden) and uses the GPU. |
| Licence | AGPL-3.0-or-later | Keeps forks open, matching the owner's other open-source projects (Haven, Ark). Fine for the Microsoft Store; the Mac App Store works because the owner holds the copyright and dual-distributes (see macOS below). |

## Crates

- `snapeye-core`: types, settings, hotkey parsing, file naming, and the
  `CaptureBackend` trait. No OS code, fully unit-tested on any machine.
- `snapeye-platform`: one backend per OS, selected with `cfg`. Today a
  placeholder that reports "nothing supported" so every OS builds in CI.
- `snapeye-cli`: `snapeye doctor` prints what the current session can do. It
  doubles as the harness for backend work before the GUI exists.
- Planned: `snapeye-encode` (video/audio muxing and compositing),
  `snapeye-app` (Tauri shell).

## Per-OS backends

### Windows
- **Screen/window/region**: Windows.Graphics.Capture (Win10 1903+; borderless
  and cursor toggles on Win11). Region is a crop of a monitor capture.
- **Fallback**: DXGI Desktop Duplication for older builds and some
  exclusive-fullscreen cases.
- **Audio**: WASAPI loopback for system sound; per-process loopback (Win10
  2004+) for "game audio only"; WASAPI capture for the mic.
- **Webcam**: Media Foundation.
- **Encode**: Media Foundation H.264/HEVC (NVENC, AMF, QSV via MFTs), AV1
  where the GPU supports it.
- **Hotkeys**: `RegisterHotKey`; optionally claim PrintScreen.
- **Packaging**: MSIX, full-trust desktop app (`runFullTrust`), for the
  Microsoft Store; plus a signed portable/installer build for GitHub.

### Linux
- **Screen/window/region**: `xdg-desktop-portal` ScreenCast over PipeWire.
  This is the only mechanism that works on GNOME and KDE Wayland, and it also
  covers X11 sessions, so one path serves SteamOS, Ubuntu, Fedora and the rest.
  The portal shows its own picker and returns a restore token so repeat
  captures are prompt-free. Region is cropped client-side.
- **X11 fast path**: XShm/XComposite where the portal is slow, for game capture.
- **Audio**: PipeWire (monitor of the default sink for system audio, source
  for the mic). PulseAudio apps are covered by pipewire-pulse.
- **Webcam**: PipeWire camera portal, V4L2 fallback.
- **Encode**: GStreamer with `vah264enc`/`vaapi`, `nvh264enc`, then software
  fallback. Raspberry Pi uses V4L2 stateful encoders where present.
- **Hotkeys**: the GlobalShortcuts portal where available (KDE, recent
  GNOME); on X11 `XGrabKey`; otherwise the app shows the exact command to bind
  in the compositor (`snapeye capture region`). `Capabilities.global_hotkeys`
  drives this.
- **Packaging**: Flatpak first (works on immutable SteamOS/Bazzite and every
  distro), then deb, rpm, AppImage and an AUR package.

### macOS and the Mac App Store (planned)

Apple's Screenshot app already does stills and basic video, so the Mac version is
only worth shipping where it adds something, and it does: **system audio** (Apple's
recorder can't capture it), microphone and system audio together on separate
tracks, a **webcam overlay** with a separate full-resolution webcam file, and the
same tray-app experience as Windows and Linux.

- **Capture.** ScreenCaptureKit (macOS 13+): screen, window and region, HDR, and
  system audio natively (macOS 15 adds the microphone), with no virtual audio driver.
  AVFoundation for the camera, VideoToolbox for hardware H.264/HEVC.
- **Muxing.** AVAssetWriter writes MP4/MOV with several audio tracks, so the
  "separate tracks" option works there without the fallback Windows needs.
- **Shell.** The same Rust engine and Tauri shell; menu-bar item (no Dock icon), a
  Carbon/`RegisterEventHotKey` global shortcut (allowed in the sandbox).
- **Mac App Store requirements.** App Sandbox with the camera, microphone and
  user-selected-file entitlements and no network client; the Screen Recording
  permission handled gracefully (explain, deep-link to System Settings, re-check);
  a privacy manifest; Apple Distribution signing. Also shipped outside the store as
  a notarised DMG and a Homebrew cask, like Blip and Glint.
- **Licence.** The project stays under its public copyleft licence (AGPL-3.0-or-later,
  as with Haven). A licence binds the people who receive the code, not
  the copyright owner, so the owner can also distribute their own code through the App
  Store under Apple's terms (dual-licensing, as with Haven). Two rules keep that true:
  every outside contribution comes with a grant allowing distribution under other
  terms (see CONTRIBUTING.md), and every dependency is permissive (`deny.toml`
  rejects copyleft crates). The Microsoft Store has no such conflict.
- **Testing.** Screen Recording needs a user-granted permission that hosted CI
  runners may not give, so macOS capture is verified on a real Mac first (the
  `selftest` oracle works the same way) and in CI only where permission allows.

## Pipelines

Still: backend returns a `Frame`; core crops, encodes (png/jpeg/webp), then
the destination step writes to Desktop/folder or places on the clipboard.

Video: capture, audio and webcam each run on their own thread with a shared
monotonic clock (`Frame.pts_us`). A compositor draws the webcam into a corner
(`WebcamSettings.corner/size_fraction`) on the GPU, then the encoder muxes
video plus up to two audio tracks (system, mic as separate tracks so they can
be mixed later). If `save_separate_full_res` is on, the raw webcam stream is
tee'd to its own file before compositing, so the overlay never costs quality.

## Game capture

Goals: under 3% frame-time impact, 60 to 120 fps, HDR-aware.

- GPU-resident path: capture surface goes straight to the hardware encoder with
  no CPU readback. CPU `Frame`s are for stills only.
- Dedicated high-priority encode thread, bounded queues, drop frames rather
  than stall the game.
- **No DLL injection or API hooking.** Anti-cheat systems ban it and the
  Microsoft Store disallows it. Windows.Graphics.Capture and the Linux portal
  work with games without it. Exclusive-fullscreen titles may need borderless
  mode; `doctor` and the UI explain this.
- **Game mode** (`snapeye_core::game`): one switch for the lowest-overhead recording. GPU encoder
  first (software is the fallback, chosen by `snapeye_core::encoder`), one fixed frame rate, no
  mouse pointer or webcam compositing, one mixed audio track, no spin-waiting between frames and a
  lower process priority than the game. The recorder measures its own processor use and reports it
  (`snapeye record --game-mode` prints `overhead: ...`). It does not claim zero cost: CI measures
  the test game's frame rate with and without a recording (see `design/TESTING.md`).
- **Replay buffer** (`snapeye_core::replay`, `win/replay.rs`): the same capture and pacing code
  feeds a ring of short H.264 pieces (2 s, each starting on a key frame, each a tiny MP4 held in
  memory) while the sound is kept as raw PCM on the same clock. Saving cuts the ring on a piece
  boundary (so a save is the asked length up to 2 s longer), joins the pieces without re-encoding
  the picture, and encodes the sound once, so the joins have no audible seam. Memory is bounded
  (768 MiB of compressed picture; the sound is a few MB). It runs from the tray, a shortcut
  (default Ctrl+Shift+7), the phone remote and `snapeye replay`.
- **One program's sound** (`record --audio-app NAME|PID`, an app picker in settings): WASAPI
  process loopback (`ActivateAudioInterfaceAsync` with `AUDIOCLIENT_ACTIVATION_PARAMS`), Windows 10
  2004 or newer. A name matches the program that started the others of that name, and its child
  processes are included.

## VR capture (SteamVR, per eye)

Goal: pick "left eye" or "right eye" and capture or record exactly what that eye
sees, lens-corrected, without OBS.

- **Source.** OpenVR's compositor exposes the finished image of each eye:
  `IVRCompositor::GetMirrorTextureD3D11(eye, ...)` opens a shared D3D11 texture
  that Valve's header documents as "the undistorted composited image for each
  eye" (`GetMirrorTextureGL` is the OpenGL equivalent, for Linux). So the lens
  correction is already done; SnapEye does not need to un-warp anything. OBS's
  OpenVR capture reads the same surface.
- **Connecting.** Load `openvr_api` (BSD-3-Clause) at run time and initialise as a
  *background* application, which can read the mirror but never starts SteamVR or
  takes over the headset. Only connect while SteamVR is actually running; with no
  runtime the target is simply unavailable, and `doctor` says why.
- **Shape in SnapEye.** A new capture target, `CaptureTarget::VrEye { eye }`, whose
  frames are GPU textures like any other source. It feeds the same encoder as
  screen capture, so stills and recording (and the webcam overlay and audio) work
  unchanged. Cropping the black border the mirror includes uses the headset's
  projection and hidden-area mesh.
- **Testing without a headset.** SteamVR needs hardware, a Steam login and a large
  download, so CI cannot run it. Instead CI builds a fake `openvr_api.dll` from
  Valve's own C header (so the function-table layout is the real one) that serves
  synthetic per-eye D3D11 textures. That proves the loading, the eye selection and
  the texture-to-frame path. What it cannot prove is SteamVR's own behaviour on a
  headset, so a first real-headset run remains a manual step.
- **Depends on** the video pipeline (0.5): recording is the main use.

## Clients: a browser is a client like any other

A browser is not a cut-down version; it is one more client of SnapEye, as much as the Windows app,
the iPhone app or the Android app. Every client speaks the same small interface:

- **State**: what to show (`title`, `status`, `live`, a list of `controls` with `id`, `label`,
  `active`, `primary`; later `options`, `items`, `preview`).
- **Press**: do something by `id` (with an optional argument), and **set option**.
- **Media** (Studio): sources and the program feed travel over WebRTC (or SRT, NDI where present).

A client can be its own host or a window onto another host:

- *Standalone*: the browser page runs the capture engine itself (`getDisplayMedia`, `MediaRecorder`).
- *Remote*: the same page, pointed at the Windows app (which already serves this interface through
  `snapeye-remote`), is a control surface for it. A phone is the same.
- *Source*: a phone or browser sends its camera and microphone to a host.

The web UI is written once against that interface (`docs/app/`: `engine.js` has a local engine and a
remote engine with the same shape).

**The iOS and Android apps are native (owner decision, 2026-12-02): SwiftUI and Kotlin with Jetpack
Compose, not web views or wrapped web pages.** They implement the same state/press interface and the
same wire formats natively, so a native client, a browser and the Windows app interoperate:

- Camera, microphone and screen: AVFoundation, ReplayKit and ScreenCaptureKit on Apple platforms;
  CameraX, Camera2 and MediaProjection on Android. Encoding with VideoToolbox and MediaCodec.
- The shared Rust core (naming, settings, scene and rundown logic, mixing maths) is linked in through
  UniFFI (Swift and Kotlin bindings), as Blip does with JNI on Android.
- Media to a host over WebRTC with the platform's native WebRTC library, speaking the same offer and
  answer codes as the browser phone-camera page (`docs/app/phone.js`: a JSON `{t, s}` description,
  deflate-raw compressed, URL-safe base64, prefixed `1` or `0`), so a native phone and a browser phone
  both work with any host.
- The Windows app (Tauri) keeps a web UI because it is a desktop shell; the phones do not.

## Native first, web second (owner decision, 2026-12-02)

Everything is a native app except the web browser itself. SnapEye's products are the native apps
(Windows, macOS, Linux, iOS, Android), each with a native user interface over the shared Rust core.
The browser is a second client: it reaches any device that has no app, and does whatever a browser
is allowed to do, but it is never where features start and it is not the reference design.

Consequences:
- A feature is designed and built native first. The web client follows where the browser can do it.
- The web client is a real app shell (installable, offline, full window), not a web page, but it
  stays a thin client of the same interface.
- UI per platform: Swift and SwiftUI on iPhone, iPad and Mac; Kotlin and Jetpack Compose on Android
  (Android's own toolkit, which Blip already uses). Not Flutter or any cross-platform UI layer on the
  phones: the point is the platform's own controls, camera and background APIs, and Flutter would add
  a second runtime and a bridge to the Rust core for no gain. Windows (and Linux) stay on the Tauri
  shell (owner decision, 2026-12-02): it is a desktop utility shell, not a phone app.
- Feature priority follows this order: Windows native, then Apple and Android native, then Linux
  native, with the web client filling in beside each.

The table below is what the browser client can do; the native apps do all of it and more.

## What the browser client can do

Decision (owner, 2026-12-02): wherever a browser can do a job, it should, so that SnapEye (quick
mode and Studio) works from a web page with nothing to install, and so that phones and tablets
get it for free. The installed app exists for what a browser cannot do.

How: the pure crates (`snapeye-core`: naming, settings, camera layout, audio mixing maths, scaling;
later the `studio-*` scene, rundown, edit-list and auto-director logic) build to WebAssembly and
are shared by the web page and the apps, so there is one implementation. The page itself is static
(served from `docs/`, mirrored by the portfolio), has no server and uploads nothing.

| Job | In a browser | Needs the installed app |
|---|---|---|
| Screenshot, record a screen, window or tab | `getDisplayMedia`, drawn to a canvas, saved as PNG/JPEG/WebP; `MediaRecorder` or WebCodecs with an MP4 muxer | Capture without a prompt each time; exclusive-fullscreen games; HDR; hardware-encoder control |
| Region | Crop the shared frame after capture | Drag a region on the live desktop |
| Microphone, webcam, overlay, separate webcam file | `getUserMedia`, canvas compositing, a second recorder for the full-resolution file | |
| System audio | Tab or screen audio where the browser offers it (Chromium) | Whole-computer audio everywhere |
| Global shortcuts | Only while the page has focus (Document Picture-in-Picture helps) | Shortcuts while another program is in front |
| Phone as a camera | A web page over WebRTC: no install | Native app for lens choice and background use |
| Remote control | None in 1.0.0: a web page can't pin the computer's key | The iPhone, iPad and Android apps |
| Studio: scenes, switching, titles, transitions, keys | WebGPU or canvas compositor, Web Audio mixer, WebCodecs, WebRTC; record in the tab | NDI, capture cards beyond what the browser lists, VST3 |
| Plugins | Web Audio modules (WAM) and AudioWorklet | VST3 (Sonible and similar) |
| Stream to YouTube | Not directly (RTMP needs a relay); WHIP where supported | RTMP/SRT from the app |
| Keyword spotting | Vosk or whisper compiled to WASM, fully local | |

Order: the browser capture and recorder first (it needs no new engine work and covers every
operating system including Linux, macOS, ChromeOS, iPadOS and Android), the phone-camera page
beside the remote page, then Studio's lighter workflows in the tab.

The installed app can also serve the web UI: the tray app already serves the remote page, and a
browser pointed at the computer can then act as Studio's control surface or a camera source.

## Privacy and security

- No telemetry or accounts, and nothing is sent anywhere. The only listener is the optional phone
  remote (off by default, secret in the link, plain HTTP on the local network). Captures stay local.
- Clipboard and file writes only on user action.
- Linux portal restore tokens are stored per-user, mode 0600.
