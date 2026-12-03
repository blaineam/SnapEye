# Release gate

Owner rule (2026-12-02): **nothing is released (no tag, no GitHub release, no store submission, no
"available" wording on the site) until every feature below is built and has test coverage, on every
platform.** This file is the single checklist. Each worker keeps its own rows current in the same
commit that lands the work. A row is only "tested" when a test runs in CI and would fail if the
feature broke; a manual check does not count. Where free CI cannot exercise a feature (a real GPU
encoder, a headset), say exactly what is tested instead (the selection logic and fallback, a fake
device) and what remains manual, so the owner can decide.

Legend: Built = works in the app. Tested = covered by a CI test. `-` = not started.

## Capture app: Windows

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Full screen, window, region capture; scaling, multi-monitor, HDR | yes | yes | |
| Global hotkeys | yes | yes | |
| Save to Desktop or folder; PNG, JPEG, WebP; Apple-style names | yes | yes | |
| Copy to the clipboard | yes | yes | CI reads the picture back from the clipboard |
| Capture countdown | yes | - | add a test |
| Preview after capture | yes | yes | |
| Annotation (markup) of screenshots | - | - | |
| Video trimming | - | - | |
| Screen video, 60 fps | yes | yes | |
| System audio and microphone, A/V sync, separate tracks | yes | yes | |
| Per-app audio | - | - | WASAPI process loopback |
| Webcam overlay and separate full-resolution camera file | yes | partly | real Media Foundation webcam path is only tested with the test camera |
| Hardware encoding (NVENC, AMD, Intel) | yes | partly | CI tests the software encoder; test selection and fallback logic |
| Efficient game capture: measured overhead, no hooks | partly | - | add a frame-time overhead test against the test game |
| Game mode | - | - | |
| Replay buffer (save the last N seconds) | - | - | |
| VR per-eye lens-corrected capture (SteamVR) | yes | partly | `--vr left\|right\|both` for shots and recordings, and tray and toolbar entries shown only while SteamVR runs. CI loads a fake `openvr_api.dll` (built from Valve's own header) that serves a different moving picture per eye and checks every screenshot and recording against it, plus the friendly errors for no SteamVR, not running, no headset. **Manual, needs a real headset:** that SteamVR's own mirror texture has the picture, orientation and colour format the fake assumes (including the hidden-area mesh's up/down direction, which decides the crop), and where a user's `openvr_api.dll` lives. Run `snapeye shot --vr both` once on a headset before release. |
| Tray app, toolbar, settings, installer and uninstaller | yes | yes | |
| Phone remote | yes | yes | |
| Portable zip and MSIX packaging | yes | yes | release workflow dry run |
| Microsoft Store listing submitted and certified | - | - | needs the owner's name reservation |

## Linux (SteamOS, Ubuntu, Debian, Raspberry Pi OS, Fedora, Rocky, Arch and others)

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Stills over the desktop portal and PipeWire (Wayland and X11) | - | - | |
| Video, audio (PipeWire), webcam (V4L2) | - | - | |
| Global shortcuts (portal, X11, fallback command) | - | - | |
| Tray app | - | - | |
| Packages: Flatpak, deb, rpm, AppImage; AUR and Nix | - | - | |

## macOS

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Capture with ScreenCaptureKit; video, audio, webcam | - | - | |
| Menu bar app, shortcuts | - | - | |
| Mac App Store build | - | - | |

## Phones and tablets (native)

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Android app (Kotlin, Compose): phone camera, remote, capture | - | - | |
| iOS and iPadOS app (Swift, SwiftUI): phone camera, remote, capture | - | - | |

## Browser client

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Screenshots, crop, recording, webcam overlay, separate file | yes | yes | Chromium only today; add Firefox and WebKit |
| Phone as a camera (link and code) | yes | yes | |
| Installable, offline | yes | - | add a test |

## Studio mode

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Sources and scenes, switcher, transitions, titles | - | - | |
| Luma key, cues and rundown | - | - | |
| Mixer and VST3 plugin hosting | - | - | |
| ISO recording, edit list, editor, FCPXML and EDL export | - | - | |
| NDI in and out | - | - | |
| Auto-director with look-ahead delay | - | - | |
| Standby and resume by spoken keyword | - | - | |
| Multitrack music recording | - | - | |
| RTMP and SRT streaming (YouTube), local backup | - | - | |
| Phone remote for Studio, MIDI and Stream Deck control | - | - | |

## Release steps (only when every row above is yes and yes)

See `RELEASING.md`. The first release number is 1.0.0.
