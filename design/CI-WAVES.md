# CI in waves (owner decision, 2026-12-02)

Per-push CI is off for the build and test workflows: with many workers pushing, the hosted runners queued
for hours, runs cancelled each other, and nobody could read a result. Instead:

- **Iterate locally.** Run the crate's tests, clippy (`-D warnings`, also the Windows target with the rustup
  toolchain), the Node/Chromium web tests and the site checks on your own machine before you push.
  Do not poll GitHub.
- **Waves.** After a batch of work lands on `main`, the coordinator runs a wave: `scripts/ci/wave.sh start`
  dispatches every build/test workflow once on `main`, and `scripts/ci/wave.sh report` reads the results in
  one table. Release, CodeQL, Scorecard, supply-chain and workflow-lint runs are unchanged (scheduled or on
  pull requests or `.github` changes).
- **Gate rows move only on a wave.** A row in `design/RELEASE-GATE.md` may say "yes" for tested only when a
  wave on a named commit proved it: write `wave <short sha>` in the Notes. Until then say "pending wave".
  Nothing is released until a final wave on the release commit is green for every workflow.
- **Fix forward from the wave report.** Each failing job goes to the worker who owns that area, with the
  run id; they fix, push, and the next wave covers it.
