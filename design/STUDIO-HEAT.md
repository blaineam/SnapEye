# Studio heat: three cameras and a microphone

Owner report (iPhone 18 Pro Max, build 1000099.303): the phone got very hot and was throttled with all three of its cameras on once a microphone was added. Nobody can run the phone here, so this note says which numbers were measured and which parts are read from code.

## Measured (the engine, release build, this Mac)

`crates/studio-host-ffi/tests/heat_budget.rs` (ignored tests, run by hand: `cargo test -p studio-host-ffi --release --test heat_budget -- --ignored --nocapture`) feeds the real host three 720p BGRA cameras at 30 pictures a second (each on its own thread, as the capture queues are), a microphone in 1024-frame blocks, and reads the program and preview pictures ten times a second, for 8 s. `HEAT_NOCAM=1` leaves the cameras out, `HEAT_AIR=1` puts a source on air, `HEAT_ROT=90` turns the pictures.

A `sample` of the engine's tick thread with nothing feeding it showed where its time went: about 30 % in `Engine::source_thumbs` (`thumb_of`: the average of every pixel of every source, for the camera rig's scopes, on every tick) and about 30 % in `Frame::scaled` (the program view at 640 x 360, per-pixel float arithmetic done again for every pixel). Neither depends on a microphone; both grow with the number of sources and their size.

| per 8 s, CPU seconds (user + sys) | before | after |
|---|---|---|
| engine, nothing feeding | 5.65 | 3.44 |
| three 720p cameras at 30, a microphone, picture reads | 7.48 | 4.11 |

| one call | before | after |
|---|---|---|
| `thumb_of` 1280 x 720 to 160 x 90, per source | 0.71 ms | 0.44 ms, and five times a second instead of thirty |
| `Frame::scaled` 1920 x 1080 to 640 x 360 | 4.27 ms | 1.84 ms, the same bytes |
| a camera picture into the engine (conversion, turn, handing over) | 3.1 to 3.9 ms | 1.2 to 2.2 ms |

The microphone call into the engine costs 0.002 ms a block. It is not where the heat is.

## Read from the code, not measured

- The capture side already asks for 720 lines or under at 30 (`CameraPlan.steps`), in a multi-camera session, binned where offered, SDR 32BGRA, so no 4K or HDR is selected. **Since build .311 that is only Automatic:** the person can fix a size and rate that heat does not lower, see `design/STUDIO-CAMERA-QUALITY.md`. Every running camera runs whether or not it is on air (a tile needs its picture); this is unchanged.
- The Swift capture callback still copies each picture once (`Data(bytes:)`, 3.7 MB) before the engine call; removing it means calling the engine inside the callback, which holds the engine's one lock longer. Not done.
- The microphone path (a 1024-frame tap, de-interleave, mix, resample only when the device is not at 48 kHz) allocates a few small arrays per block; at about 47 blocks a second that is small next to a camera picture. Adding the microphone also puts the audio session in play-and-record, which the phone's hardware may charge for; not measurable here.
- The picture pump read the program and the preview ten times a second, each into a freshly zeroed 8 MB buffer. It now reuses one buffer.

## What changed

- `source_thumbs` every sixth tick (about five a second); a faster `thumb_of` with the same result.
- A one-pass BGRA to upright RGBA conversion in the host interface (no intermediate buffer, no clone), the same bytes as the old two passes.
- `Frame::scaled` with each column's and row's source span worked out once; the same bytes.
- `CameraPlan.startStep`: three or more cameras start at 24 pictures a second.
- `CameraThermal`: the device's heat (`ProcessInfo.thermalState`) maps to the rig's steps one to one (fair 24, serious 15, critical the small picture) and raises the rig's floor beside the capture system's own pressure level; the Studio says so in a short note.

## The lock-up report (build 1000099.304)

Owner report: opening Capture froze the app for a few seconds, and using the Studio slows then locks up the whole app within seconds. Not choppy video: the program picture is read ten times a second by design (`StudioController` pump, `Task.sleep` 100 ms) in .303 and .304 alike, so 30 against 24 or 15 camera pictures a second is not visible in it.

What was established, and how:

- **One lock across every engine call (measured).** `StudioHost.lock` was held around `pushFrame` (each camera), `feedAudio`, `pilotFeed`, `frame()` and every `dispatch`. `host_lock_contention_main_waits` in `crates/studio-host-ffi/tests/heat_budget.rs` models it (`HEAT_LOCK=wide|narrow`, `HEAT_CAMS=1|3`). Quiet machine, three cameras: the lock is held about 1 ms per picture (about 9 % of the time), the main thread waits 0 to 4 ms. With the Mac loaded (load average 90 to 150, standing in for a throttled phone; every run noisy, so read the direction): three cameras, wide: main wait mean 8.7 / 9.0 ms, p99 80 / 72 ms; microphone call mean 4.5 / 4.2 ms, p99 58 / 71 ms; camera call incl. wait p99 69 / 72 ms. Narrow (the feeds and reads off the request lock): main wait 0.00 ms (p99 0.00 / 0.10), microphone mean 1.6 / 0.7 ms, camera p99 106 / 57 ms (the cameras still wait on the engine's own lock and on the CPU). One camera, wide: main wait mean 0.56 ms, p99 11.8; narrow: 0.00. The lock is a priority inversion waiting for a hot phone: a holder that is descheduled stops the main thread, the microphone and the other cameras. Fixed by taking the feeds and picture reads out from under it (`readLock` for the shared read buffer only).
- **Reconfiguration churn (unit test).** `CameraDirector` reconfigured every running camera (`fit`: begin/commit configuration, format and frame duration on each device) on every heat report, including the many that repeat the step it was already on (each camera that leaves, each `ability()` on a warm phone, each notification). Twenty "fair" reports: 20 reconfigurations before, 0 after (`testHeatReportedAgainAtTheSameStepDoesNotReconfigureTheCameras`). Each is a stop of the pictures; whether it also blocks the main thread (a main-thread capture call waiting for the session's configuration) can only be seen on the phone.
- **Not the step-down policy.** The engine tick is a fixed 33 ms loop and the pump reads at 10 Hz whatever the cameras' rate; a step only changes the capture format. Fair-to-24 existed in .303 through the capture system's own pressure level; .304 adds the device's thermal state to it and a 24 fps start for three cameras. It steps back up when the heat falls (tested).
- **Not found (could not be shown here).** Capture's open: `CaptureModel.refresh()` (file listing, inbox sweep, a file move per finished recording) runs on the main thread and is unchanged since .303; nothing in .303 to .304 touches the Capture tab. The lens menu's `WebRTCCameraLink.lenses()` (a `DiscoverySession` on the main thread, once, lazily) is new in .304 and could wait on a session that is committing, on the Camera tab. App Store Connect has no hang, launch or crash diagnostics for the app (the performance metrics return no data; no beta crash or screenshot feedback).

Reading it on a phone: `StudioPerf` writes `studio perf 5s: main stall max N ms (K over 100 ms), pump T turns, read max, main draw max, thermal S` every five seconds while the Studio is open (diary, and `log stream --predicate 'category == "studio-perf"'`). A main stall of hundreds of ms with the cameras on and none with them off says the stall is the cameras' configuration; one that follows the "read max" says the engine.

## The preview on a phone at 4K output (build 1000099.309.6 measured; the fix is in the build after it)

Owner report: "SnapEye makes my iPhone get super hot just running the preview, not even recording at 4K." What the phone had saved:
camera quality 1080p 30, output size 2160p (the "4K" is the Output chip, a 3840 by 2160 canvas), picture on screen "full" (a 2868-wide
program and preview picture). Read from the phone's own preferences (`studio.cameraQuality`, `studio.outputSize`, `studio.pictureDetail`).

### Measured on the phone (iPhone 18 Pro Max, iOS 27.3.1, release build .309.6 = rc311c plus a diagnostic log)

Set-up: `-SNAPEYE_DIAG -SNAPEYE_DIAG_CAMS 3` (Front, Back and Ultra Wide switched on three seconds apart, nothing recorded, nothing on
air), the saved choices above, Instruments Time Profiler over USB for the 600 s recording (`xctrace record --launch`). The phone was
not touched. The app's own five-second line (now also in `Documents/snapeye-diag.log` with `-SNAPEYE_DIAG`) gave the CPU time.

| | |
|---|---|
| app CPU, mean over 600 s | 147 % of one core (summing every thread; the profiler adds a little); 101 to 187 % per minute |
| thermal state (Instruments' Thermal State track and the app's line agree) | nominal 0 to 62 s, **fair 62 to 112 s, serious from 112 s to the end of the run (8 more minutes)** |
| picture pump (turns in 5 s, 50 at full pace) | 39 to 41 at first, **25 to 29 once serious** (the phone slows the app down) |
| `studio-tick` threads, share of all app samples | 44.8 % + 19.1 % = 63.9 % |
| `studio_video::frame::Frame::scaled` (the CPU scaling of the program and the preview down to the screen's size, every tick) | **29.1 % of all samples**, the largest single function |
| `_platform_memmove` (read-back and picture copies) | 10.9 % |
| `thumb_of` | 1.6 % |
| main thread | 8.7 % |

What costs it: with the output at 3840 by 2160 the engine draws a 33 MB program on the GPU 30 times a second, reads all of it back
to the CPU (a new 33 MB buffer and a second 33 MB copy each time), then scales it on the CPU to the 2868-wide picture the screen is
handed, and does the same for the preview scene; the app then reads and copies those two 18 MB pictures ten times a second.
Nothing of that is recorded or sent; the person only looks at it. The same engine at 1080p output does a quarter of it, which is why
it is the Output chip at 2160p, not the cameras (1080p 30) that makes a phone left on the Studio hot.

### What changed

- `Engine::set_lite_view` / `Program::set_lite` (studio-video): the program is drawn, and read back, at the size the screen is handed
  (the host's `view_size`, the same size it scaled to before) instead of the canvas, while nothing needs the canvas-sized picture.
  The canvas-sized targets are kept and swapped, not made again. The scenes are drawn at their own size, so the picture is the same
  one a CPU scale gave, drawn natively. The CPU scale of an already right-sized picture is gone (`fit_view`: no copy).
- Never light while: a recording is starting or running (`pending`, `iso`), the stream delay is on, a destination is streaming, a
  virtual camera or NDI sends the program, or a scene watcher asks for scene pictures. The engine checks the first three itself
  (`Engine::lite_now`), the host the rest, every tick, so Record or Go Live make the very next picture at the canvas. The recording
  setup runs on its own thread while the show goes on, so there are always full-size pictures before the first recorded one.
  If a stream started during a picture that was drawn light, that one picture is not pushed (the next is at the canvas); a recording
  cannot start in that window (it is committed after the picture is finished, in `poll_recording`), and a guard scales a stray one up.
- The override: **Preview at full quality** (Output sheet and Settings, under Picture on screen; `studio.previewFullQuality`,
  `snapeye_studio_set_full_preview`). Off by default; on draws the program at the canvas every tick, as before. It never changes
  what is recorded or streamed.
- `-SNAPEYE_DIAG` also writes the app's diary to `Documents/snapeye-diag.log` and the five-second line carries the CPU time. Both are
  off without the flag.

### Measured after

On the Mac only (a harness: three 720p cameras, 3840 by 2160 output, a 2868-wide screen picture, 20 s; the Mac was at load 68, so read the direction, not the digits).
`heat_budget` with `HEAT_OUT=2160 HEAT_VIEW=2868`: a camera picture into the engine took a mean of 15.1, 15.5 and 14.6 ms (worst about 100 ms)
with `HEAT_FULLPREV=1` (the old behaviour, the engine's tick holding its lock while it scaled) and 1.5, 1.3 and 1.4 ms (worst about 18 ms) light.
**The phone has not been measured after the change**: the owner reported the phone boiling during the before run and further runs on it were stopped.
Whether the phone now stays out of "serious" is not known; the CPU the profile shows is gone from the CPU, not yet shown to be gone from the heat.

### What is not changed

- The cameras (1080p 30 here) and the 4K canvas itself are the person's choices and are not touched. The idea of running the cameras
  smaller until Record is not done: it needs a camera reconfiguration at the start, which stops the pictures for a moment.
- Still on the list: the Swift copy of every camera picture (`Data(bytes:)`), the engine's own clones of each source picture, the
  Swift pump's two full copies a read, the main thread's drawing of the 2868-wide pictures, the idle engine tick rate, the capture
  rate by use (the `device` branch's `CameraPlan.Use` and half-rate tick were looked at and not taken in: the half-rate tick changes
  the program's pace in a way a stream start would have to undo, and capped cameras conflict with a fixed camera quality).


## A picked video costs the render tick nothing on the CPU (2026-12-25)

Clip pictures are no longer resized or copied to a canvas size in the tick: the GPU shows a video file whole and centred. Costs that were on the tick before, measured on an idle Mac (a phone is slower): resize to the canvas 5.1 ms (1080x1920 portrait) and 11.9 ms (2160x3840); picture clone 0.2 and 1.5 ms. See STUDIO-RECORDINGS.md.


## A 4K recording at 7.6 pictures a second (2026-12-29)

Owner report (iPhone 18 Pro Max, build .314): 4K chosen for the recording gave about 7.6 pictures a second (131 ms a picture), and the live
preview was about a second behind; the recording's sound and picture were together.

### Measured (this Mac, release build)

`crates/studio-host-ffi/tests/fourk_budget.rs` (ignored; run by hand) does what the phone does while it records: one 3840x2160 BGRA camera at 30 with
capture times, a microphone in tenth-of-a-second buffers, a 3840x2160 program, a 2868-wide screen whose two pictures are read as the app's pump
reads them, and a writer that copies each picture as `AVAssetWriter`'s pixel buffer does. It has no hardware encoder in it.

| | before | after |
|---|---|---|
| one turn of the engine | 61 to 87 ms (the slow-turn log, so its slower turns) | 9.0 to 9.6 ms mean, 15 to 22 worst |
| program pictures a second | 12.7 | 30 |
| camera picture into the engine, mean / worst | 6.1 / 59 ms | 2.4 / 20 ms |

One step at a time, on a 3840x2160 picture: scale to 2868x1612 on the processor 26 to 27 ms; RGBA to BGRA 3.3 ms (now 0.95, one pass); camera BGRA
to RGBA 1.5 ms, turned a quarter 8 ms; `thumb_of` 3 ms.

### The cause

One thread did everything for a picture, in line. The light preview (above) is off while recording, so on each turn:

- the **preview scene was drawn at 3840x2160, read back (33 MB) and scaled to the screen by `Frame::scaled` on the processor, under the rig lock**: about 27
  of the roughly 63 ms, the largest single step. The app always asks for this picture.
- each camera picture went to the GPU three times (the held one, the newest for the operator's view, the held one again), 33 MB each, through a new staging
  buffer every time; the operator's view made its three targets again every turn, and the read-back buffer was thrown away and made again because
  its size alternated. Title pictures were dropped twice a turn and drawn again.
- each picture was waited for on its own (three GPU round trips one after the other).
- the program's file and every camera's own file were each converted (33 MB) and copied into the encoder's buffer (33 MB) in line, with the lock held,
  and a busy encoder held the whole engine up.

The preview lag is the same fault as far as the code shows: a camera waited for the lock, its picture for the next 131 ms turn, the finished one for
the pump, which slept 100 ms on top of its own work.

### What the diary says

With `-SNAPEYE_DIAG`, every five seconds in `Documents/snapeye-diag.log` (each stage as `mean/longest` ms):

- `frames 5s:` the program's size and rate, pictures drawn and missed; capture (convert, hand over), composite (upload, draw, gpu, read back), encode
  (swap, writer, how long the engine waited for the program's encoder, pictures left out of sources' files, the most that waited), the whole turn.
- `cameras 5s:` per camera: size, pictures, dropped by the system, how old on arrival, time to hand on. `encoder waits 5s:` how long a writer stood waiting for its encoder.

Reading it: a turn over 33 ms with `gpu` large is the graphics chip; `engine waited` or `encoder waits` large is the video encoder (turn off "a file for each source");
`upload` or `read back` large is memory; few camera pictures or many dropped is the capture side, or heat.

### Not changed, not proven

- Nothing here ran on a phone. The hardware encoder's own speed is not in the Mac's numbers.
- In the harness the held pictures (`PushSource::poll`) repeat or skip about one camera picture in four, at 1080p as at 4K: two pictures fall due on
  one turn and none on the next. The hold's code was not touched here; whether a phone shows it is not known (compare a source file's pictures with the program's).
- The program still goes GPU, memory, encoder. Drawing straight into the encoder's own `CVPixelBuffer` would take away the last read-back and two copies.
