# Camera quality, picture detail and output size (Studio, iPhone and iPad)

Status 2026-12-24, build 1000099.311. Owner rule: **SnapEye never permanently caps resolution or frame rate to save heat.**
A lower value may be a default, never the only choice, and the person can always override it. Owner addition: full 4K
(3840 by 2160) for recording and streaming, as a fixed choice that heat does not lower.

This document says first what the code already limits and what can honestly be lifted, then what the setting is, then what
is proved and what needs a physical device. Where the answer is not knowable from the code it says so.

## Where to find it (build .311b)

Owner report on .309: "I don't see any option in studio to setup output or capture resolution or frame rate at all." The three
cards were only in the Settings panel. Now an **Output chip** ("Output 1080p 30") sits beside Record and Go Live (under them in the
upright phone, in the row in landscape, beside Record on the iPad) and opens `StudioQualitySheet`: what is recorded and streamed
now, the same three cards, and Recording files (Record each source separately). The Outputs panel's Recording card carries the
same entry and the size at a glance. The chip's text is `CameraQualityModel.outputSummary` (the size and rate the engine was
is making the program at, reported by the engine's `output` state item, `applyEngine`). A choice is applied at once; while a recording
runs the sheet says "Applies when this recording ends." (`waitingNote`) and the engine applies it when it ends. If a size and rate give no
picture within three seconds the engine's watchdog steps down by itself, the sheet says why and offers Try again, and the stored choice is
kept (see "Live output" below). Settings keeps the cards.

## The setting (Studio, Settings panel, three cards)

| Card | Choices | Default | Applies |
| --- | --- | --- | --- |
| Camera quality: picture size | Automatic, 540p, 720p, 1080p, 4K (2160p) | Automatic | at once (the cameras restart for a moment) |
| Camera quality: frame rate | Automatic, 15, 24, 30 | Automatic | at once |
| Picture on screen | Automatic (up to 1080p; 720p under 4 GB of memory), Full screen detail (the screen's own pixels, up to 3840 wide) | Automatic | at once |
| Recording and streaming size | Automatic (1080p), 720p, 1080p, 4K (2160p) | Automatic | at once (after a running recording ends) |

* **Automatic is exactly what ran before** (`CameraPlan.steps`, `CameraPlan.startStep(cameras:)`, `CameraThermal`, the budget
  steps in `StudioCameraRig.fit`): 720p at 30, then 24, then 15, then 540p, one step down for three or more cameras, lower when
  the capture system or `ProcessInfo.thermalState` says the device is warm. Unchanged, and tested unchanged
  (`CameraQualityTests.testAutomaticIsTheStepsAsTheyWere`).
* **A fixed size or rate is never lowered by heat or by the number of cameras.** `CameraPlan.step(_:quality:)` replaces a fixed
  part of the step with the choice; with both fixed `CameraPlan.lastStep(quality:)` is 0 (no step exists to go down to),
  `startFloor` ignores heat and the camera count, the heat reports (`CameraHardwareEvent.pressure`) are still received (for the
  note and the unchanged Automatic behaviour) but never reconfigure fixed cameras, and `StudioCameraRig.fit` does not treat the system's "can run only for a while"
  pressure cost as a reason to lower. A part left on Automatic still follows the steps (a fixed 1080p with the rate on
  Automatic still goes 30, 24, 15; the size stays 1080p).
* **Heat is still said, honestly.** `CameraThermal.note(step:quality:)` tells the person the device is warm or hot, that their
  quality is fixed and was not lowered, and (when hot) that the system may stop the cameras. If the system itself interrupts a
  camera for pressure (`videoDeviceNotAvailableDueToSystemPressure`) the existing hold `CameraHold.pressure` says so on the camera.
  SnapEye does not hide or pre-empt that.
* **Only what works is offered.** The menus are built from each camera's real formats (`CameraQualityMenu`): a size or rate no camera
  has is shown switched off with the reason, never replaced by another. A fixed size picks a format of exactly that height and
  16:9 (`CameraPlan.pickExact`); if a camera has none it is held with `CameraHold.qualityNotOffered`, never run smaller.
* **Persisted** in `UserDefaults` (`studio.cameraQuality`, `studio.pictureDetail`, `studio.outputSize`), read before the cameras
  and the engine start. A stored value that is not one of the choices reads as Automatic. A saved 4K output size that the device
  cannot make today (less memory, no 4K encoder) is dropped back to Automatic and the setting shows why.

## Findings, per limit

### (1) Camera capture: 720p30, steps 24, 15, 540p

*What stopped it:* only SnapEye's own choice. `CameraPlan.steps` all have `maxHeight <= 720`, `pickFormat` takes the tallest format not
over the step, the engine had been fed 720p ("nothing above it is asked for"). Nothing in AVFoundation stops 1080p or 4K capture.

*Can the setting lift it?* Yes, to what the camera offers. Fixed choices: 540p, 720p, 1080p, 4K (2160p) at 15, 24, 30 or 60.
60 is opt-in (the owner's rule: hot is fine if the person chose it and it does not crash). It is never the default and never chosen by
SnapEye, heat never lowers it, and it is offered only where a camera format really does 60 (and, beside other cameras, a
multi-camera format does); otherwise it is shown off with the reason.

## 60 pictures a second

* **Cameras:** the 60 choice asks for a format whose rate range reaches 60 (`CameraQualityMenu.rates`, `CameraPlan.pickFormat`).
  Many iPhone back cameras have 1080p60; 4K60 exists on recent ones but usually not as a multi-camera format (then that camera runs
  alone, as for any alone-only format). Asked of the system at run time; not tested on a device here.
* **Engine:** the turn was 33 ms (`FRAME`), so the program topped out at 30. Now `studio_host::set_program_fps(60)` (FFI
  `snapeye_studio_set_program_fps`, called by the app only when the person chose 60) makes the turn 16.7 ms and the project 60.
  Any other choice leaves 33 ms and 30 exactly as before (`tick_period_for`). It applies at once (see "Live output").
* **Recording and streaming:** the recording follows the project's rate; destinations are raised to 60 with 1.5x the bitrate
  (capped at `STREAM_KBPS_CAP`) by `with_size_override`. Whether a destination accepts 60 (most live services take it up to
  1080p; some cap at 30) and whether the hardware encoder takes 4K at 60 (H.264 level 5.2) is the service's and the chip's: the
  encoder is asked at run time for 4K, and a stream the service refuses fails with its own message. **Not tested on a device.**
* **Remote camera links** carry what the phone sends; unchanged.

## Crash safety (guards)

4K and 60 move about 33 MB frames up to 60 times a second through several copies; an app that runs out of memory is closed by the
system, which loses the recording. What stops that, all tested:

* `QualityGuard` (SnapEyeKit): 60 needs 4 GB, and 4K (camera or output) with 60 needs 8 GB; otherwise the choice is shown off with
  the reason, `chooseSize/chooseRate/chooseOutput` refuse it, and a saved choice from a bigger device returns to Automatic for the
  rate. **The memory figures are judgements, not measurements**; they are constants to move after trying an iPhone 18 Pro Max.
* Memory warning (`UIApplication.didReceiveMemoryWarningNotification`): at a heavy choice (4K, 60 or full picture detail) the on-screen
  pictures go back to the usual size and `CameraDirector.memoryWarning(heavy:)` stops every camera with the hold `.memory` (said in
  words, nothing restarts by itself; a camera switched on or a new quality starts them again). Automatic and light choices are
  unchanged.
* The system's own pressure stop is shown as before (`.pressure`) and a fixed quality is not lowered by it.
* The engine never repays a late turn at full speed: `next_tick` drops turns missed by more than four periods, so a device that
  cannot keep up falls behind steadily instead of running flat out (tested).
* Buffers stay bounded as before: late camera pictures are discarded, not queued.

*What the cameras can reach on real hardware.* Asked of the system at run time (`AVCaptureDevice.formats`), never from a list of
models, so what follows is what the code relies on, not a table of devices:

* An iPhone or iPad back camera offers 1080p and 4K formats at up to 30 and usually 60 pictures a second (this is common
  knowledge of the platform, not read from this code; the app asks the real formats). The front camera's top size differs by model.
* **Multi-camera sessions only allow formats the system marks `isMultiCamSupported`.** Which formats those are is a property of
  each device and not known from the code. Whether a given phone marks 1080p or 4K as multi-camera is **unverified here** and
  needs a physical device. The setting handles both outcomes without guessing:
  - the size is in a multi-camera format: it runs beside other cameras (`CameraQualityOffer.together`);
  - it is only in a format the system does not allow in a multi-camera session: it is offered with the line "Works with one camera
    at a time on this device", and then runs **in a session of its own**. The newest camera has the cameras, the others are paused
    with `CameraHold.qualityAlone` ("only one camera can run at a time at this camera quality ... choose a lower quality") and come
    back when it is switched off. `CameraPlan.choose(..., alone:)`, `StudioCameraRig.attach` (`addAlone`).
  - no format at all: switched off with the reason.
* The hardware budget (`AVCaptureMultiCamSession.hardwareCost`) can still say several cameras at a fixed size do not fit. A fixed
  choice is then never stepped down: the camera that does not fit is held with `CameraHold.qualityTooMuch` and says which setting
  to lower. Automatic still steps down as before.
* Cost of 4K frames on the capture path: 32BGRA 4K is 33.2 MB a frame. Each frame is copied out of the capture buffer into `Data`
  (`StudioCameraRig.Unit.captureOutput`), then once more across the FFI into the engine (`snapeye_studio_source_frame_bgra_rotated`).
  At 30 a second that is about 2 GB/s of copying per camera before the engine touches it. Whether a phone does that without
  throttling is **not measurable on this Mac** and is a question for the owner's phone. Nothing here removes the copies; they are
  noted as the first thing to cut (a shared pixel buffer) if 4K proves too heavy.

### (2) iPhone Studio picture (program and preview handed to the screen): 1920 by 1080, or 1280 by 720 under 4 GB

*What stopped it:* `StudioController.viewSize(longEdge:memory:)` capped the pictures the engine hands the screen (it scales the
program and preview down to the view size every tick, `view_size` and `scale_within` in `studio-host`, and reads them back to the
phone). The cap is a choice ("battery and copies, not looks"), not a hardware limit, and it does **not** limit recording or
streaming: those are made from the engine's canvas, not from the view picture (proved by the test
`recording_through_the_host_is_made_at_the_canvas_size`, which already showed the recording is made at the canvas size).

*Can the setting lift it?* Yes: "Picture on screen" has Automatic (the old cap) and Full screen detail (the screen's own pixels, up
to 3840 wide, on any device). `PictureDetail.viewSize` is pure and tested; `snapeye_studio_set_view_size` is an atomic and takes
effect on the next picture. The on-screen picture need not be 4K for the output to be 4K; the iPhone's screen is about 2868 pixels
on its long edge, so "Full" is at most that on the phone and up to 3840 on an iPad or an external display. The cost is memory and
battery (each program or preview picture at 2868 by 1612 is 18 MB), which is why the person chooses it.

### (3) The engine canvas, the recording and the stream output size

*What the engine does.* The program is rendered at the project's canvas (`Project.canvas`, 1920 by 1080 by default;
`VideoEngine::at_canvas_size`, built when the engine starts). Recording is made at the canvas size
(`recording_through_the_host_is_made_at_the_canvas_size`, manifest `canvas_width`/`canvas_height`). A destination is encoded at its own
`DestSpec.width/height` (default 1280 by 720; each preset in `studio-io/src/presets.rs` is 1280x720 or 1920x1080) and the program is
scaled to that. There was **no way in the app to change the canvas, and no control for a destination's size**, so 1080p was the
ceiling for recording and 1080p (or 720p) for a stream.

*What was changed.* `snapeye_studio_set_output_size(w, h)` (`studio_host::set_canvas_override`): the person's chosen size becomes
the project canvas every time the engine starts (including a saved project opened later: the canvas is part of the saved project, so
the override is applied in `start`, the same place the test-machine overrides are), and `studio_io::broadcast::with_size_override`
encodes every destination at that size with the bitrate raised in step with the picture area (never lowered, capped at 51 000 kbps).
A new size applies **at once**, while Studio runs (see "Live output"); it used to wait for the next launch.

*What 4K costs in the engine (measured on this Mac, not on a phone).* A 4K frame is 33.2 MB (RGBA). Per tick the engine renders on
the GPU, reads the program back, then makes: the scaled view copy, the recording copy, the stream copy (`out.for_stream().clone()`),
and the encoder's pixel buffer copy. That is on the order of five frame copies a tick, about 5 GB/s of memory traffic at 30 a second.
**Proved here:** the host starts at a chosen 4K canvas and a recording is made at 3840 by 2160
(`crates/studio-host/tests/output_size.rs`, a real recording through the host on this Mac's adapter and
encoder). **Not proved:** that a phone sustains it, or for how long, or how hot it gets: that needs the owner's phone.
The setting never lowers it either way (the rule), and says in the card what it costs.

*What stops it where it cannot run.* `OutputSize.unavailable(memory:encoder4K:)`:
- memory under 6 GB: the choice is switched off with "This device does not have enough memory for a 4K program". The figure is a
  judgement (33 MB frames, several alive at once, the app is killed when it runs out), **not a measurement**; it is a constant
  (`OutputSize.memoryFor4K`) to move once the owner's phone has been tried. It is not about heat.
- the system's H.264 encoder does not take 3840 by 2160 (`VTCopySupportedPropertyDictionaryForEncoder`, asked at run time):
  switched off with the reason.

### (4) Recorded output

`MP4Writer` (`apple/SnapEyeKit/.../MP4.swift`) writes H.264 through `AVAssetWriter` with `AVVideoAverageBitRateKey` =
width x height x 4 bits (33 Mbit/s at 4K, about 250 MB a minute) into an MP4. H.264 at 3840 by 2160, 30 a second needs level 5.1 (the
writer sets no profile level, the system picks). Every iPhone and iPad with a hardware H.264 encoder that takes 4K can write it; the
run-time probe above decides. HEVC (smaller files) is not used by the Studio's recorder today and is not part of .311.
The isolated per-source recordings (each camera kept as its own file) are written at the camera picture's own size, so a 4K camera
makes a 4K isolated file.

### (5) Streaming

`LiveEncoder` (`LiveVideo.swift`) is VideoToolbox H.264, Main profile, auto level, at the destination's size and bitrate; RTMP and
SRT carry it as is, WHIP carries it as WebRTC video. 4K H.264 over RTMP/SRT is supported by the protocols and by `DestSpec`
validation (up to 7680 by 4320). **What the destination accepts is not something this code can know**: the presets table only holds
sizes read from services' published pages (nothing above 1920 by 1080), so no 4K service claim is made. The card says a service may
refuse a size it does not take; the stream then shows the service's refusal as the destination's own error. A destination that was
set up with its own larger size keeps it (`with_size_override` raises, never lowers a bitrate). Proved: the override arithmetic (`crates/studio-host/tests/output_size.rs`). The validation range (up to 7680 by 4320)
is read from `Broadcast::add`, not separately tested. Not proved: a real 4K
ingest by any service.

### (6) Remote camera links (a phone as a camera for another SnapEye)

`WebRTCCameraLink` (the phone that is the camera) takes the largest format up to 1920 wide and at most 30 a second
(`apple/iOS/App/WebRTCCameraLink.swift`, the lines marked "Largest format up to 1080p"). **Not changed in .311.** What a 4K link needs:
(a) the cap lifted on the sending phone and a choice there, (b) the encoder's bitrate raised (the WebRTC sender defaults suit 1080p
and would blur 4K), (c) the receiver (`LiveH264Decoder` through VideoToolbox, `phone_decode.rs`) checked at 4K (no size limit was
found in the code; not tested), (d) enough link bandwidth on the local network, and (e) the receiving Studio's canvas at 4K or the
extra detail is scaled away. None of this can be proved without two devices on a network, so the Studio camera quality setting does
not claim it: it covers the Studio's own cameras only, and the card does not mention phone links.

### (7) Not covered in .311

* The Mac app (`apple/macOS`, `MacCameras`) has its own camera code and no step-down; its cameras are not limited to 720p by the
  rig this setting controls. Not changed. The Mac Studio's canvas is the project's; the output size choice is iPhone and iPad.
* Android has no Studio camera rig.
* HEVC recording and streaming, a live canvas change (needs an engine restart).

## What is proved and what needs a device

| Claim | Proved by | Needs a physical device |
| --- | --- | --- |
| Automatic is unchanged | `CameraQualityTests.testAutomaticIsTheStepsAsTheyWere`, `CameraRigTests` (all unchanged and passing) | no |
| A fixed quality is not lowered by heat, camera count or cost "pressure" | `testHeatAndCameraCountDoNotLowerAFixedQuality`, `testAFixedQualityIsTheSameOnEveryStep`, `testAHotCostDoesNotLowerAFixedQualityButAnOverBudgetOneRefusesTheCamera` | no |
| A part left on Automatic still follows the steps | `testAHalfFixedQualityFollowsTheStepsInTheOtherPart` | no |
| Only offered sizes and rates are listed, with reasons, never a silent substitute | `testTheMenusShowOnlyWhatTheDeviceCanDoWithTheReason`, `testAFixedHeightIsExactAndNeverBecomesASmallerPicture`, `testACameraWithNoSuchPictureWaitsAndTheOthersRun` | which formats a real camera has |
| One-camera-at-a-time for a size the multi-camera session lacks | `testAPictureThatOnlyRunsAloneTakesTheCamerasAndGivesThemBack`, `testChooseWithCamerasThatRunOnlyAlone` | whether a given phone marks 4K as multi-camera |
| Live apply, persistence | `testChangingTheQualityPutsTheRunningCamerasBackAtTheNewOne`, `testTheChoiceIsSavedAndReadBack` | no |
| Picture-detail cap override | `testPictureDetailOverridesTheCapButNeverBelowTheScreen` | pixel cost on a phone |
| 4K canvas in the engine and recording | `crates/studio-host/tests/output_size.rs` (Mac adapter) | whether a phone's GPU, memory and encoder sustain it |
| Destination size and bitrate at a chosen output size | `tests/output_size.rs` | a service that takes 4K |
| The setting screens | `apple/iOS/UITests/StudioQualityUITests.swift` (CI, simulator, made-up camera formats) | real formats |
| Heat when 4K runs for a long time | nothing here | **the owner's phone** |

## Live output (build .311b)

`Engine::set_output(size, fps)` (studio-video) resizes the program's targets (`Program::resize`) and changes the project's canvas and rate
(`Studio::set_output`); layers and layouts are fractions of the canvas, so scenes keep their arrangement; sources, grades, cues and the
sound are not touched. The host takes a chosen size or rate (`set_canvas_override`, `set_program_fps`) on its next turn. While a
recording is open, a recording is being prepared or a stream delay is on, the engine answers `Busy(why)`, the host keeps the choice and
reports `waiting` in the `output` state item, and applies it on the first turn after that ends. Destinations take the size when each
starts. The turn length follows the rate the engine really runs at.

First-picture watchdog: if no program picture is finished within 3 s of the engine starting, or of a change of size or rate
(`first_picture_overdue`), the host steps down one combination (`next_lower_output`: 2160p 60, 2160p 30, 1080p 60, 1080p 30, 720p 30, 540p 30),
reports `fallback {from, to, reason}`, and the app says so in plain words with Try again. The stored choice is never changed by the fall-back;
choosing again (or Try again) is a new attempt. A draw that panics no longer ends the turns: the picture is skipped, and the program is made
again (`recover_program`) at the next watchdog step.

Tests: `studio-video/tests/live_output.rs`, `studio-host/tests/live_output.rs` (real host: live change, a recording at the new size and rate,
deferral and the automatic apply, the watchdog and the kept choice), `output_tests` in `studio-host/src/lib.rs`, `CameraQualityTests` (Swift).
**Not proved:** why the owner's phone showed no program picture at 2160p 60 at 4:23 PM (no engine log was kept; the phone's only report is the
CPU-limit report from the 4K 60 recording, which says 71 % CPU for 128 s). The most likely causes are a draw that panicked (the tick thread was
not guarded, so every turn after said "still rendering") or graphics memory at 4K; both are now guarded and recoverable, neither is confirmed.
