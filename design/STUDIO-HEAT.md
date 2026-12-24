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
