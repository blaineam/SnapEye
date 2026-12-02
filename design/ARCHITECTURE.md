# SnapEye architecture

SnapEye is an open-source (GPL-3.0-or-later) screenshot and screen-recording
tool modeled on Apple's Screenshot utility, for Windows and Linux first,
macOS later.

## Decisions

| Area | Choice | Why |
|---|---|---|
| Language | Rust | One memory-safe codebase for all three OSes; direct access to Win32/WinRT, PipeWire, GStreamer, ScreenCaptureKit; small, fast binaries that suit game capture. |
| UI shell | Tauri 2 (Rust + web UI) | Tray, settings, editor and the capture toolbar share one UI across OSes. Packages to MSIX, Flatpak, deb/rpm/AppImage. Region overlay uses transparent per-monitor windows. |
| Capture | Native per-OS backends behind `CaptureBackend` | Each OS has one right answer (below). No lowest-common-denominator library. |
| Encoding | OS-provided encoders first | Media Foundation on Windows, GStreamer on Linux. Avoids bundling x264/x265 (patent and Store-policy burden) and uses the GPU. |
| Licence | GPL-3.0-or-later | Keeps forks open. Compatible with the Microsoft Store (precedent: other GPL apps ship there). Changeable now, before outside contributions arrive. |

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

### macOS (later)
ScreenCaptureKit for capture and audio, AVFoundation for webcam,
VideoToolbox for encode. The trait seam above is designed so this is one new
backend, not a rewrite.

## Product shape: install it, forget it

SnapEye should be an app people install like any other and never think about
until they need it. The command line stays for scripting and testing, but it is
not the product.

- **Invisible by default.** One background process with a tray icon (Windows
  notification area, Linux StatusNotifier). No window at start-up. It can start
  at login, and the hotkeys work straight away.
- **A GUI exactly when it's wanted.** Pressing the capture shortcut shows a small
  floating toolbar over the dimmed screen, like Apple's: Screen, Window, Area,
  Record, and an Options menu (where to save, timer, microphone, system audio,
  webcam overlay, show pointer). `Ctrl+Shift+3` and `Ctrl+Shift+4` stay instant
  for people who know them. After a capture, a thumbnail slides in for a few
  seconds (click to edit, share or reveal; ignore it and it saves and goes).
  While recording, only a small tray indicator and a stop control show.
- **A settings window** from the tray icon for everything else: shortcuts,
  folder, format, start at login, webcam, audio devices. It closes to the tray.
- **Easy to get, free.** Distribution follows what Blip, Glint and Enter Space Light do:
  - *Microsoft Store*: free, one click, auto-updates. An MSIX built in CI with the
    owner's Partner Center identity (repo variables `SNAPEYE_MSIX_*`), declaring the
    capabilities it uses (full trust for capture, microphone, webcam). Needs the
    "SnapEye" name reserved first, the site-wide privacy policy URL, and
    store-framed screenshots in the nine site languages.
  - *GitHub Releases* from a `windows-v*` tag: `SnapEye.exe` as both a **portable**
    app and a **self-installing** one (`--install` copies it to
    `%LOCALAPPDATA%\Programs\SnapEye`, adds the Start menu entry, Settings > Apps
    uninstall entry, optional login start and CLI on PATH, all per-user so no
    administrator prompt; `--uninstall` removes every trace). x64 and ARM64 zips plus
    `SHA256SUMS.txt`, never marked "Latest" until a full release. CI runs an
    install/uninstall round trip as a standard user, as Blip's does.
  - *Linux*: Flatpak (Flathub), deb, rpm, AppImage, AUR. No shell needed to install,
    configure or use it, and uninstalling leaves nothing behind.
- **How it's built.** The Tauri shell hosts the same Rust engine the CLI uses;
  the picker overlay already exists natively and the toolbar and thumbnail are
  small always-on-top windows. The daemon the CLI runs today becomes the tray
  process.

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
- Replay buffer ("save the last 30 s") is a planned mode on the same ring
  buffer.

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

## Privacy and security

- No network access, telemetry or accounts. Captures stay local.
- Clipboard and file writes only on user action.
- Linux portal restore tokens are stored per-user, mode 0600.
