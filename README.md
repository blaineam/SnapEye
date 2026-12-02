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
- No network access, accounts or telemetry

Default shortcuts: `Ctrl+Shift+3` screen, `Ctrl+Shift+4` region,
`Ctrl+Shift+5` window, `Ctrl+Shift+6` record.

## Status

Early scaffold (0.1). Core model and tests exist; OS backends are next. See
[design/ROADMAP.md](design/ROADMAP.md), [design/ARCHITECTURE.md](design/ARCHITECTURE.md)
and [design/PLATFORMS.md](design/PLATFORMS.md). The marketing site lives in `docs/`.

```sh
cargo test --workspace
cargo run -p snapeye-cli -- doctor
```

## License

AGPL-3.0-or-later. See [LICENSE](LICENSE).
