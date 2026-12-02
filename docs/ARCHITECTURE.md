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

## Privacy and security

- No network access, telemetry or accounts. Captures stay local.
- Clipboard and file writes only on user action.
- Linux portal restore tokens are stored per-user, mode 0600.
