# SnapEye

[![CI](https://github.com/blaineam/SnapEye/actions/workflows/ci.yml/badge.svg)](https://github.com/blaineam/SnapEye/actions/workflows/ci.yml)
[![CodeQL](https://github.com/blaineam/SnapEye/actions/workflows/codeql.yml/badge.svg)](https://github.com/blaineam/SnapEye/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/blaineam/SnapEye/badge)](https://securityscorecards.dev/viewer/?uri=github.com/blaineam/SnapEye)

Open-source screenshot and screen-recording tool in the spirit of Apple's
Screenshot app, for **Windows and Linux** (macOS later).

- Full screen, window and region capture with global keyboard shortcuts
- Save to Desktop/folder or copy to clipboard
- Screen video with system audio and/or microphone
- Optional webcam overlay in a corner, with an option to also save the
  full-resolution webcam recording separately
- Efficient enough for game capture (GPU-to-encoder path, no injection)
- No accounts or telemetry, and nothing is sent anywhere. The optional phone remote is off
  until switched on and answers only on the local network

Default shortcuts: `Ctrl+Shift+3` screen, `Ctrl+Shift+4` region,
`Ctrl+Shift+5` window, `Ctrl+Shift+6` record.

## Status

Version 1.0 for Windows is on the [releases page](https://github.com/blaineam/SnapEye/releases). It works and is tested automatically on every change (hosted
Windows runners with virtual displays, HDR, audio devices and synthetic input): screenshots of the
screen, a window or a region; video at 60 fps with system sound and microphone; the webcam overlay
and separate camera file; the tray app with toolbar, settings, installer and uninstaller; and a phone
remote. The release workflow (portable zips, Microsoft Store package) is ready; see
[design/RELEASING.md](design/RELEASING.md). Linux and macOS backends, the browser version, game
mode, VR, and Studio mode are still to come.

Plans: [design/ROADMAP.md](design/ROADMAP.md), [design/ARCHITECTURE.md](design/ARCHITECTURE.md),
[design/PLATFORMS.md](design/PLATFORMS.md), [design/STUDIO.md](design/STUDIO.md) (a second mode
of the same app, for broadcast setups) and [design/TESTING.md](design/TESTING.md). As much as
possible is meant to also run in a web browser. The marketing site lives in `docs/`.

```sh
cargo test --workspace
cargo run -p snapeye-cli -- doctor
cargo run -p snapeye-app      # Windows: the tray app
```

## License

AGPL-3.0-or-later. See [LICENSE](LICENSE).
