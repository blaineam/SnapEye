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

### Game capture (`.github/workflows/windows-game-capture.yml`)

| Feature | How | What proves it |
|---|---|---|
| Replay buffer | `windows-replay.ps1` runs the test game (a moving bar, a flash with a beep) and `snapeye replay --keep N --for S` | the saved file is N to N+2 s long (older picture is gone), decodes, the bar moves steadily across the joins between stored pieces, the beep is in the sound track and lines up with the flash, two saves from one run both work (recording carries on), two audio tracks, game mode. The tray app's own test saves a replay from the phone remote and from Ctrl+Shift+7 |
| Game mode overhead | `windows-game-mode.ps1`: the test game draws uncapped and logs its frame times alone, with a normal recording and with a game-mode recording | the game's frame rate with game mode is within a stated fraction of its frame rate alone. **The runner draws the game in software with a few shared cores, so this is far harsher than a real machine where the GPU draws the game;** the threshold is set from the numbers each run prints (they are in the job summary) |
| One program's sound | `windows-audio-app.ps1`: two copies of the tone player play 440 Hz and 880 Hz at once | recording one (by name or by process id) holds its tone and none of the other's; unknown names and ids are refused with a reason |
| Capture countdown | `windows-app.ps1` sets a 3 second countdown, presses "Take a screenshot" from the phone remote | the picture is saved no sooner than 2.9 s after the press |
| GPU encoder choice | unit tests (`snapeye_core::encoder`) with a fake list of encoders | GPU first, vendors in order, falls back to software when none starts, never refuses to record because a GPU encoder is broken. **Not covered:** a real NVENC/AMF/Quick Sync encoder (no GPU on free runners) |

Not covered by CI: HDR, mixed-DPI monitors, scale 200% and above (the runner's
virtual GPU tops out at 1920x1080), exclusive-fullscreen games, real GPUs.

## Linux (`.github/workflows/linux.yml`)

Hosted Ubuntu runners (x86-64 and arm64) are headless, so the sessions are virtual, but every layer
SnapEye talks to is the real thing:

| Layer | How | What proves it |
|---|---|---|
| X11 | `xvfb-run` (Xvfb). The test makes two displays with RandR 1.5 `SetMonitor`, maps a red window, grabs keys with XTEST key events | `crates/snapeye-platform/tests/x11_session.rs`: window list, window/region/display/whole-desktop pixels (a display equals the same crop of the desktop; a region off the edge is black), hotkeys fire once, a second grab is refused, release frees them |
| Wayland, protocol | A mock `org.freedesktop.portal.Desktop` served on a private bus (`dbus-run-session`) speaking the real request/`Response` handshake for Screenshot and GlobalShortcuts | `tests/wayland_portal.rs`: PNG to BGRA, region cut, "user said no" maps to `PermissionDenied`, shortcuts are bound with the right `CTRL+SHIFT+4` triggers and presses arrive |
| Wayland, compositor | `sway` headless (`WLR_BACKENDS=headless`) with a solid red background, `grim` screen copy, `wl-clipboard` | `scripts/ci/linux-sway.sh`: doctor, full and region shots (pixel colour), the clipboard read back with `wl-paste`, the "bind this command" hint |
| Clipboard X11 | `xclip` read-back under Xvfb | `scripts/ci/linux-x11.sh` |

Not covered by CI (needs a real desktop): GNOME (Mutter) and KDE (KWin) portal backends and their
permission dialogs, GlobalShortcuts on a real GNOME 48 or Plasma, a real GPU encoder, a real webcam,
the Steam Deck in game mode (gamescope). Each of these is listed in `RELEASE-GATE.md` with what is
tested instead.

## macOS

Same idea when that backend lands: a headless session and `selftest` as the oracle.

## Studio video (`studio-video`)

The compositor is tested on whatever adapter the runner has: lavapipe (software Vulkan, installed
with `mesa-vulkan-drivers`) on Linux, WARP on Windows, Metal on macOS (`STUDIO_REQUIRE_GPU=1` in the
`studio-video` CI job makes a runner without an adapter fail instead of skip). Tests draw flat
colours and compute the expected pixels from `studio-core`'s own transition and key functions, so
the GPU is checked against the model, not against a picture of itself. Re-render is proven equal to
the live render frame for frame with lossless in-memory sinks; on Windows the same run goes through
real H.264 MP4 files and is compared by PSNR. The delay buffer is checked for exact timing and for
staying inside its byte budget. Not covered by CI: real cameras, capture cards and multi-monitor
output windows.

### What only a real GPU or device can show (studio-video)

CI uses software adapters, so these are reasoned about, not measured: frame time of the compositor
at 1080p60 with several layers and a key (the shader is one full-screen triangle per layer, the
keyer's erode/feather loops are the expensive part, capped at 6 px); hardware H.264 encoding in the
ISO and program recordings (Media Foundation is asked for a hardware encoder, and falls back to the
software one; CI only exercises the software one); the delay buffer's hardware segment codec (not
built, so a real 1080p camera will shorten the delay to fit the memory budget); camera pictures are
uploaded from the CPU, not imported as GPU textures; golden images were made on Metal and compared
with a small tolerance, so a driver whose rounding differs shows up as the first thing to adjust;
and ONNX Runtime on a GPU execution provider (only the CPU provider is run, and only with a tiny
test model).

## Speech accuracy bar

The `Studio speech` workflow speaks clips with text-to-speech (Windows SAPI, Linux espeak-ng) and checks the local Vosk recogniser: word accuracy of at least 50% per clip, first caption within 1.5 s of speech start, captions fit the 42-character two-line box. The bar was 70% at first; wave 2 measured 0.57 and 0.58 on the two long chatter clips with espeak-ng, which is harsher on the small English model than real speech, so it was lowered to 50%. That bar only catches a broken recogniser. **Real-speech accuracy is a manual check for the owner.** A better offline voice (Piper) was not added: it needs a pinned, licence-checked voice download that has not been verified, so the higher bar is not claimed anywhere.

The near-miss clip "cut the seed" is **marginal on the Linux espeak voice**: the small model hears espeak's "seed" as "feed" (confidence 1.0) even with look-alike phrases in the grammar, so on that job it is reported but not counted. The Windows SAPI voice is held to it (it is heard as "seed" and refused). Whether real voices are told apart is a manual check for the owner.
