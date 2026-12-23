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

- The capture side already asks for 720 lines or under at 30 (`CameraPlan.steps`), in a multi-camera session, binned where offered, SDR 32BGRA, so no 4K or HDR is selected. Every running camera runs whether or not it is on air (a tile needs its picture); this is unchanged.
- The Swift capture callback still copies each picture once (`Data(bytes:)`, 3.7 MB) before the engine call; removing it means calling the engine inside the callback, which holds the engine's one lock longer. Not done.
- The microphone path (a 1024-frame tap, de-interleave, mix, resample only when the device is not at 48 kHz) allocates a few small arrays per block; at about 47 blocks a second that is small next to a camera picture. Adding the microphone also puts the audio session in play-and-record, which the phone's hardware may charge for; not measurable here.
- The picture pump read the program and the preview ten times a second, each into a freshly zeroed 8 MB buffer. It now reuses one buffer.

## What changed

- `source_thumbs` every sixth tick (about five a second); a faster `thumb_of` with the same result.
- A one-pass BGRA to upright RGBA conversion in the host interface (no intermediate buffer, no clone), the same bytes as the old two passes.
- `Frame::scaled` with each column's and row's source span worked out once; the same bytes.
- `CameraPlan.startStep`: three or more cameras start at 24 pictures a second.
- `CameraThermal`: the device's heat (`ProcessInfo.thermalState`) maps to the rig's steps one to one (fair 24, serious 15, critical the small picture) and raises the rig's floor beside the capture system's own pressure level; the Studio says so in a short note.
