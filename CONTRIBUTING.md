# Come and help

Thanks for looking under the hood of SnapEye. Bug reports, ideas, translations and code are all welcome, and you don't need to be an expert. Everyone here follows the [code of conduct](CODE_OF_CONDUCT.md). The short version: be kind.

SnapEye is AGPL-3.0-or-later, and by contributing you agree your
work is released under that licence.

**One more thing, so SnapEye can be on app stores.** Some stores (the Mac App Store
in particular) don't allow copyleft-licensed distribution of other people's code. The
maintainer owns the project's copyright and distributes it there under the store's
terms as well. So by opening a pull request you also grant the maintainer a
perpetual, worldwide, royalty-free right to use, modify and distribute your
contribution under any licence, including a store's terms, while it stays available
to everyone under AGPL-3.0-or-later here. You keep your own copyright. Only
contribute code you wrote or have the right to share, and don't add dependencies
under copyleft licences (`cargo deny check` will refuse them).

The [contributor agreement](CLA.md) says the same in full. Tick its box in your pull request.
The name, icon and artwork are not licensed: see [TRADEMARKS.md](TRADEMARKS.md).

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
