# Virtual camera and virtual microphone

Spec: `design/STUDIO.md`, section "Virtual camera and virtual microphone". This file is the research
record and the decisions. Code: `crates/studio-vcam` (platform neutral core and Linux/Windows helpers),
`crates/studio-vcam-mf` (Windows media source DLL), `crates/studio-vcam-ffi` (C reader for macOS),
`apple/macOS/CameraExtension` (macOS extension). CI: `.github/workflows/vcam.yml`.

## One design on every OS

SnapEye (the producer) writes finished BGRA pictures into a **shared-memory frame ring**
(`studio_vcam::ring`): three slots, a seqlock per slot, a header with the format, a format generation
counter, a write count and a heartbeat. The per-OS camera source is the consumer. Readers never block
the producer; a slow reader skips frames (counted); a torn copy (the producer lapped the reader during
the copy) is detected and retried; a format change bumps the generation. `Session` letterboxes
whatever SnapEye sends into the camera format, applies mirror/flip, and swaps in the **no-signal card**
when the feed is quiet for 750 ms; `RingReader` (reader side) also shows the card when the ring is
missing, closed, or its write count stands still for 1.5 s (producer crashed). Default format is
**1280x720@30**, capped at **1920x1080@60**, sizes even. Health states: off, idle (nobody reading),
live, no signal, unavailable. The on-air indicator is lit for idle/live/no signal.

The source choice (program, preview, a saved layout, slides only, the Windows quick-mode overlay) is
SnapEye's: whichever output the user picks is what is sent to `Session::send_rgba`.

## Windows camera: Media Foundation virtual camera

- API: `MFCreateVirtualCamera(SoftwareCameraSource, Session lifetime, CurrentUser access, name, CLSID)`.
  No driver. The source is a COM in-process server (`studio_vcam_mf.dll`, a small cdylib) implementing
  `IMFMediaSourceEx`, `IMFGetService`/`IKsControl` and one `IMFMediaStream2` (NV12, 640x360 to 1080p60).
  The Windows Frame Server loads it.
- Registration: per user, `HKCU\Software\Classes\CLSID\{6E7B2D1C-5A0F-4C57-9F2E-5E4B1B6A7D31}`
  (`register_source`; `Scope::Machine` writes HKLM when elevated). Unregistration deletes exactly that
  key. Session lifetime means Windows removes the camera when SnapEye exits or crashes; the DLL and key
  are removed by the uninstaller and by "turn off".
- The ring file is under `%ProgramData%\SnapEye\vcam\` because the Frame Server runs as a service and
  cannot read a per-user folder; the folder gets read access for LOCAL SERVICE and Users only. The DLL
  maps it read-only.
- Needs Windows 11 (Microsoft lists build 22000 as the minimum client; SnapEye requires 22621, 22H2, as
  the spec says, because the API was only dependable from there). **Older Windows: SnapEye shows
  "the virtual camera needs Windows 11 22H2 or newer; use OBS Virtual Camera next to SnapEye".** SnapEye
  does not install an unsigned driver, and a signed kernel/DirectShow filter route is not worth shipping.
- Limits to say plainly: apps that only enumerate DirectShow cameras (some old tools) may not list a
  Media Foundation virtual camera; Zoom, Teams, Meet in Chromium browsers, OBS (Windows Capture Device
  via Media Foundation) do.
- Packaged vs unpackaged: unpackaged works with `CurrentUser` access; MSIX-packaged apps declare the
  source through `Package.appxmanifest` instead (not needed for the DMG-style installer or MSI).
- Hosted runner: `windows-latest` is Windows Server; whether it has the Frame Server and accepts
  `MFCreateVirtualCamera` is not documented. `scripts/ci/vcam-windows.ps1` prints the build, the
  services and the result, and **fails with exit 3 if the camera cannot start**. If the first CI runs
  show Server cannot, the job becomes "build + register/unregister + COM class activation test" and
  the camera readback moves to the manual checklist below; this file will say so.

## Windows microphone: virtual audio cable as the sink (decision)

A virtual microphone needs an audio driver. Options weighed:
1. **Ship our own driver** (a SysVAD-derived virtual audio device, MS-PL sample). Needs a kernel-mode
   signature: an EV code-signing certificate and a Hardware Dev Center attestation/WHQL submission for
   every driver build, and a driver that can bluescreen machines. Feasible later; not now.
2. **Bundle a third-party cable**: VB-CABLE is donationware with redistribution restricted; not allowed
   without a licence. The MIT-licensed *Virtual Audio Driver* (the one CI uses) is redistributable but
   its signing certificate must be trusted by the user, which is not acceptable to ask casually.
3. **Recommended (implemented):** SnapEye sends program audio to a virtual cable the user installs
   (VB-CABLE, VoiceMeeter, Virtual Audio Driver); the meeting app picks the cable's capture end as its
   microphone. `studio_vcam::cable::find_cable` finds a known cable among the output devices and
   `guidance` produces the setup text. The audio engine (`studio-audio-rt`) owns the actual output
   device selection; the Studio UI shows the cable name and the "pick X as your microphone" line.
Licence/signing implications: nothing is bundled, so there is no redistribution licence or signing
duty. CI cannot loop audio through the Windows driver reliably, so the Windows round trip is manual.

## macOS

See `apple/macOS/CameraExtension/README.md`: CoreMediaIO camera extension (system extension, sandboxed,
app group ring, approval once), Developer ID is the supported route, Mac App Store to be confirmed at
first submission. Audio: recommend BlackHole (no Audio Server plug-in shipped: it needs an admin
install outside the sandbox).

## Linux

- Camera, preferred: a **PipeWire video node** (`Video/Source`, node name `snapeye-camera`) made by a
  GStreamer `pipewiresink` pipeline fed by the pump (`PipewireSink`). Needs `gstreamer1.0-pipewire`.
  Browsers and apps that use the camera portal see it.
- Camera, compatibility: **v4l2loopback** where the module is installed: `V4l2Sink` sets YUYV with
  `VIDIOC_S_FMT` and writes frames. SnapEye never loads kernel modules; the UI says how to install it
  and shows which routes are present.
- Microphone: `VirtualMic` loads a `module-null-sink` and a `module-remap-source` over its monitor with
  `pactl` (PipeWire's PulseAudio server or PulseAudio), and unloads both on drop.

## Not possible

iOS, Android and the browser: the platforms do not let an app add a system camera or microphone.
`capability::capability` returns the exact status text for each case and tests pin it.

## What CI proves and what is manual

| Check | Where |
|---|---|
| Ring: overrun, underrun, format change, torn-frame stress with concurrent readers, file-mapped ring | `cargo test -p studio-vcam` on Windows, Linux, macOS |
| Pixel work, mirror/flip, YUV, no-signal card, health, session, clamp to 1080p60, capability text, cable detection | same |
| Linux: camera read back through V4L2 with ffmpeg: pattern quadrants, resolution (640x360, 720p, 1080p), frame rate, no-signal card, feed-stop card, module removal leaves no device | `vcam.yml` linux-camera |
| Linux: PipeWire node appears (pw-dump), frames read back with GStreamer, node gone afterwards | linux-pipewire-camera |
| Linux: virtual microphone: source appears, a 1 kHz tone played into the sink is recorded back, devices removed after | linux-microphone |
| Windows: Media Foundation camera read back through SnapEye's own capture path, resolution, rate, no-signal, registration and ring folder removed | windows-camera (see the hosted-runner caveat above) |
| macOS: extension compiles unsigned, plist and C reader checked | macos-extension |
| macOS approval, Zoom/Teams/Meet/OBS on every OS, Windows cable round trip | manual checklists (this file and the macOS README) |

### Manual checklist, Windows
1. Windows 11 22H2+: turn on the virtual camera in Studio; open Camera app: "SnapEye Camera" lists,
   shows the program picture; turn off: it disappears at once.
2. Zoom, Teams, Meet in Edge/Chrome, OBS: pick it; 720p30 default, 1080p30/60 offered.
3. Kill SnapEye from Task Manager: the camera disappears (session lifetime).
4. Uninstall: `reg query HKCU\Software\Classes\CLSID\{6E7B2D1C-5A0F-4C57-9F2E-5E4B1B6A7D31}` finds
   nothing and `%ProgramData%\SnapEye\vcam` is gone.
5. Install VB-CABLE, pick it as the virtual microphone output in Studio, pick "CABLE Output" in Zoom,
   speak or play a clip: the meeting hears the program audio.
6. Windows 10: Studio says the virtual camera needs Windows 11 22H2 and names OBS Virtual Camera.

### Manual checklist, Linux
Zoom/Chrome/Firefox/OBS list the camera (PipeWire portal route and `/dev/videoN` route), the
microphone appears in the app's input list, both vanish when SnapEye turns them off.

## Finding: why `IMFVirtualCamera::Start` returned E_NOINTERFACE (2026-12-03)

`MFCreateVirtualCamera` for a software camera source takes the CLSID of an **activation object**
(`IMFActivate`), which the Frame Server creates and asks for the media source. The DLL used to
register the media source class itself, so the Frame Server's `IMFActivate` query failed with
0x80004002 on the hosted Server 2025 runner. `studio-vcam-mf` now serves an `IMFActivate` object
(`activate.rs`) whose `ActivateObject` returns the source; the direct-source test goes through it.
Whether the hosted runner can then run a virtual camera is proven only by the next wave.

## Hosting in Studio

Studio's camera switch hosts Windows (Media Foundation) and Linux (`LinuxCamera`: v4l2loopback when
present, else a PipeWire node) for the program or the preview. The microphone switch hosts the Linux
`LinuxMic`; on Windows it plays the program audio into a detected virtual audio cable (`CableOut`,
cpal). Layout and slides-only sources render the scene on its own for the camera
(`Engine::render_scene_frame`). macOS needs the signed app that embeds the extension, which is the owner's signing step.
