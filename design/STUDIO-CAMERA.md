# Studio camera control and colour matching: what is built, how it is tested, what needs real cameras

Crates: `studio-color` (pure colour science, also checked for wasm32, iOS and Android),
`studio-camera` (control back ends, moves, presets, hardware-first matching, the Cameras surface),
and a per-source colour stage in `studio-video` (`colorstage.rs`, `color.wgsl`, `Program::set_source_grade`).

## Colour (`studio-color`)

- sRGB and Rec.709 transfer functions, linear light, XYZ, CIELAB, OKLab, **CIEDE2000** (checked
  against the published Sharma/Wu/Dalal test pairs).
- White balance: grey world, white patch (max-RGB retinex), neutral-area search, colour temperature
  and tint of the estimated light.
- Statistics: histograms, percentiles, luma, mean chroma; exposure and contrast difference in stops;
  histogram (distribution) matching into a monotone curve; a slope/offset/power fit from percentiles.
- `Grade` = 3x3 matrix (linear light) then CDL (slope, offset, power, saturation, linear light) then an
  optional 3D LUT on encoded values. `.cube` read and write (3D only; 1D LUTs are refused with a clear
  error). `Grade::bake_lut` turns matrix and CDL into a LUT.
- Chart: a locator for a 24-patch chart that tolerates rotation, perspective and a chart held upside
  down (connected flat regions, hull corners, a homography, the neutral ramp tells white from black),
  and a solver (least-squares matrix with a ridge, then per-channel curves on the neutral ramp,
  keeping whichever has the lower mean CIEDE2000). Reference values are the widely published sRGB
  renderings of the Classic chart (numeric facts, written from the public tables); real charts vary by
  batch and age, so matching one camera to another with the same chart does not depend on them.
- Scopes as pure functions: luma waveform, RGB parade, vectorscope, histograms.
- `MatchSession`: solves from the two pictures (white balance from neutral areas, one tone fit on luma
  percentiles of the white-balanced picture, saturation from mean chroma measured after the rest), then
  applies it with smoothing, a dead band, a bound on the change per second, cut/camera-move detection
  and a lock.

## Compositor (`studio-video`)

`Program::set_source_grade(id, Some(&grade))` applies the grade to every frame of a source **before**
keying and compositing, in linear light. The live program and the edit-list re-render both draw through
`Program`, so they are identical by construction (tested). The GPU stage equals the CPU reference
`Grade::apply_rgb8` (tested on a software adapter with a tolerance).

## Camera control (`studio-camera`)

`CameraControl` reports capabilities (supported / range / step / auto per control, and PTZ abilities) so
the UI hides what a camera lacks. Back ends: VISCA over UDP and over any byte stream (a serial port the
host opens), ONVIF PTZ and imaging (SOAP, WS-Security UsernameToken digest, the camera's own clock),
NDI PTZ (`NdiPtzApi`, implemented by `studio-io` over the runtime it loads), UVC through the OS
(Windows `IAMCameraControl`/`IAMVideoProcAmp`; Linux V4L2 through three `ioctl`s, with the control mapping, auto switches and pan/tilt/zoom in an OS-neutral layer tested against a fake driver; macOS has no back end, see below), a real serial port for VISCA (`serial.rs`: termios on macOS and Linux, `CreateFile` on Windows), and a
digital zoom/crop fallback. Smooth moves are speed-limited and eased (monotone per axis); presets are
kept per scene and recalled with the scene.

`HardwareMatch` adjusts the camera first (white balance, exposure) with a secant search that learns each
control's units and direction, then hands the remainder to `MatchSession`. Nothing changes while the
camera is on air or the match is locked.

## Tests (all in CI, no camera, no GPU except the stage test)

- VISCA: exact command bytes, reply parsing, errors, retries, timeouts, capability discovery, UDP
  framing end to end, a simulated camera that keeps state. ONVIF: a real HTTP/SOAP simulator that checks
  the digest (against the OASIS example), nonce reuse, clock window, PTZ, presets, imaging.
- Matching: synthetic multi-camera feeds with known errors (white balance warm/cool/green, exposure
  over/under, gamma, saturation, all at once, a chart rendered under each) asserting CIEDE2000 between
  the matched feed and the reference, stability under noise, bounded change per second, lock, cut
  handling; closed-loop hardware-first matching against simulated cameras whose pictures depend on
  their settings.

- V4L2: the mapping, auto switches (exposure uses the menu values 1 and 3, the others a boolean), range
  checks, step snapping, disabled controls, pan/tilt/zoom and speeds, the `uvcvideo` habit of refusing
  absolute exposure in auto mode, and the three `ioctl` request numbers against the kernel header values
  (`tests/v4l2.rs`, every OS). Serial VISCA runs through a pseudo-terminal pair against the VISCA
  simulator (`tests/serial.rs`, macOS and Linux): real termios, read time-outs, raw bytes with the high
  bit set, a silent camera.
- Colour: Display P3 and Rec.2020 matrices (computed from primaries, checked against the published
  ones), PQ and HLG, a gamut compress that keeps hue; side-by-side, split and difference pictures with
  mean and 95th-percentile CIEDE2000; scopes drawn to RGBA with graticule (`tests/gamut_compare.rs`).

## What only real cameras and eyes can judge

- Whether a real camera's WB, gain, shutter and iris controls behave like the simulated ones (units,
  direction, how long a change takes to show: `HwConfig::settle_s`). The secant search is built to
  tolerate unknown units and direction, but real cameras have dead zones and auto modes that fight.
- Whether VISCA/ONVIF/NDI dialects of specific models match the specification (Sony, PTZOptics,
  Panasonic, Axis, Bosch and others differ). Real position limits (`visca::Limits`) differ per model.
- A real chart under stage lighting (metamerism: a chart that matches under one lamp may not under
  another), a real lens and sensor noise, rolling shutter and LED flicker.
- Whether the result **looks** cohesive: skin tones, the look of the match between a warm and a cool
  camera, whether a correction is visible as banding in 8-bit footage. CIEDE2000 below about 2 is a
  small difference; eyes decide whether that is good enough for the church's cameras.
- Windows UVC: `WinUvc` is compiled in CI but has no camera to run against. Linux: the `ioctl` device
  (`v4l2::dev`) compiles and its numbers are checked, but the runners have no webcam and no
  `vivid`/`v4l2loopback` module, so one real `/dev/video0` is the manual check.
- macOS webcams: no back end. AVFoundation has no exposure, focus, white balance or zoom control for
  a USB webcam on macOS (those exist on iPhone and iPad only); the real route is UVC control transfers
  through IOKit USB, which is unbuilt. The Cameras tab shows no controls for such a webcam.
- Serial VISCA on Windows (`CreateFile` plus `SetCommState`) compiles and lints in CI but has no COM port
  and no camera; a real adapter is the manual check. Unix serial is proven on a pseudo-terminal only.
- HDR and wide-gamut: the maths is tested, but the matcher and the GPU colour stage still work in
  sRGB/Rec.709 working space; footage in P3 or Rec.2020 must be converted first (`gamut::convert`).
- The statistical match assumes both cameras see (roughly) the same scene; two cameras on different
  shots need the chart method or manual grade.

## IP cameras with a web dashboard (control half)

`vendor::Profile` (JSON) describes one brand: how to read and set each control, how to drive PTZ
(vector or per-direction requests), presets, an optional token sign-in, how to recognise the brand,
and where its documentation is. `HttpCamera` runs a profile and implements `CameraControl`; `http::Client`
signs in with Basic or Digest as the camera asks. Profiles live in `src/vendor/profiles/*.json`; adding a
brand is a profile plus a simulator handler plus a test. `factory::standard` builds a back end from a setup
form (`cam_add`), reading `user:password` from the credential store by account name. `vendor::dashboard_panel`
gives the UI what it needs to open the camera's own page (URL, embeddable or not, credential account).

Everything vendor-specific here was written from public documentation as we understood it and has only been
run against our own simulators: the first real camera of each brand is expected to teach us something.

## Picture capture on Linux and macOS (`studio_video::gstcamera`)

The pictures (not the controls) of a camera come through `CameraProvider`. Windows uses Media Foundation; Linux and macOS run `gst-launch-1.0` as a separate process (`v4l2src` or `avfvideosrc`) that converts and scales to RGBA at the requested size and writes frames to a pipe, so SnapEye links no GStreamer code. Open a camera as `id`, or `id#1920x1080@25`; ids are `/dev/videoN`, `avf:N`, `test` and `test:<pattern>`. Controls for the same camera are the separate `CameraControl` back ends above: V4L2 pairs with `/dev/videoN`; macOS webcams have none.
