# SnapEye

[![CI](https://github.com/blaineam/SnapEye/actions/workflows/ci.yml/badge.svg)](https://github.com/blaineam/SnapEye/actions/workflows/ci.yml)
[![CodeQL](https://github.com/blaineam/SnapEye/actions/workflows/codeql.yml/badge.svg)](https://github.com/blaineam/SnapEye/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/blaineam/SnapEye/badge)](https://securityscorecards.dev/viewer/?uri=github.com/blaineam/SnapEye)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg)](LICENSE)

**Screenshots, screen recording, your camera, and a live-production Studio, in one free app.**
SnapEye runs on Windows, Linux, macOS, iPhone, iPad, Android and in any browser. It has no
accounts, no ads, no analytics and no in-app purchases, and nothing goes to us. Picture and sound
leave your device only when you send them: to a computer or phone you pair, a guest you invite or a
stream you add.

Website and downloads: <https://wemiller.com/tools/snapeye/>

## Capture

- Screenshots of the whole screen, one window or a region you drag out, with a live size readout.
  Save as PNG, JPEG or WebP to a folder, the desktop or the clipboard.
- Markup on screenshots, and trim for recorded video.
- Screen recording with system sound and microphone, mixed or on separate tracks, at up to 60 fps.
- Webcam as a corner overlay, with an optional separate full-quality camera file.
- Game capture that stays light (GPU-to-encoder path, no injection), a replay buffer, and per-app
  audio.
- VR per-eye capture.
- Your phone as a wireless camera and microphone, and a remote in the phone apps to start, stop and take a
  screenshot. The remote is off until you switch it on and answers only on your local network.

Default shortcuts: `Ctrl+Shift+3` screen, `Ctrl+Shift+4` region, `Ctrl+Shift+5` window,
`Ctrl+Shift+6` record (Command instead of Control on a Mac).

## Studio

A second mode of the same app for live shows, recordings and streams. The picture is the window:
the program fills the centre, a source strip sits under it, and everything else is one click away
in a rail of panels.

- Several cameras, screens and windows with a live switcher, scenes and layouts (picture in
  picture, side by side, grid, speaker with strip), and an auto-director.
- Video clips on a cue, titles and lower thirds, a corner brand mark, slides and lyrics, captions.
- Green screen and background removal; camera control and colour matching; IP cameras.
- Audio mixer with self-tuning noise clean-up, VST3 and Audio Unit plug-ins, and per-source meters.
- NDI in and out (on computers: it needs the free NDI runtime, which a phone or tablet cannot load), custom RTMP and SRT, local recording with separate (ISO) tracks.
- Virtual camera and virtual microphone, so Studio can feed a video call.
- Stream Deck and MIDI control, autopilot, and a remote control from the iPhone, iPad and Android apps.

## Where it runs

| System | Form | Notes |
| --- | --- | --- |
| Windows 10 and 11 (x64, ARM64) | Tray app: Microsoft Store, portable zip | Built with Tauri and Rust |
| Linux | Flatpak, .deb, .rpm, AppImage, AUR, Nix | X11 and Wayland (PipeWire portal) |
| macOS | Mac App Store, signed disk image, Homebrew | Native Swift and SwiftUI, Apple silicon |
| iPhone and iPad | App Store | Camera, microphone, screen share and remote |
| Android | Google Play | Camera, microphone and remote |
| Any browser | <https://wemiller.com/tools/snapeye/app/> | Nothing to install |

## Build from source

You need the stable [Rust](https://rustup.rs/) toolchain. The workspace builds on Windows, Linux
and macOS.

```sh
git clone https://github.com/blaineam/SnapEye
cd SnapEye
cargo test --workspace
cargo run -p snapeye-cli -- doctor     # what this system can do
cargo run -p snapeye-app               # the tray app (Windows and Linux)
```

The Apple apps are in `apple/` (open the Xcode project; shared views live in `SnapEyeKit`), and
the Android app is in `android/` (`./gradlew assembleDebug`). The browser client is in `docs/app/` (tests in `web-tests/`).

## Testing

Everything that can be tested without hardware is tested in CI on every release candidate: hosted
runners for Windows, Linux (X11 and Wayland, x64 and ARM), macOS and iOS simulators, and an Android
emulator, with virtual displays, audio devices and synthetic input. `scripts/local-ci.sh quick` runs
the fast subset locally. See [design/TESTING.md](design/TESTING.md).

## Documentation

[design/ARCHITECTURE.md](design/ARCHITECTURE.md), [design/PLATFORMS.md](design/PLATFORMS.md),
[design/STUDIO.md](design/STUDIO.md), [design/STUDIO-UX.md](design/STUDIO-UX.md),
[design/RELEASING.md](design/RELEASING.md) and [design/ROADMAP.md](design/ROADMAP.md). The
marketing site lives in `docs/`.

## Privacy and security

No accounts, no analytics, no crash reporting. Captures are written or copied only when you ask.
The code is public so you can check. Report a vulnerability as described in [SECURITY.md](SECURITY.md).

## Contributing and support

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md) and the [CHANGELOG](CHANGELOG.md). If you want to help fund the project there is
[GitHub Sponsors](https://github.com/sponsors/blaineam) and [Ko-fi](https://ko-fi.com/wemiller);
it unlocks nothing, SnapEye is the same for everyone.

## License

AGPL-3.0-or-later. See [LICENSE](LICENSE). You can use, study, change and share it; changes you
share, including a modified version offered as an online service, must stay open under the same
terms.
