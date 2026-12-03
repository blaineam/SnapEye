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

### VR (SteamVR) without a headset

`crates/snapeye-fake-openvr` builds an `openvr_api.dll` from Valve's own C header
(`crates/snapeye-testkit/vendor/openvr/openvr_capi.h`, BSD-3-Clause, licence beside it). It exports
the real entry points and the `IVRCompositor` and `IVRSystem` function tables, with the layout of
the vendored header (a unit test parses the header and fails if SnapEye's table positions drift).
`GetMirrorTextureD3D11` returns a Direct3D 11 texture on the caller's device, rewritten 90 times a
second with a picture defined once in `snapeye_testkit::vrpattern`: a different base colour per eye,
a green marker in a different corner, a white square that moves, and a black hidden-area border
that the headset's mesh reports. `scripts/ci/windows-vr.ps1` points `SNAPEYE_OPENVR_DLL` at it and
checks, with `vrprobe`, that each eye's screenshot equals its pattern pixel for pixel (and is
rejected as the other eye), that each eye's recording decodes at the right size, frame rate and
motion, that `--vr both` writes two correct files, and the plain errors for no runtime, SteamVR
not running, and no headset (`FAKE_OPENVR_MODE`). `FAKE_OPENVR_FORMAT=srgb` covers sRGB mirrors.
Not covered: SteamVR itself on a real headset.

Third-party downloads in CI (the virtual display driver and its installer) are
MIT-licensed, pinned to a SHA-256 and refuse to run on a mismatch. They install
only on the disposable runner.

Not covered by CI: HDR, mixed-DPI monitors, scale 200% and above (the runner's
virtual GPU tops out at 1920x1080), exclusive-fullscreen games, real GPUs.

## Linux and macOS

Same idea when those backends land: a headless session (a virtual display with
PipeWire and the desktop portal) and `selftest` as the oracle.
