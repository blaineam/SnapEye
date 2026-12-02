# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow SemVer.

## [Unreleased]

### Added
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
- CI on Windows, Linux x64 and arm64, macOS, plus an MSRV (1.80) check.
