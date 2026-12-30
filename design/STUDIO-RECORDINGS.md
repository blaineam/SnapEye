# Studio recordings: where they are and how they end (build .311b)

Owner report on .309 (iPhone 18 Pro Max, 2026-12-24): "The recording stopped on its own a few times", "I can't find my
recordings at all", "the record and everything acted like it was working".

## Where the files are

`Documents/SnapEye Studio/SnapEye Studio <unix time>/` on iOS (the host's `recordings` directory; Info.plist shares Documents with
Files, so it is Files > On My iPhone > SnapEye > SnapEye Studio). In it: `program.mp4`, `iso-<source>.mp4` per source,
`edit-list.json`, `iso.json` (the manifest: length, problems). The app never listed this folder (the Recordings tab lists
`Documents/SnapEye Recordings`, the screen recordings), so the files were saved and invisible.

## What the app shows now

* **Recording saved** card (`StudioRecordingSavedCard`): floats over the picture when a recording ends; length, size, where it is,
  Watch, Show in Files, All recordings. A recording that stopped early or had problems says so with the reason, in red.
  Driven by the engine's state item `recording.last` (`seq`, `folder`, `program`, `length_us`, `problems`, `stopped`).
* **Studio recordings** list (`StudioRecordingsSheet`, from the Outputs panel and from the Capture tab): `StudioRecordings.scan`
  reads each folder's `iso.json`. Statuses: Saved, Saved with problems, Stopped early, Not finished (no manifest: the app closed
  while recording), No video was saved (empty program file). Problem text has the container's paths cut down to file names.

## Why a recording stopped on its own

Evidence (six manifests copied from the phone, `_phone-recordings-backup-1224`): four of six ended with `recording stopped: the app
could not write a picture to .../iso-<source>.mp4 (-1)` at 0.245 s, 0.287 s, 15.7 s, 20.7 s. The failing file was always a
source's own file (iso-cam-back, iso-cam-front, iso-picked-*); program.mp4 was fine. Two files were 0 bytes (nothing reached
disk). The two good recordings (39 s, 16 s) used the same seven files. Disk space was not the cause (980 GB free). The phone's
crash and memory-kill reports (`devicectl ... --domain-type systemCrashLogs`) have no SnapEye entry in 13:10 to 13:14; the one
JetsamEvent that afternoon (13:02) is another app's. So the app was not killed: a writer returned false.

Proven: the engine ended the whole recording when one file's writer failed. Not proven: the writer's reason (`MP4Writer.append` has
three: encoder not ready for 1 s, pixel pool failure, `adaptor.append` false; AVAssetWriter's own error was kept in the writer and
lost by the `-1`). The phone's unified log would settle it but `log collect` needs root. **The next failure will say**: the
writer's status, error domain and code, underlying error, pictures written and time now travel into the problem text.

## Rules now

* Program file fails (write, audio, close): recording stops, reported plainly with the writer's words. Unchanged.
* A source's own file fails (opens, writes, audio, closes): that file is dropped with a note; the program and the other files go
  on; what the writer could still close is kept in the folder (not listed as a source because it ends early).
* A source's own file whose encoder is behind: the picture is left out of that file (write answer 1), counted, reported at the end
  as "N pictures were left out of its own file because the video encoder was behind"; it fails only after five seconds of
  nothing. The program file waits for its encoder as before (up to 1 s per picture).
* Record each source separately (Settings > the Output sheet; default on): off records the program file only (`light_recording`).
  Applies from the next recording.

Apple documents no limit on concurrent hardware H.264 encoder sessions; none is relied on here.

## Choppy sound and a low rate (build .311b, owner reports 2026-12-24)

Evidence (five recordings, `_phone-recordings-backup-1224b`): the 4K 60 program file is 3840x2160, 511 pictures in 53.3 s (9.6 a second, gaps 64 to 208 ms), AAC packets regular, but the decoded sound has 281 runs of exact digital silence (22 % of 10 ms windows). The 1080p 30 program files (27.3 s and 57.5 s) are 30.3 a second, max gap 40 ms, with one and zero silent runs.

**Proved (code + file):** the sound was produced on the engine's turn. `audio_catch_up` (studio-host) now mixes every owed block while recording, and the recording follows the show clock (`process_follow`), so a late picture can no longer become silence. The old rule (three blocks a turn, wall-clock placement past 40 ms) is kept in the test as the documented fault.
**Proved (code):** the viewer made a new player on each redraw of its body. **Proved (manifest):** the pause card's own file was a 4K 60 encode of a still; a source's file now skips an unchanged picture.
**Guess, needs the phone:** that the number of hardware encoder sessions (program + camera files + picked + pause card + visualizer) is what holds the turn at about 100 ms, and why the three 1080x1920 camera files fail with `-16364` after five pictures (same count at 1080p 30 and 4K 60, clean with Record each source separately off). The thresholds of the pre-record notice (`QualityGuard.recordingNotice`) are judgements from this and move when it is measured.

Where the switch is: Output sheet (the "Output 1080p 30" chip beside Record), first card; Settings, first card of the quality area; Outputs panel, Recording card. One setting (`studio.recordEachSource`) reaches the engine as `snapeye_studio_set_light_recording`; off means the program file only (test `light_recording.rs`).

Problems are said in a sentence first; the engine's text is under "Details".

## A source file that fails restarts as a new part (build .311b)

When a source's own writer fails mid-recording, `IsoRecorder::abandon` keeps what the writer could close, waits one second times the part
number, then makes `iso-<source>-2.<ext>` (up to three restarts) from the next picture. `Manifest.sources` lists every part that holds pictures
in time order; a part after the first has `start_us`, its start on the recording clock. A re-render opens each part and reads the source
through `PartsIso` (the part whose start is at or before the time, the previous part's last picture held across a gap). After the last
restart the source is given up and the note says so. `problems` always carries "its own file stopped at N s (why); a new file part for it
starts at about M s". Program pictures the engine did not draw are counted (`program_pictures`) and said as "N pictures were skipped to keep
up" when more than 5 % are missing. Phone experiments still open (no phone builds were made): run a 1080p 30 recording with three cameras
and the picked video playing with parts on and read `iso.json`; try the same with the picked video paused; try one camera file at a time
to see whether the count of encoders or the picked video's decoder is what ends the files.

## A picked video: sound, turn, name, memory, and the rate the card reports (build .309.7, owner report 2026-12-25)

**Static sound while a video plays.** Evidence (recordings `SnapEye Studio 1798185992` 12:06 and `1798186264` 12:11, kept in
`_phone-recordings-backup-1225`): both program files are 48 kHz stereo AAC and regular, so the file format is not the cause. The
sound in the clip's window is the clip: the second recording is silent until the mic at 16.6 s, and in the 24.8 s the clip played
(51.5 to 76.3 s) it has about 27 discontinuities a second against 1.5 a second in the mic's stretch, at no fixed block length
(not a repeating block edge), and the first recording has dropouts of 0.19, 1.06, 0.73 and 0.26 s of exact digital silence inside
the clip's window. **Proved (test):** `ClipAudio::read` (studio-video) took the window's lock with `try_lock` and returned a short
read when the decoder thread had it for an instant; the clip player asks for 64 frames at a time and moves on whatever came back,
so every refused lock was a 64-frame hole of silence, and every read woke the decoder (`notify_all` per 64 frames) so that it went
for the same lock. `tests/clip_audio_continuity.rs` pulls a tone the way the player does: the old code returned 22 to 26 short
blocks in six seconds, with and without other threads busy; the new code none. A read now waits up to 2 ms for the lock, and the
decoder is woken once a chunk of room exists. **Ruled out (test):** sample rate and channel layout: `ClipAudioFormatTests` reads 48 k
stereo, 48 k mono, 44.1 k stereo, 44.1 k mono and 32 k mono AAC files in the engine's 50 ms steps and each is one clean 440 Hz tone
(residual under 2 % of full scale, no run of silence). **Not proved:** the 0.2 to 1 s silences of the first recording are a decoder
that was not ready (a phone at 8 and then 4 pictures a second), which the lock does not fix; the cause of that is the load below.

**Rotated and portrait video.** `MP4Reader` reported the upright size (a phone's portrait clip: 1080x1920) but
`AVAssetReaderTrackOutput` hands out the pictures as stored, sideways (1920x1080), and the copy loop cut a 1080x1080 piece of
the sideways picture into the top of the 1080x1920 buffer (rows 1080 and below stayed empty). That is the owner's picture to the
pixel: a square of 56 % (1080/1920) of the frame's height, on its side, touching the top, the rest black. The Effects crop view
reads the same engine picture, so it showed the same. `PictureOrientation` (SnapEyeKit) now turns and un-mirrors the stored picture
by the track's `preferredTransform` (all eight cases, whole pixels); `ClipInfo.rotation` stays informational. A video file is also
shown whole (`shown_whole`: letterbox or pillarbox, centred), as a screen is, in the program, the thumbnails and the Effects
picture, which already fit it whole.

**Name.** A picked file keeps the name the picker gives it. A name nobody chose (`picked-<UUID>`, a bare UUID, empty) is shown as
"Video" and the day and time (`ClipNames`); clips an older build named `picked-<UUID>` read the same, from the file's date, in the
scene strip and everywhere else a name shows (display only: ids stay).

**Cameras black while a video plays.** The code never touches a capture session or the audio session when a clip starts (the clip's
sound is mixed in the engine and sent out through the monitor player), and the camera director only stops cameras for the
reasons in `CameraHold`. One of them fits the report: the memory warning at a heavy quality (`.memory`) stops every camera, shows
"Stopped. The device ran low on memory...", and leaves the microphone on. A 4K picked video held 12 + 8 decoded pictures of
33 MB each (660 MB). The count now follows the picture's size (200 MB window, 100 MB head; 12 and 8 up to 1080p, at least 4 and 3).
**Not proved:** that this is what happened at 12:17; there is no log of it.

**The rate.** `ffprobe` of the two recordings: 942 pictures in 111.3 s (8.5 a second; 11.6 in the first ten seconds, 4.6 in the
tenth) and 422 in 105.3 s (4.0 a second; 5.6 falling to 2.2), 3840x2160, longest gap 0.48 s, 30 asked. The rate falls steadily as
the recording goes on: a phone getting hot. The second recording also ran under Instruments' Time Profiler (a trace begun 12:05:47
for 600 s, from a profiling run of the heat work), which costs more per picture. **Proved by measurement (Mac):** the compositor
made a 33 MB buffer to read the program back for every picture (7.8 ms for a 4K read; 1.5 ms with the buffer kept).
**Not proved:** what the rest of the 100 to 250 ms a picture is on the phone. The Saved card and the list now say the rate in words
("29.8 pictures a second, 2733 skipped"; `iso.json` has `program_pictures` and `program_expected`; an older recording is read from
the engine's sentence). Nothing is capped: the size and rate stay the person's choice.

## Clicks, a low rate while a video plays, and sound against picture (build .309.8, owner report 2026-12-25)

What the recording (`program.mp4`, 1080p30, 26.5 s) proves and what it does not:

- **Clicks (proved; the owner's file re-measured).** Decoded audio shows a single-sample dip, both channels, every 4800 samples (100 ms = 3 mixer blocks) at 4799 mod 4800 from the start; a synthetic test showed that one zero frame decodes to exactly that dip, and that a repeated or dropped sample does not. Cause: block times in whole microseconds (1600 frames = 33333.33 us) were converted back to frames by the track feeder; for start phases with a fractional part under 0.032 (about 3 percent) every third block seemed one frame late and one zero frame was written. Fix: `TrackFeeder` takes a block within `JITTER_FRAMES` (2) frames of the previous block's end as rounding. From about 2 s the dips move off the exact grid, by about one sample per 100 ms: re-measured on the file's decoded sound, the dips are still single samples of the same kind and their position moves 9.6 samples a second, which is what an inserted (not replacing) zero frame every third block gives (a period of 4801). So the grid and the drift are one fault, the feeder's, present for the whole take; no second cause was found (the decoded sound shows no other periodic structure). `AudioLane::steer` repeating a sample makes no click in the tests (0.02 against 0.03).
- **Rate (partly proved).** 30 fps to 11.8 s, 9 fps from the cut to the clip (11.84 s) to its end (22.4 s), 30 fps after; no interval in the window under 70 ms. The CPU resize of each clip picture in the render tick (`fit_into`, measured on an idle Mac: 5.1 ms for a 1080x1920 picture, 11.9 ms for 2160x3840; the upright copy on the decoder thread 3.2 ms and 15.3 ms; a picture clone 0.2 ms and 1.5 ms) is removed. The measured costs are small on a Mac; they explain 70 to 230 ms only on a phone that is hot and busy, which is a hypothesis until a diary with the new slow-tick lines (60 ms threshold) from a phone shows begin/render/finish/locked times for a clip scene.
- **Sync (partly proved).** Tracks end within one picture, audio has no gaps, picture times are the real clock: no drift, and dropped pictures do not shift the sound. Pictures are stale while a clip is on air (mean 62 ms against 17 ms, worst 227 ms): the rate fix. Camera pictures and microphone sound are both stamped when they reach the host, not when captured (the capture times are discarded in `StudioCameraRig.swift` and `IOSAudioInputs.swift`), so the sound in the file was typically 30 to 90 ms behind the picture (by the code; not measured on a phone). Fixed below.
- Tests on recorded output run on a virtual clock in `crates/studio-integration/tests/recorded_av.rs` and `crates/studio-video/tests/portrait_clip_on_air.rs`.

## Sound and picture together (capture times)

A camera picture and a microphone's sound made at one moment reach the host at different times: a picture 60 to 120 ms later, the microphone's sound in buffers of at least 100 ms plus the input's latency, and then it waits for the mixer's next 1600-frame block. Stamping both on arrival put the sound behind the picture by the difference of the two paths, a different amount for every phone, route and load.

The model, in `crates/studio-host/src/sync.rs`:

1. The shell says how old each picture and each buffer of sound is when it hands it over (the capture presentation time against the host clock; for sound the buffer's hardware time plus `AVAudioSession.inputLatency`). Ages, not times, cross the C interface, so the engine needs no shared clock: capture time on the show clock = arrival minus age. Sources that say nothing (every other platform for now, generated pictures) keep the old behaviour exactly.
2. For each input the host keeps the capture time of the first sample in its queue and measures, per mixed block, how old the sound is (smoothed). A capture time that disagrees with the queue by over 40 ms is a break (route change) and sets it again.
3. The pictures are held for the oldest input's age at the mix plus the mixer's own latency (at most 400 ms): a picture is shown at its capture time plus that, at the tick nearest, never before it arrived. The program's time stays the show clock and the sound stays at its mix position, so a flash and the beep that went with it are at the same time in the file whatever each path took.
4. If the camera is the slower path (its pictures are older on arrival than the sound is at the mix, by 10 ms or more) the sound is made as old, by silence put in front of its queue once; a gap is heard once when it grows. Clip pictures and clip sound are not touched (the clip player times them together).

Proved on recorded output (`crates/studio-host/tests/sync_recorded.rs`, virtual clock): five camera/microphone latency combinations all land within 20 ms of the flash, and without capture times the same inputs are 100 ms apart. Not proved: anything on a phone; microphones that report their latency wrongly. The recorded offset keeps a one-tick (33 ms) quantisation: pictures are shown at a tick, sound at a 1600-frame block.

## Microphone behind the camera pictures (build .309.11, owner report 2026-12-25): proved, unproved, and the trim

Report: at 1080p the microphone lags behind the camera feeds; a clip's sound is in step; no capture errors. A colleague measured the 43 s file: 30 fps for the whole file (portrait video on air included), no click grid. The mic offset could not be measured (the copy was re-encoded to 1280x720 and 44.1 kHz) and the phone is not reachable. Everything below is from the code, the tests of the previous round and arithmetic.

**Proved (by test or arithmetic):**

- The model of this document is right for what it is given. A phone-like world on a virtual clock (4800-frame buffers, input latency 20 ms, camera 60 to 120 ms with 8 ms of jitter, ticks up to 6 ms off, the mixer's turns missing for 200 ms so the input's queue is 200 ms deeper for a while) records the flash and the beep within 20 ms of each other (`a_phone_with_tap_bursts_...`). The queue depth is followed, because the age is taken per sample from the capture time of the queue's head at the block the mixer takes, so a deeper queue is an older age and longer picture wait.
- Direction and size of the compensation: the picture is shown at its capture time plus (age of the sound at the mix + the mixer's latency), the sound is mixed at its position in the file; a flash and a beep are then at one time whatever each path took (the previous round's five paths, unchanged).
- If the shell's time for a buffer is its delivery time instead of its first sample's, the sound is 100 ms (the buffer) behind the pictures: 112 ms in the test without the floor, under 20 ms with it. The floor (first sample at least as old as the buffer is long) is true whichever way the system stamps, so it is applied in the shell and in the engine.
- A camera picture's age was read before the engine's upright copy: the picture was said to be 5 to 30 ms younger than it was, so shown that much late against the sound. Fixed. (This is the other direction from the report, so it makes the sound relatively later by that much; it is correct anyway.)
- The two clocks are the same: `AVAudioTime.hostTime` and `mach_absolute_time` are mach ticks (`AVAudioTime.seconds(forHostTime:)` converts both), and `CMSampleBufferGetPresentationTimeStamp` is on `CMClockGetHostTimeClock`, which is mach time in seconds; ages above 2 s or a stamp in the future are not believed (`CaptureAge`).
- Camera ages use the picture's own presentation time (exposure), so every camera's pipeline delay (front, back, ultra-wide, with or without stabilisation, 1080p or 4K) is in the age; no constant is added. Pictures are aged at hand-over, after the copy off the sample buffer and before the engine's turn; the program and each camera's own file take the same held pictures, and each mic's own file is mixed by the same mixer.
- 1080p is not special in the code: the ages are applied for every size, and the light preview changes only the size the program is drawn at for the screen, not when a picture is shown.

**Not proved (no recording of the phone exists):**

- That the system's time for a tap buffer is its first sample's (the documentation says so), or that `AVAudioSession.inputLatency` is everything between the air and that time (it is not known whether the tap's `when` already includes it, or whether the engine's input node adds more; `AVAudioIONode.presentationLatency` was not read). A Bluetooth input's latency is route-dependent and often reported late (now read again on route changes and 1 s and 4 s after a start).
- Which of the tracks the owner heard late (the program's, or the separate files'). By the code both use the same held pictures and the same mixer, so they should be alike.
- The real offset on the phone.

**The trim (so the owner is never stuck with a derived number):** Mixer > input picker > **Mic delay**, -300 to +500 ms in steps of 10, default 0 (the computed alignment), kept across launches. Plus puts the microphone later in the file against the pictures: the sound waits in a delay line before its queue and the pictures do not wait for it. Minus puts it earlier: the sound is stamped older, so the pictures wait that much longer (the 400 ms bound is that much higher, and waiting pictures are kept up to 200 MB, never fewer than the old 12: 24 at 1080p). The monitor (the headphone) is not changed; the trim is the recording and streams. Tested end to end (`the_mic_delay_trim_moves_the_sound_...`): within 36 ms (one picture) of the asked amount from -300 to +500.

**Diary (`-SNAPEYE_DIAG`, every 5 s, per microphone):** `sync <mic>: shell age A ms (used U, buffer B), age at mix M ms, queue Q ms, mixer X ms, picture age on arrival P ms, pictures held L ms [camera[ages], ...], trim T ms (stamp +S ms, line D ms), effective offset sound-picture O ms` and `audio input latency N ms, io buffer ..` at every start and route change. **To measure once:** record 20 s at 1080p30 with the front camera and the built-in microphone on and a diary; clap hands once, hard and flat, 40 cm from the lens and the phone's microphone, three times, 3 s apart, in the first 15 s; send the program file as shot (do not re-encode: AirDrop the original, or the Files copy) and the diary. In the program file the flash is the hands touching (first picture where they touch) and the beep is the clap's first spike; the number is spike time minus touch time. Do the same once with Mic delay at +100 to see that the number moves by 100.

## The self-view shows the newest picture (build .314, owner report 2026-12-27)

**Decision:** the operator's own view (the self-view, the light preview) is never time-aligned. Only what is recorded, streamed or sent is. A person watching themselves needs the picture now, and the sound they hear in the monitor is not delayed either, so a delayed picture is only disorienting; the recording needs the alignment, and it keeps it.

**Cause of the lag:** the capture-age hold lived in each camera's source, so the one program picture was made from held pictures (up to 400 ms, plus a negative Mic delay), and the preview was made from the program. It also applied with no recording running.

**Now:** (1) the hold is set only while something takes the program (`sync::program_hold_us`; the same condition that makes the program draw at the full canvas); (2) while it is set, each tick draws the program again at the view size from the newest pictures (`Engine::set_fresh_view`, `TickOutput::fresh`, `operator_view()`), then puts the held pictures back, so the next program picture is unchanged. The scene-preview picture and other aux scenes are still drawn from the held pictures (they are not the self-view). Cost while recording or streaming: one more draw at screen size and one more upload of each camera's picture per tick. Test: `crates/studio-host/tests/preview_age.rs`. Diary: the `preview:` line.

## The voice trails the camera after a big video was loaded (owner report, build .31x, 2026-12-27): a queue that never gets shorter

Report: in step at 1080p30 until a 4K Dolby Vision video from Photos was loaded into a stage; selecting the stage glitched the sound for about a second, then the voice trailed the front camera in every recording, with the video removed, until the app was force quit.

**Mechanism (deduced from the code; reproduced on a virtual clock in `crates/studio-host/tests/sync_after_stall.rs`; not measured on the phone):**

1. An input's sound waits in a queue (bound: one second) and the mixer takes 1600 frames per block, as fast as the microphone fills it. A queue that is deep therefore stays deep: nothing makes it shorter.
2. Opening a clip happens on the tick thread under the show's lock (`clips.rs`, `Clip::open`), so a big file stops the mixer's turns for seconds while the microphone keeps filling the queue to its bound.
3. With no recording the host mixes at most three blocks a turn and gives the rest up (`audio_catch_up`); giving blocks up moves the mixer's clock, not the queue. With a recording the owed blocks are all mixed, which empties the queue, so the stall had to happen in the preview (selecting the stage), as reported.
4. The sound at the head of the queue is then a second old; the model measures that (age at the mix up to 1.1 s), but the pictures wait at most 400 ms for the sound, so the voice is heard the difference late, in every recording, until the engine is stopped. No Photos or audio-session change is needed for it and none is made by the import (no session call in the video path).
5. The silence `delay_to` puts in front of a queue when the cameras' pictures are older than the sound (a stalled app delivers pictures late too) is the same kind of leftover: it is never taken out again.

**Fix:** the queue is trimmed from the front after every mixing turn to what the model explains (`InputClock::heal`); the alignment is measured afresh at each recording start (`InputClock::remeasure`, with the cameras' smoothed picture age forgotten); sound without capture times is bounded at 250 ms (this was the Mac app's path: up to a second); the first block of a recording begins at or after the recording's zero and its "behind" is read at the moment of the call.

**Proved on the virtual clock:** a preview with a stall of 0.4 to 4 s (pictures on time or held up with it), then a recording: flash and beep within 20 ms; the same test without the trim of the queue: 567 ms; the old behaviour: 580 ms. **Deduced only:** that the phone's stall is the clip's opening (no phone trace exists; the diary now prints, at each recording start, the sound waiting, its age before and after and what was let go, so one recording after the same steps shows it). **Only CI can prove:** the iOS build and the Swift suites (nothing in Swift changed).
