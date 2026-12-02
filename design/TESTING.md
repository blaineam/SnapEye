# Testing capture without hardware

Capture code is only believable if it runs on the real OS, so CI does that.

## Windows (`.github/workflows/windows-displays.yml`)

A hosted Windows runner is a real interactive desktop (1920x1080 at most). The
workflow bends it into the setups that break capture code:

| Scenario | How | What proves it |
|---|---|---|
| Display scaling 100/150/175% | `scripts/ci/windows-resolution.ps1`, then `windows-dpi.ps1` (the same call the Settings app makes, no sign-out) | `snapeye selftest --expect-scale N` |
| Two displays, negative coordinates | `windows-virtual-display.ps1` installs a virtual monitor; `windows-display-position.ps1` puts it left of, above, or offset from the primary | `--expect-displays 2 --expect-negative-origin` |
| Global hotkeys | `windows-hotkeys.ps1` presses Ctrl+Shift+3/5 with synthetic key events | files appear on the Desktop; a second daemon is refused; one press makes one file |

`snapeye selftest` is the oracle. It needs no human: each check compares
captures with each other or with the sizes the system reports (display size ==
captured size in physical pixels; the stitched desktop == each display captured
alone; a region across the seam of two displays == the same pixels cropped from
the stitched desktop; a region hanging off a display's edge is black outside).
Its logic is unit-tested against a fake backend, including a deliberate
off-by-one and an offset layout with dead space.

Third-party downloads in CI (the virtual display driver and its installer) are
MIT-licensed, pinned to a SHA-256 and refuse to run on a mismatch. They install
only on the disposable runner.

Not covered by CI: HDR, mixed-DPI monitors, scale 200% and above (the runner's
virtual GPU tops out at 1920x1080), exclusive-fullscreen games, real GPUs.

## Linux and macOS

Same idea when those backends land: a headless session (a virtual display with
PipeWire and the desktop portal) and `selftest` as the oracle.
