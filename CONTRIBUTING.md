# Contributing to SnapEye

Thanks for helping. SnapEye is GPL-3.0-or-later; by contributing you agree your
work is released under that licence.

## Set up

```sh
git clone https://github.com/blaineam/SnapEye
cd SnapEye
cargo test --workspace
cargo run -p snapeye-cli -- doctor
```

Before opening a pull request, these must pass (CI runs them on Windows,
Linux x64/arm64 and macOS):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check
python3 scripts/check-site.py
```

Warnings are errors. Please don't silence a lint without a comment saying why.

## Where things go

- OS-neutral logic and types: `crates/snapeye-core` (no OS calls, fully testable).
- Per-OS capture, audio, webcam and encode: `crates/snapeye-platform`.
- Design and decisions: `design/`. Read `design/ARCHITECTURE.md` first.
- Marketing site: `docs/`. Use relative links only, since another site mirrors
  it under a sub-path. `scripts/check-site.py` enforces this.

## Rules of the road

- **No DLL injection or API hooking** for game capture. Anti-cheat bans it and
  the Microsoft Store disallows it.
- **No network code, telemetry or accounts.**
- Prefer OS-provided encoders over bundling patent-encumbered codecs.
- Every change to behaviour gets a test, and a line in `CHANGELOG.md`.
- Don't commit captures, recordings or screenshots that contain personal content.

## Reporting bugs

Use the bug form. Linux reports need the session type (Wayland or X11),
desktop and GPU, because capture paths differ. Security issues go through
[SECURITY.md](SECURITY.md), not a public issue.
