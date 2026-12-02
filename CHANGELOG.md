# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow SemVer.

## [Unreleased]

### Added
- Windows screenshot backend (0.2, in progress): screen, window and region capture
  through Windows.Graphics.Capture, per-display and multi-monitor stitching (including
  displays left of or above the primary), global hotkeys through `RegisterHotKey`.
  Verified on a hosted Windows 11 runner (full screen, region, window, JPEG, clipboard);
  not yet on physical multi-monitor or scaled-display hardware.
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
- CI on Windows, Linux x64 and arm64, macOS, plus an MSRV (1.88) check.
