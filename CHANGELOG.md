# Changelog

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow SemVer.

## [Unreleased]

- Fixed (Studio recording: after a big video was loaded into a stage the voice lagged the camera in every later recording until the app was quit; owner report on an iPhone, build .31x: 1080p30 in step, then a 4K Dolby Vision video from Photos, the sound glitched for a second when the stage was selected, then the voice trailed the front camera, with the video gone, until a force quit). **Cause (deduced from the code and reproduced on a virtual clock; not run on the phone):** the mixer takes sound from each input's queue as fast as the microphone fills it, so a queue that is deep stays deep for ever. Opening a clip takes the tick for seconds; the microphone kept filling its queue (bound: one second) and no block was taken; with no recording the host mixes three blocks a turn and gives the rest up, which never touched the queue. The queue then held a second of old sound, every later buffer waited behind it, the pictures wait at most 400 ms for the sound, so the voice was heard about 600 ms late in every recording until the engine stopped (the test in `crates/studio-host/tests/sync_after_stall.rs`: 580 ms behind before the fix). The sound that had been waiting only the picture hold's `delay_to` silence after a spike in picture age was the same kind of leftover. **Fix:** (1) after every mixing turn each input's queue is trimmed from the front to what the model explains, the last buffer's age and length, a block or two, or the cameras' picture age if larger, plus 60 ms (`InputClock::heal`), and the smoothed age is taken again from what is left; (2) at the start of every recording the alignment is measured afresh from what is there (`InputClock::remeasure`: stale sound let go, the smoothed sound age and the cameras' smoothed picture age forgotten, sound fed without capture times cut to 100 ms); (3) sound fed without capture times (the Mac app, and the first second on any shell) is bounded at 250 ms, as the desktop capture already was, instead of one second, which left the Mac's voice up to a second behind after any stall; (4) the first block of a recording begins at or after its time zero (the blocks owed from before it are given up; a block that began before it was put at zero, so the sound began up to 66 ms late in a recording that started between mixer turns: 63 ms in the test), and the "how far behind" of that first block is taken from the clock at the moment of the call, not at the top of the turn (a long picture draw in between made the sound late by its length). The diary (`-SNAPEYE_DIAG`) says at each recording start how much sound waited, its age before and after, how much was let go, and the 5-second line carries the total let go. Tests: `sync_after_stall.rs` (preview, a stall of 0.4 to 4 s with the cameras' pictures on time or held up with it, then a recording: within 20 ms; with the trim of the queue removed the same test fails at 567 ms), unit tests in `sync.rs`. Not proved: that the phone's stall is the opening of the clip (the code opens a clip on the tick thread under the show's lock, which fits; no phone trace was taken) and the real sizes of the offsets on a phone.
- Tests and CI (run 52061099050 on 4c83a9bc, five failures). **Linux** (`a_portrait_video_on_air_costs_the_tick...`, `a_portrait_clip_on_air_is_shown_whole...`): the earlier change that made GPU tests fail without an adapter reached the `test` job in ci.yml, whose Linux runners install no software Vulkan (log: "No suitable graphics adapter found ... vulkan drivers/libraries could not be loaded"); the studio-video workflow, which does install lavapipe, runs the compositor tests one at a time. Now the `test` job sets `STUDIO_ALLOW_NO_GPU=1` on Linux only (the tests print "NOT RUN"), `studio-video.yml` runs the host's `clip_on_air_work` on lavapipe and Metal with no escape hatch, and `portrait_clip_on_air` already ran there; macOS and Windows run both in the `test` job. **macOS** `small_decoder_chunks_of_any_size_play_clean` (log: "chunk 480: 1028 short blocks"): the test, not the clip: the reader took 1600 frames every 3 ms (11 times faster than playing) while the stand-in decoder made 480 frames per sleep of 1 ms, so it only kept ahead if a sleep woke on time; on a loaded runner it did not. The decoder in that test no longer sleeps and the reader is 6.6 times faster than playing (the slow-decoder test keeps its sleeps with a 3x margin). **macOS** `slow_setup_happens_before_the_clock_starts...` (log: "25 pictures were skipped to keep up (the program drew 27 of the 52 its rate allows)"): the test slept to a 40 ms schedule on the wall clock and then demanded no problems, so a slow runner turned into a reported skip; it now runs on a virtual clock (the 1.5 s setup moves the clock, nothing sleeps) and holds the same assertions. **Windows** `a_recording_carries_the_sound_that_was_fed_in` (log: audio 2.197 s, video 2.033 s, manifest 2.048 s, slow ticks of 0.4-1.3 s on the software adapter): the file's sound is 0.15 s longer than the recording the recorder wrote (its lane cannot write past the length), so the extra is not from the recorder's counting; **cause not proved without a Windows machine**. The test now prints `ffprobe` start times, durations and packet counts per stream so the next run names it.
- Tests: two iPhone SE panel tests failed in CI run 51898767410 (`testLandscapeLiveAndRecording`: "Failed to tap studio-go-live Button: Timed out while evaluating UI query", 539 s against 72 s; `testUprightPictureInPictureCanBeSetUp`: size slider read 34 where 60 was expected). **Cause (from the log; not run here):** not the iPad layout change (the SE never builds the wide shell); the runner was 1.5-3x slower and the app's main thread stalled up to 1 s, so (1) a bare `.tap()` on a busy recording Studio waited out its own query with no deadline of ours (and the End stream lookup scanned every button by label), and (2) the size test read the slider's value 0.8 s after `adjust`, before it had arrived. **Fix, in the tests only, assertions unchanged:** `tapWhenReady` waits for the button by identifier to exist and be hittable (90 s) before one tap; End stream is looked up in the action sheet only; `adjustSlider` waits for the slider's value to reach the accepted range and, if it does not within 4 s, adjusts again from where the slider stands (up to 6 times, and says so in a PANELNOTE line); used for the PiP size and the side-by-side split. Whether a short `adjust` is what happened on CI is not known from the log (a PANELNOTE line will say in the next run). Only CI proves both.
- Fixed (Studio on iPad: opening a panel moved the whole picture 52 pt to the left; CI, iPad UI test `testOnIPadAnOpenPanelFloatsOverThePicture`: left edge 8 before, -44 after). **Cause (from the numbers; not run on a simulator here):** the wide shell was a ZStack of the picture, the bars and the panel layer, and a ZStack is as big as its biggest child. Beside an open panel the controls bar has about 340 pt (iPad in portrait), less than Record, the Output chip with its word, Go Live and Cut and Take need in one row, so the bar was wider than the window, the stack grew by 104 pt and every layer, the picture included, was re-centred 52 pt left. **Fix:** the layers are now overlays of an empty base that is exactly the window, so no bar can move the picture whatever it needs, and the controls choose the first form that fits the room (full row, the chip without its word, then Record and Go Live in one row with the chip and Cut and Take under them). Tests: `StudioWideStageTests` (the picture's room does not depend on a panel; the bars end before the panel; the panel is inside the window). Only CI can show the picture standing still on the iPad.
- Tests: `testTheSeparateFilesSwitchIsFirstInTheOutputSheet` failed on iPhone ("Failed to determine hittability ... activation point invalid") and iPad (never hittable). **Cause:** the test opened Settings first, and the Settings panel holds a switch with the same identifier (`studio-record-each-source`) as the Output sheet; the sheet covers the panel, and the query by identifier found the panel's copy, which is not reachable behind a sheet. The test now opens no panel, asserts that exactly one such switch exists while the sheet is open, and the chip's absence is a failure instead of a silent pass.
- Fixed and added (Studio recording: the microphone heard after the camera pictures; owner report on build .309.11 at 1080p, "the mic audio lags behind the camera feeds"). **Measured by a colleague on the 43 s file:** 30 pictures a second throughout (the earlier 6-11 fps and the 100 ms click grid are gone); the mic offset could not be measured (the copy was re-encoded) and the phone is not reachable, so the real offset is **not measured**. What the code and the arithmetic show: (1) the capture age of a microphone buffer trusted the system's time for it to be the time of its first sample; a 4800-frame buffer (100 ms) is delivered whole, so its first sample is at least that old whatever the stamp says, and a stamp that is the delivery time would have put the pictures 100 ms short of the sound, which is exactly the report. The age now has that floor in the shell (`CaptureAge` `atLeastSeconds`) and in the engine (`InputClock::feed`). (2) The age of a camera picture was read before the engine made it upright (a 1080p or portrait copy, 5 to 30 ms), so the picture seemed that much younger than it was: now added (this one moves the picture earlier, the other way from the report). (3) The input latency was read once at start; it is now read on every audio route change and again 1 s and 4 s after a start (a Bluetooth microphone reports it late), and the diary says it. (4) The pictures wait at most 400 ms plus the person's trim, and the memory budget for waiting pictures is 200 MB (12 to 60 pictures) instead of 12 pictures. **New: "Mic delay"** (Mixer, under the input picker; -300 to +500 ms in steps of 10, default 0 = the computed alignment, kept across launches, nine languages, in the guide): plus puts the microphone later in the recording against the pictures (raise it if the voice is heard before the lips move), minus earlier. **New diary line** (`-SNAPEYE_DIAG`, every 5 s, per microphone, `Documents/snapeye-diag.log`): `sync <mic>: shell age .. ms (used ..), age at mix, queue, mixer, picture age on arrival, pictures held [per camera, ms], trim, effective offset sound-picture`, and `audio input latency ..` at each start and route change, so one recording and its diary give the real offset. Tests on recorded output (`crates/studio-host/tests/sync_recorded.rs`, virtual clock): a phone-like world (4800-frame buffers, 20 ms input latency, camera 60 to 120 ms with jitter, ticks 6 ms off, the mixer's turns missing for 200 ms) stays within 20 ms; a buffer stamped with its delivery time stays within 20 ms (112 ms without the floor); the trim moves the sound by what is asked over the whole range; Swift and engine unit tests for the floor, the trim, the setting and the picture's added age.
- Fixed (Studio on a phone on its side: the Output chip was cut to "Ou…" and Record ran 1.5 pt past the edge beside an open panel on the smallest phone). The chip says the size and rate whole; where Record's symbol, Go Live and the chip do not fit side by side (667 x 375 with a panel open, or Cut and Take beside them) the chip takes the second row with Cut and Take. The Output sheet now opens with the separate-files switch first, above the summary and its fall-back notes, so a long note never pushes it off screen. Tests: the UI tests wait for real keyboard focus, drag a panel from its side margin (a drag from the middle began on the step's Name field and scrolled nothing), and the quality tests scroll the panel, not the scene strip (one ran past its 10 minutes); the chip test reads the shape "Output <lines>p <rate>" because the engine reports what it runs.
- Fixed (Studio recording: a click in the recorded sound every tenth of a second; owner report on build .309.8, a 1080p30 recording). **Cause (proved by the recording's numbers and by test):** the audio runtime timed each 1600-frame block in whole microseconds (33333.33 us, floored), and the recording's track feeder turned that time back into a frame count; for about 3 percent of recording start times one block in three looked one frame late and the feeder wrote one zero frame as "gap filler", which survives encoding as a one-sample dip, on a grid of exactly 4800 samples (decoded from the recording: every dip was a single sample, both channels, at 4799 mod 4800 until the recorder's clock steering moved it). Blocks within 2 frames of the end of the previous one are now taken as rounding, not as a gap or an overlap (`TrackFeeder::push`). Tests: `engine_timed_blocks_are_sample_exact_for_every_start_phase` (studio-audio), `the_recorded_sound_has_no_click_at_any_block_join_for_any_start_time` and `the_recorded_sound_has_no_click_through_the_recorder_either` (studio-integration `recorded_av`, a tone and a clip's tone mixed, recorded through the engine and the recorder and checked for jumps at every join). The static that was in the camera scene before the video started is this fault. **Re-measured on the owner's file:** the dips are single samples; in the first 2 s they sit exactly on 4799/0 mod 4800, afterwards the position moves by about one sample per 100 ms (an extra zero frame every third block makes the period 4801, not 4800), so the "exact grid" and the "drift" are the same fault, not two; no second periodic cause was found in the decoded sound. A sample the recorder repeats to follow the clock is not a click (a jump of 0.02 in a 300 Hz tone at 0.5, under the 0.03 to 0.04 the tests allow). Tests now also: `no_file_of_a_recording_clicks_through_stalled_ticks_and_steering` (the program's file and one file per source, the device-timed path `process_at`, ticks that catch up three blocks at once, a recorder clock 0.1 percent fast so steering repeats samples, four start phases, tone at 0.5) and `the_decoded_aac_of_a_recording_has_no_click_and_the_check_finds_one_if_there_is` (a microphone file encoded to AAC and decoded by ffmpeg; the same check finds a zero every 4800 samples). With the fix removed (`JITTER_FRAMES` 0) the block-join test, the all-files test and the decoded-AAC test fail; the earlier quiet-tone recorder test did not, and was replaced by the loud one.
- Fixed (Studio: a playing video dropped the program to 6-11 pictures a second; owner report on build .309.8: 30 fps in the camera scenes, 9 fps from the cut to the portrait clip to the cut back). **Proved by the recording:** the slow stretch begins at the first tick after the cut to the clip and ends when the clip leaves air (222 of the 224 missing pictures), no interval under 70 ms. **Cause (found in the code; its size on the phone is not measured):** each clip picture was resized on the CPU inside the render tick, under the engine lock (a scalar box filter over every pixel, an 8 MB canvas, two more copies); a camera picture has no such step. Clips now deliver their pictures at the file's own size and the compositor, which already shows a video file whole and centred on the GPU, does the fitting (`Clip::open` no longer takes a fit size). A tick slower than 60 ms (was 250) is now logged with where its time went, at most once a second, so the next phone diary shows whether anything else is slow. Tests: `a_portrait_clip_reaches_the_compositor_at_its_own_size`, `a_portrait_clip_on_air_is_shown_whole_and_every_tick_makes_a_picture` (studio-video `portrait_clip_on_air`). **Further (this round):** pictures are now shared (`Pixels`, reference counted) between the recorder, the upload and the last-picture slot instead of copied; a clip's own recording is made at its own size, or the canvas size if the picture is larger, and any fitting happens on a thread of the recorder's own (`FitSink`), never in the tick; the clip's sound is read from a private copy of the decoder's window with one trip to the decoder's lock per block instead of one per 64-frame piece (about 25 a block before; `tests/clip_audio_continuity.rs` still passes, so no holes); the black picture at a clip's end is made once. The 200 ms cap on a microphone's backlog from the first round is REMOVED (it was not shown to be click-free or needed; the old 1 s limit stands). Tests: `a_portrait_video_on_air_costs_the_tick_no_resize_and_no_more_copying_than_a_camera` (studio-host `clip_on_air_work`: the host's real clip path, a portrait file generated by the test, counters for bytes resized and copied on the tick thread; no sleeps, the decoder is waited for by its own signal; **fails** when a clip picture is resized on the tick thread or pictures are copied again, checked by putting each back; the GPU tests fail loudly when there is no graphics adapter unless `STUDIO_ALLOW_NO_GPU=1`), `the_render_tick_goes_to_the_decoders_lock_about_once_a_block_not_once_a_piece` (studio-video). **Not proved:** how many milliseconds this saves on the phone; the slow-tick lines will say, and they now also go to `Documents/snapeye-diag.log` in a `-SNAPEYE_DIAG` run.
- Fixed (Studio recording: sound out of step with the picture; owner report on build .309.8). **Proved by the recording:** the audio and picture tracks end within one picture of each other, the audio has no gaps and the picture times are the real clock, so there is no drift and dropped pictures do not move the sound; the clip added stale pictures (on average 62 ms old, up to 227 ms, against 17 ms in the camera scenes), which the frame rate work removes. **Cause of the rest (by the code, not measured on a phone):** the camera's capture time and the microphone's hardware time were thrown away in Swift, so both were stamped when they reached the host: a picture is 60 to 120 ms old by then, a microphone's sound at least 100 ms (the buffers are a tenth of a second) plus the input's latency, so the sound in the file was typically 30 to 90 ms behind the picture. **Fix:** the shells now say how old each picture and each buffer of sound is (`snapeye_studio_source_frame_bgra_rotated_at`, `snapeye_studio_feed_audio_at`; the old functions stay and mean "unknown"); the host keeps the capture time of the sound waiting in each input, measures how old it is when mixed, and shows each camera picture that long after its capture; if the camera is the slower one the sound is made as old with silence put in front once (`studio_host::sync`; design/STUDIO-RECORDINGS.md, "Sound and picture together"). Skew in either path changes the hold, not the recorded offset. Tests: `a_flash_and_a_beep_made_together_are_together_in_the_recording_whatever_each_took_to_arrive` (studio-host `sync_recorded`: five camera and microphone paths, 25 to 110 ms and 0 to 90 ms, the flash's picture time against the beep's place in the recorded sound, each within 20 ms and the spread within 20 ms; the second test there records offsets of 100 ms and -100 ms without capture times, i.e. the first test fails without the change), unit tests in `sync.rs`, `CaptureAgeTests` (SnapEyeKit). One tick of picture quantisation (33 ms) is inherent. **Not done / unproven:** nothing here was run on a phone; only `AVAudioSession.inputLatency` is added for the microphone path (a Bluetooth or USB device that misreports its latency is not corrected); a stamp more than 2 s old is not believed and the picture or sound is stamped on arrival; the Mac app still stamps on arrival.
- Diagnostics: a `-SNAPEYE_DIAG` run on a device quits itself, with a line in the diary, when the device reaches the thermal state "serious" or worse, so a measurement can never leave a phone cooking (never active in a normal launch).
- Studio on iPhone: much less heat while only looking at the preview. Measured on a phone (output 2160p, three cameras, nothing recorded or sent): 147 % CPU, the phone fair after one minute and serious after two, and 29 % of all CPU was the engine scaling a 4K program down to the screen's size on the CPU every tick. While nothing is recorded, streamed or sent the program is now drawn at the size the screen shows (the same picture, drawn natively); Record and Go Live make the very next picture at the chosen size and rate, and everything recorded or sent is exactly as before. New plain switch **Preview at full quality** (Output sheet, Settings), off by default, to draw it at the full size anyway. `-SNAPEYE_DIAG` runs also write `Documents/snapeye-diag.log` with the CPU time. Tests in studio-video (`lite_preview`: size, colours, a recording through the toggle with every picture at the canvas size) and SnapEyeKit; `design/STUDIO-HEAT.md`. After-numbers on the phone are not measured yet.
- Tests: the two engine C-interface tests that set the output size and read the default size (`a_picture_above_1080p_is_told_by_its_size...`, `virtual_camera_ring_receives_the_program_picture_as_bgra`) failed one run in four. **Cause:** the "output changed" flag is process-wide and another test's host took it before the host under test did, leaving that host at 1080p; both tests also ran at once. Each case now makes its own host after the size is chosen, and the two tests take turns.
- Fixed (Studio on iPhone and Mac: a picked video lay on its side, cut to a small square at the top; owner report on build .309.5, 2026-12-25). **Cause (proved by test and by the numbers):** the file reader reported the upright size but the system hands out the pictures as stored (a portrait phone video is stored sideways), and the copy cut a 1080x1080 piece of the sideways picture into the top of a 1080x1920 buffer: a square 56 % of the frame's height, touching the top, on its side, as seen. **Fix:** `PictureOrientation` turns and un-mirrors the picture by the file's transform (all eight cases); a video file is shown whole and centred like a screen is. Tests: every turn and mirror at seven shapes, real files with a turn mark through the reader, and the compositor at seven clip shapes (`PictureOrientationTests`, `compositor.rs`). Documented in `design/STUDIO-RECORDINGS.md`.
- Fixed (Studio: static in the sound while a picked video plays; owner report on build .309.5). **Cause (proved by test):** the clip's sound window took its lock with `try_lock` and played silence for that block when the decoder had it, 64 frames at a time, and woke the decoder at every read; the old code returned 22 to 26 short blocks in six seconds in `tests/clip_audio_continuity.rs`, the new code none. A read now waits up to 2 ms and the decoder is woken a chunk at a time. Sample rate and channel layout were ruled out (`ClipAudioFormatTests`: 48 k, 44.1 k and 32 k, mono and stereo play as one clean tone). Longer dropouts in the first recording follow a phone that had slowed to 4 to 8 pictures a second.
- Studio: the recording card says the rate in words, "29.8 pictures a second, 2733 skipped" (`iso.json` gains `program_pictures` and `program_expected`; older recordings are read from the engine's sentence). The two recordings the owner reported ran at 8.5 and 4.0 pictures a second at 4K (asked: 30), falling steadily as the phone heated. The compositor now keeps its readback buffer between pictures (a 4K read took 7.8 ms with a new 33 MB buffer each time, 1.5 ms with one kept). Nothing is capped.
- Studio on iPhone: a picked video's pictures kept in memory follow its size (12 and 8 up to 1080p; fewer above: a 4K clip held 660 MB, which on a phone running cameras and a 4K program can lead to the memory warning that stops the cameras).
- Studio: a picked video is named by its file, or "Video" and its date when the name is made up (`picked-<UUID>`), in the scene strip and Effects, nine languages; clips named that way by an older build read the same.
- Fixed (Studio on iPhone and Mac: "No picture yet" in the large on-air and Next views whenever the output is above 1080p; owner report on build .309.3): the app read the program and preview pictures into a buffer sized for 1080p (8.3 MB). A picture the screen shows at full detail, or an output of 1440p or 2160p (2868x1613 on an iPhone 18 Pro Max, 3840x2160), is bigger, so the engine refused the copy exactly as it does when there is no picture yet, and the views stayed black while the thumbnails (a smaller path) worked. The engine had pictures all along, which is why the first-picture fall-back did not step down. New `snapeye_studio_frame_size` tells "no picture yet" from "buffer too small"; `StudioFrameReader` grows the buffer to fit (never above 8K) and keeps it. Tests: every size above 1080p at 24, 30 and 60 in the app's reader, and the real engine at 2160p and 1440p, 30 and 60, refusing the 1080p buffer and filling one made for it.
- Fixed (Studio on iPhone: cameras on, but no camera scenes and no previews, with the red banner "Studio sent something this app does not understand"; owner report on build .309.2, 2026-12-24): the app read each reply from the engine as one piece, so one control, option or word it could not read threw away the whole state and Studio stayed empty (the state is only replaced by a whole one). Each part is now read on its own: a control or option keeps its usual values when it leaves them out, an element that cannot be read is dropped and the rest of the state is kept, and a refusal's extra words are read one by one. A reply that still cannot be read is written down with the reason and the start of the reply (`Studio projects/studio-wire-errors.log` in the app's files), so the cause can be found afterwards. The session saved on the phone also held the three cameras as sources with no scene showing any of them; the engine refused switching such a camera on again as a duplicate, so it ran with nothing to put on air. Switching a camera on now gives a source that has no scene its scene back (`source_add` in `studio-core`, `needsSource` in the app). Tests: the engine's real replies at 1080p 30, 1080p 60, 720p 30, 540p 30, 2160p 30 and 2160p 60 with three cameras, and the phone's saved session, replayed through the app's client (`WireReplayTests`, fixtures from `crates/studio-host/tests/wire_dump.rs`); lenient reading of bad parts; a saved choice from an older build never breaks startup; the scene-less camera case. The exact message that failed on the phone was not recoverable (the app kept no record of it), so the first cause is not proven; the log will say if it happens again.
- Fixed (Studio recording on iPhone: choppy sound, 9.6 pictures a second, camera files that stop; build .309/.311b reports, five recordings kept from the phone; `design/STUDIO-RECORDINGS.md` "Choppy sound and a low rate"). **Sound (proved from the file and the code):** the 4K 60 program file had 281 runs of exact silence of 10 to 100 ms (22 % of its 10 ms windows) while its container timing was clean; the same scene at 1080p 30 had one. The host mixed the sound on the engine's own turn, at most three 1600-frame blocks a turn, and the audio runtime put each block at the wall clock when it was more than 40 ms ahead of the samples (`STALL_TOLERANCE_US`) and dropped catch-up blocks as stale; a turn 100 to 200 ms long (4K 60) therefore skipped the sound it owed and the files filled the gap with silence. **Fix:** while a recording runs the host mixes every block it owes (up to two seconds) and the recording places them one after another on the show clock (`Engine::process_follow`, `skip_audio_frames`, `audio_catch_up` in `studio-host`), the first block starting where it belongs rather than a late turn later; where it must give blocks up, the files carry that as a counted gap, never a drift. Test `crates/studio-host/tests/audio_late_ticks.rs` runs the real mixer with turns 33 ms to 1 s apart: the old policy leaves silent gaps, the new one has none and the right length. **Rate (partly proved):** the pause card's own file was 3840x2160 at 60 and ended 22 KB (a still picture encoded 60 times a second as a second 4K encoder session). A source's file now skips a picture identical to the last one (one picture a second is still written; the file holds the last picture as before); tests `studio-video/tests/unchanged_source.rs`. That the encoders (program 4K, the 1080x1920 camera files, the picked video) are what held the engine turn at about 100 ms is the reading of the manifests and code, not a measurement: it needs the phone. Pictures the program could not make are not hidden: timestamps stay on the wall clock. **Playback:** the recording viewer made a new `AVPlayer` in its `body`, and the Studio screen behind it redraws on every engine update, so playback restarted and stuttered even for healthy files (the 4:14 1080p 30 file measured 30.3 pictures a second, max gap 40 ms); one player now lives for the sheet. **Light recording** (Record each source separately off) now lets go of the per-source sound it used to queue forever. **Not proved:** why the three camera files (1080x1920) fail with `-16364` after five pictures (the same at 1080p 30 and 4K 60; with the switch off the same scene records cleanly): the encoder-session theory is a guess.
- Studio recordings: a problem is said in a plain sentence first and the technical text (file names, error domains, codes) is behind a "Details" tap, in the Recording saved card and the Studio recordings list (`StudioRecordingWords`, nine languages): "The back camera's own file stopped after 0.6 seconds because the phone ran out of video-encoding memory. The main recording was not affected."
- Studio on iPhone: a camera's own file whose writer fails (the owner's three camera files died after exactly five pictures, at 1080p 30 and at 4K 60, with "no picture memory") is no longer lost for the rest of the recording: the engine starts it again as a new part (`iso-cam-back-2.mp4`, up to three restarts, one second more of wait each time), the manifest lists the parts in time order (`start_us`), the note says what happened, and a re-render reads the source through its parts (`PartsIso`). The per-source encoder is also asked for less (no picture reordering, a key picture every two seconds). **Not proved:** why the encoders failed on the phone (a guess: hardware encoder sessions beside the picked video's decoder); the restart is the safety net whatever the cause. A recording whose engine drew fewer pictures than its rate allows now says "N pictures were skipped to keep up" in the manifest and the saved card. Tests: `studio-video/tests/source_restart.rs`, `skipped_pictures.rs`, `studio-host-ffi` (the separate-files switch reaches the recorder).
- Studio on iPhone: a size or rate chosen in the Output sheet or Settings applies while Studio is open (scenes, sources, cues and sound kept): no closing and reopening. During a recording the sheet says "Applies when this recording ends." and it applies by itself then. The program's turn follows the rate it really runs at. **Watchdog:** if the program makes no picture within three seconds of starting or of a change (the owner's 2160p 60 showed "No picture yet" with the camera thumbnails alive), the engine steps down to the next lighter size and rate, says so in plain words with Try again, and keeps the stored choice. A draw that panics no longer ends the engine's turns for good (the tick thread was unguarded: every turn after said "the previous tick is still rendering"); the program is made again. Engine: `Engine::set_output`, `Program::resize`, `Studio::set_output`, `recover_program`; the wording "next time SnapEye opens" and its pending lines are gone from the app, the guide in nine languages and the docs. Tests: `studio-video/tests/live_output.rs`, `studio-host/tests/live_output.rs`. Not proved: what exactly left the owner's phone without a picture (no engine log was kept).
- Studio on iPhone: before a heavy recording starts (every source saved separately with three cameras, or two at 4K or 60) a notice says which combination is too heavy and offers "Record anyway", "Turn off separate files and record" or Cancel; nothing is lowered. Record each source separately is now in three places on the same setting: the Output sheet (first card), Settings (first card of the quality area) and the Outputs panel's Recording card; UI tests reach all three.
- Studio on iPhone and iPad: the corner picture can be dragged and pinched (Scenes panel, Picture in picture set-up). A small preview of the picture shows it live: drag it anywhere (it snaps to the four corners, the margin lines and the centre lines within 3 % of the picture, keeps the 2 % margin and stays inside), pinch to resize (15 to 60 % of the width, the chosen Shape kept; the slider now goes to 60 %). The corner chips, Size slider and Shape chips read and change the same tile (size and shape keep where the picture is; a corner chip moves it to that corner). Pure geometry in `StudioLayoutMaths` (`pipMoved`, `pipPinched`, `pipResized`, `snapped`) with unit tests; compile-only UI test in `StudioPhonePanelTests`; one help line in nine languages. Saved projects: the project-version-3 move now also reshapes a corner picture that is the old 3.2:1 strip at ANY width (nobody could choose it; it keeps its width and corner and becomes 16:9); everything else is untouched. The upper-part crop for portrait cameras now applies only to tiles smaller than the canvas (the compositor and thumbnails); a full-canvas picture is trimmed evenly as before.

- Fixed (Studio, corner picture too narrow; owner report, iPhone 18 Pro Max): the small camera in Picture in picture was a strip, 285x90 px in a 1141x643 picture (25 % of the width, 14 % of the height, 3.2:1), and cut a face to forehead and glasses on the on-air view, Next and the thumbnail. **Proven cause:** `Rect::pip` (engine) and `StudioLayoutMaths.pipRect` (phone set-up) turned "16:9" into a height by dividing the width by 16/9 *in canvas units* (0 to 1 each way). On a 16:9 canvas that makes the box 16/9 x 16/9 = 3.2:1 on screen (0.25 x 0.140625 of 1141x643 is 285x90). The height must be `width x canvas aspect / aspect`. **Fix:** `Rect::pip_on(.., canvas_aspect)` (and the Swift twin) get it right on any canvas; the four built-in corner layouts are 30 % x 30 % (16:9 on screen, a whole face with headroom, default `PIP_FRACTION`); Picture in picture set-up gets a Shape choice (Wide 16:9, Standard 4:3, Square, nine languages) beside Corner and Size. A cover crop that has to trim the top and bottom (a portrait phone camera in a wide box) now keeps the upper part, where faces are (a quarter of the trim from the top, `FACE_ANCHOR_Y`; `fit_anchored` for an even trim). **Saved projects:** project version 3 moves a saved layout whose `cam1` tile is exactly the old default (25 % x 14.0625 %, in a corner, 2 % margin) to the new picture in the same corner; any other geometry is left alone. Tests: `pip_looks_the_aspect_it_asks_for_on_any_canvas`, `built_in_corner_pictures_are_16_9_and_big_enough_for_a_face`, `the_old_strip_default_migrates_to_the_16_9_corner_picture`, `a_picture_the_person_shaped_is_left_alone`, `fit_trims_to_cover_and_shrinks_to_show_whole` (portrait source in the corner picture), Swift `testPipLooksTheShapeItIsAskedForOnTheCanvasItIsOn` and shape read-back. Speaker and strip's thin strips are by design and listed in `design/STUDIO-LAYOUTS-PHONE.md`.

- Fixed (Studio on iPhone: recordings stopped on their own; build .309 report, six recordings kept from the phone). **Evidence:** four of six recordings ended by themselves (at 0.245 s, 0.287 s, 15.7 s and 20.7 s) with `recording stopped: the app could not write a picture to .../iso-<source>.mp4 (-1)`; every failing file was a source's OWN file (`iso-cam-back`, `iso-cam-front`, `iso-picked-*`), never the program file, which was healthy and was thrown away with the rest; the two good recordings used the same seven files. The phone's crash reports (`systemCrashLogs`) hold no SnapEye crash and no memory kill in those minutes, so it was not a crash or the system closing the app. **Proven cause of the stop:** the engine ended the WHOLE recording when any one file's writer failed (`fail_recording`). **Not proven:** why the writer failed: the writer's own reason was dropped by the `-1` return, and the phone's unified log needs root to read. The writer fails a file when its encoder does not take a picture for 1 s ("not keeping up", the engine's thread blocking up to a second per file, seven files in a row), when its picture pool fails, or when AVAssetWriter itself fails; the failures at 0.25 s and 0.29 s (two files of 0 bytes) fit the encoders starting together, the later ones fit a file that began late (a picked clip) falling behind; neither is confirmed. **Fix:** (1) the writer's own words (status, error domain and code, underlying error, pictures written, time) travel with the `-1` (`snapeye_studio_set_sink_reason_callback`) into the recording's problems text, which the Recordings list and the "Recording saved" card show. (2) A source's own file failing no longer stops the recording: that file is dropped with a note ("cam-back: its own file stopped at 4.0 s (...); the program recording carried on"), what could be closed is kept, the program file and the other sources go on. The program file failing still stops the recording and says why. (3) A source's own file whose encoder is behind no longer holds up the engine: the picture is left out of that file (a gap, counted and reported at the end) instead of waiting up to a second; the file fails only after five seconds of nothing. The program file still waits. (4) Settings > Record each source separately (on by default, as designed) turns the per-source files off for a recording that writes only the program: one video encoder instead of up to eight. Apple publishes no limit for concurrent hardware encoder sessions on iPhone, so nothing here relies on one; the switch exists because the load is real and the person should decide. Tests: `record_failure` (program failure stops; a source's file failing to write, to close or to open does not; fail before, pass after), `callback_reason` (the writer's words reach the manifest; left-out pictures are counted), host state `recording.last`, Swift tests for the reasons and the list.
- Studio on iPhone: recordings are easy to find. Studio recordings (folders in Documents/SnapEye Studio, shown by Files under On My iPhone > SnapEye) were never listed in the app; the Recordings tab only listed screen recordings. **Fix:** when a recording ends a "Recording saved" card floats over the picture (length, size, where it is, Watch, Show in Files, All recordings), or says it stopped early, with the reason; the Outputs panel and the Capture tab open a list of every Studio recording, newest first, each with how it ended (saved, saved with problems, stopped early, not finished, no video) and Watch, Show in Files and Share. A folder left by an app that closed mid-recording is listed as not finished.
- Studio on iPhone: capture size, frame rate and output size are where Record and Go Live are. A chip "Output 1080p 30" beside them says what the program is recorded and streamed at and opens one sheet with camera size and rate, picture detail, recording and streaming size and Record each source separately; the Outputs panel's Recording card has the same entry; Settings keeps the cards. Every choice applies while Studio is open; during a recording the sheet says it applies when the recording ends.
- Fixed (Studio plan sheet): with Studio on it still read "Keep trying everything else", was mostly empty and ended in a hard-edged grey slab that ran off the bottom. **Cause:** the bottom bar drew a system material (`.background(.bar)`) over the dark sheet, which renders as a lighter grey rectangle with a hard top edge, and the sheet was always full height around a few lines. **Fix:** the bar is the sheet's own surface under the home indicator with one hairline; a held plan (and a trial) is a half-height sheet that can be pulled up for large text, shows the plan in a card, offers Manage subscription and Restore purchases, and closes with Done; "Keep trying everything else" is only for a sheet that still has something locked. Tests: layout unit tests for each state, UI tests (compile-only here) for the held-plan sheet.
- Fixed (recording, Mac; engine): a recording's file could end one to three pictures short, reported as "the encoder lost the last N of M pictures" (seen once on a heavily loaded Mac in `begin_timing`). **Cause:** GStreamer 1.28.9's VideoToolbox encoder (`vtenc_h264`) drains at the end of the stream by pausing its output thread; when that thread had not yet taken the last picture off its queue (a starved machine), the picture was thrown away. Debug log of a lost file: `finish`, `VTCompressionSessionCompleteFrames ended`, `paused output thread`, `buffer queue cleaned` with frame 3 still queued. Plain `gst-launch` (no SnapEye) lost a picture in 1 of 240 files under load; x264 never did. **Fix:** the writer sends six copies of the last picture behind it for VideoToolbox files, so any loss falls on the copies, then cuts the file back to the real count (`identity eos-after` remux, no re-encode); a file still short is reported as before. Regression test `gst_end_of_file` ends 320 files, eight at a time, under busy threads: 8 files lost pictures before the fix (one lost three), none after.
- Fixed (layout set-up card): its accessibility identifier was put on every control inside it, so the source pickers, swap, sliders and reset all answered to `studio-layout-setup` for automation; each control keeps its own identifier again. The phone UI tests now scroll the Scenes list to a layout that a lazy grid has not drawn yet instead of waiting for it.
- Build: clippy 1.101 (`unnecessary_lazy_evaluations` in `studio-follow` song position, `items_after_test_module` in `studio-vst3` remote) is clean again; no behaviour change.
- Studio camera quality, 60 pictures a second (build .311; `design/STUDIO-CAMERA-QUALITY.md`): 60 joins 15, 24 and 30 as a fixed rate. It is opt-in (Automatic stays the default and runs exactly as before), heat never lowers it, and it is offered only where a camera format does 60. When chosen, the engine turn is 16.7 ms instead of 33 ms and the recording and streams run at 60 with half as much bitrate again, from the next start (`snapeye_studio_set_program_fps`). Crash safety: a choice the device's memory cannot carry (60 under 4 GB, 4K with 60 under 8 GB; judgements, not measurements) is shown off with the reason and refused, a saved one returns to Automatic, a memory warning at a heavy choice stops the cameras with a clear message instead of letting the system close SnapEye, and a late engine turn is dropped rather than repaid at full speed.
- Studio on iPhone and iPad: camera quality is the person's to set (build .311; `design/STUDIO-CAMERA-QUALITY.md`). The cameras were fixed at 720p (30, 24, 15, then 540p) and the program on screen at 1080p (720p under 4 GB), and a recording or stream could not be larger than 1080p, whatever the device could do. **Cause:** SnapEye's own limits (`CameraPlan.steps`, `StudioController.viewSize`, the 1920 by 1080 canvas), not the hardware. **Fix:** Settings has Camera quality (size 540p, 720p, 1080p, 4K and rate 15, 24, 30, each Automatic or fixed), Picture on screen (Automatic or the screen's own pixels) and Recording and streaming size (Automatic, 720p, 1080p, 4K, applied at once). Automatic is what ran before. A fixed choice is never lowered by heat, by the number of cameras or by the system's heat cost; SnapEye still says when the device is warm or hot, and the system's own stop of a camera is still shown. Only what the device's cameras offer is listed, switched off with the reason otherwise (never replaced by another size); a size the system does not allow in a multi-camera session runs one camera at a time and says so; a camera that does not fit at the chosen quality waits and says so. Engine: `snapeye_studio_set_output_size` sets the canvas, recording and every destination's size (the bitrate rises with the picture area). Proved by unit tests, a 4K recording through the host on the Mac and UI tests on made-up camera formats; whether a phone sustains 4K (heat, memory) and which camera formats a phone allows beside other cameras need a physical device.
- Layouts can be set up on iPhone, iPad and Mac (Studio, Scenes panel; `design/STUDIO-LAYOUTS-PHONE.md`). Under the layout cards a card "Set up …" appears for Side by side, Picture in picture and Four across: choose the source for each picture, swap the two pictures, change the split (Side by side), choose the corner and the size of the small picture (Picture in picture), and zoom, move or trim the picture in each place. It uses the engine's own presses (`layout:<id>` with the slot list, `layout_save`); changes are kept as one project layout per kind and "Back to the standard layout" returns to the built-in one. Labels fixed: "Picture in picture" and "Dip to black" were cut off on a phone; layout and transition names now wrap. Tests: unit tests for the pane assignment, swap, split, corner and size, crop and zoom; UI tests for the phone panel upright, on its side, at large text and in German.
- Studio on iPhone and iPad: the app locked up and slowed down with the cameras on (build 1000099.304 report). The one `StudioHost.lock` (an `NSLock`) was held across every engine call: each camera's picture, each block of microphone sound, each picture read and every request, so the main thread's requests and the microphone waited behind whichever camera call the system had descheduled. Measured on the engine (three 720p cameras, a microphone, picture reads, a request every 100 ms, Mac under load 90 to 150 standing in for a throttled phone): the main thread's wait for the lock averaged 8.7 to 9.0 ms and reached 72 to 80 ms, the microphone averaged 4.2 to 4.5 ms and reached 58 to 70 ms; with the feeds and reads out from under the lock the main thread's wait is 0.00 ms (0.10 ms worst) and the microphone averages 0.7 to 1.6 ms. The feeds and picture reads no longer take the request lock (the engine has its own locks); the picture pump's `thumbnails_watch` request no longer runs on the main thread. Heat reported again at the step it already was (every camera that leaves, every plan, every thermal notification) no longer reconfigures every camera's session: twenty reports of "fair" made 20 full reconfigurations, now none (unit test). A light meter (`StudioPerf`) writes one line every five seconds to the app's diary and the unified log (`studio perf 5s: main stall max, pump read, main draw, thermal`). `design/STUDIO-HEAT.md`.
- Studio heat (iPhone, iPad, Mac; engine): three cameras and a microphone made a phone hot and throttled. Measured on the engine at three 720p cameras: the engine's tick made a full-picture thumbnail of every source on every picture (now five times a second) and scaled the program view with per-pixel arithmetic done again for every pixel (the same bytes, 2.3 times faster); each camera picture went through three passes, two full-size buffers and a clone (one pass, no clone); CPU seconds per 8 s fell from 7.5 to 4.1 with three cameras and from 5.7 to 3.4 with none feeding. Three or more cameras now start at 24 pictures a second; the device's own heat (fair, serious, critical) lowers every camera's rate and size and says so in a short note; the picture pump reuses one read buffer instead of allocating 8 MB twice a tick. Tests pin the one-pass conversion, the thumbnail and the scaler against the plain versions, and the start step and heat steps. design/STUDIO-HEAT.md has the numbers.
- Front camera (iPhone, iPad, Mac): the picture arrived turned a quarter. The capture connection now turns the picture by the system's angle for that camera as the device is held, and never mirrors it (a front camera is mirrored in the person's own preview only); the engine and the remote sender turn only what the connection did not, so nothing is turned twice. Tests cover every way the device is held with every window layout for both cameras, the remaining turn and the mirror rule.
- Remote camera: a choice of lens. A phone or iPad with more than front and back (ultra wide, telephoto) shows a lens menu in place of Flip, applied to the running capture without touching the connection to the computer. The same on Android (lenses judged from focal length and sensor size) and in the browser camera page (stepping through the labelled lenses). Nine languages; the Studio guide's remote-camera step says so.
- Studio on iPhone and iPad: the Studio / Slides switch at the top is gone. Slides are the Studio's own panel from the rail, and the panel now carries everything the old Slides page had: Open slides, the AirPlay choice, the deck's name and any error opening it, Present on the device's own screen, the presenter view while a second screen is connected (current and next slide, notes, clock), speaker notes and the thumbnails to jump to a slide. About is in the Settings panel and the "Go to" menu no longer repeats Slides or About. The Present command (Cmd-4) opens the Slides panel; the help guide's steps in nine languages say so. The Mac never had the switch.
- Studio on iPhone: the Effects panel scrolls to its real end. The panel's content was given a guessed height (500 pt), so the line under Straighten ("Used in ..." and Reset) was cut off at the panel's bottom edge, more so with large text and in German. The content is now measured at its natural height and ends with room under it, at every panel height. A unit test pins the stage's size (it depends on the width alone) and CI UI tests scroll to the end at the default size, with large text and in German.
- Studio on iPhone: end room in the panels. Scrolled to the end, the Effects panel's last line ("Used in ..." and Reset) stopped 24 pt above the panel's rounded bottom, and Settings' last card (About and support, the plan button) 28 pt: inside the 40 pt a control must clear to be comfortably reachable. The Effects column now ends 48 pt under its footer and the other scrolling panels get 24 pt more end room (Slides keeps its snug height).
- Studio on iPhone and the web Studio at phone width: Record and Go Live sit side by side in one row with equal widths (they were two rows on the iPhone); the lock marks stay and a locked one still opens the plan. They stack only at accessibility text sizes. Cut and Take are a row of their own only while Preview first is on.
- Studio (iPhone, iPad, Mac App Store): the Studio plan shows itself, rarely. Someone who has had five Studio sessions of five minutes or more on three different days and has bought nothing sees the plan sheet once, as the Studio is opened and before anything is under way. Three times in all, weeks apart, never to anyone who paid. The plan stays in the Studio settings and behind "Free preview".
- Studio on iPhone and iPad, CI fixes: the scene strip is rebuilt when a panel opens or closes (on iPad its tiles stayed drawn where the narrow strip had them, so a tap on a scene after the Rundown was used landed on nothing); the Effects panel scrolls on a phone on its side too (its tools were squeezed into a 24 pt strip); Media's import buttons stack in the narrow landscape panel instead of spilling over the picture. UI tests reach panel controls with one helper that scrolls a control whole into the panel (a sliver of 2 pt counted as hittable). Windows: the monitored-output test waits for the sound, not 5 s.
- Review fixes: the web Studio library lists "N steps" and "N scenes" in all nine languages (it said cues, in English only), the dead cue and old help strings are gone from the web tables, the phone landscape rail's Help is a book so it never looks like the open panel's own "?", a held-camera banner moves clear of a floating panel, and the paid list names the monitor sound output.
- Studio, every platform: one word for the rundown. A part of the show is a **step** everywhere a person reads (the Studio guide in nine languages, the key list's "Next step" and "Previous step", the media end-of-clip choice, the sample-video help line, the engine's refusals such as "a step needs a name"); "cue" stays in code and protocol ids only. The guide now describes the Rundown as it behaves: tapping a row only makes it next, Next puts the step on air, Add the first step saves what is on air, examples add empty named steps, Remove asks first and offers Undo, and Follow speech is a closed row under the rundown until the words of your slides are loaded. The "Sung words / Spoken words" choice is gone from every language, and the guide's Follow speech steps no longer mention it.
- Phone camera screen, review fixes (iPhone, iPad, Android, browser page; `design/CAMERA-SCREEN.md` 15). Browser page: a panel drops its least important lines instead of clipping or scrolling; the code box shows two whole lines; one status chip, no repeated sentence; "Use this code" is loud only when there is a code; scanning has no panel and the round control stops it; the five controls sit on one line with their captions clear of each other and the window edge; the Connected chip reads on a bright picture. iPhone and iPad: the sent picture's flat-device test no longer treats "not known yet" as flat, and its flag is locked; Try and scan keep their side controls either side of the round control; the keyboard no longer shows the controls through it; the first screen keeps its privacy line and Try while typing wherever there is room; leaving the app wakes a dimmed screen; Remote and Capture are dark like the rest; the Try hint no longer says a computer receives the picture while the pill says nothing is sent. Android: Try's control is neutral instead of the red of a recording and its connect chip sits clear of the controls. Tests: layout checks that no panel clips, circles share a line and captions stay clear, new web and Android gallery states (German, light scheme, refused camera, unsupported browser, muted microphone, Fit), a 375x667 and 667x375 window test on iPhone. Strings in nine languages (one iOS, one web).
- Android camera screen rebuilt as a camera (design/CAMERA-SCREEN.md 9.1): the picture fills the window the right way up in both orientations (fill by default; a remembered Fit control shows exactly what the computer gets; the front camera is mirrored on screen only), one fixed control edge (bottom when the window is tall, the end side when it is wide) holds the round control (teal Start the camera, red Stop), Flip, Fit, Mic (with its level as a ring and the input menu) and Dim, each captioned, and the words Camera / Remote / Capture / About replace the navigation bar on this tab (tap, or drag along the strip; the picture takes no swipe). Pairing and the answer code (with a QR code where there is room) float in a panel beside the controls and leave once the computer has the picture; nothing scrolls. Try it on this phone stays one tap from the first screen and its "Nothing is being sent" label stays on screen. The session's state (try or real, facing, link, code, error) now lives with the camera, so turning the phone or visiting another tab no longer loses the code still to be carried to the computer; a lost connection reopens the connect panel with the reason. The notification says whether the camera is a local preview, waiting for a computer, or streaming, and the screen stays on while the camera is on. Pairing, the foreground service and the upright-frame maths are unchanged. Strings in nine languages. Tests: CameraLayoutTest, CameraScreenTest (Robolectric: no scrolling, picture is the window, edge per orientation, strip navigation) and CameraGalleryTest (emulator, API 30 and 35: both orientations, layout checks, state survives a turn, pictures saved as gallery-camera-*.png in the emulator artifact, pulled on a red run too).
- Browser camera page (the page a phone opens without the app), rebuilt as a camera to the same spec (`design/CAMERA-SCREEN.md` 9.2). The picture fills the whole window in portrait and landscape, always dark with the teal accent; the round Start the camera / Disconnect control and captioned Microphone (a switch that silences the sound track), Fit (shows the whole picture as the computer receives it, remembered) and Switch camera sit on one edge that never scrolls: the bottom when the window is tall, the right side when it is wide, inside the safe-area insets. The pairing steps and the code to copy float as panels over the picture (a panel may scroll inside itself on the smallest phone; the page never scrolls); scanning uses the whole window as the viewfinder with a reticle; the front camera is mirrored on screen only; the code panel still leaves once the computer receives. Fixed: switching camera used to stop the sound being sent; it now replaces only the picture track. Pairing, ids and existing wording are unchanged; three new strings in nine languages. New web test `web-tests/camera-layout.mjs` (run by `npm run mobile`) checks 375x667, 667x375, 390x844, 844x390, 820x1180 and 1180x820 in every state each engine can reach: no page scroll, the picture box equals the window, controls on screen, at least 44 px, not overlapping each other or a panel, on the right edge; and photographs each state into `out/<browser>/gallery/` in the `web-<browser>` artifact.
- iPhone and iPad camera screen, rebuilt as a camera (spec in `design/CAMERA-SCREEN.md`). The picture now fills the whole window the right way up in every orientation, and nothing on the screen scrolls. One edge holds the controls: the bottom when the window is tall, the side when it is wide (on an iPhone, the end with the home indicator, so the big round button stays under the same thumb; on an iPad, the right). The round button does the one main thing for the moment: Scan code (reading now happens in the picture itself, not in a sheet), Cancel, Back to pairing, or Stop. Beside it, captioned buttons for Flip, Fit (show the whole picture the computer gets) or Fill, Microphone and Dim. The tab bar no longer floats over the picture: on the camera screen the app's four screens are a word strip beside the round button, as a camera shows its modes (tap a word, or drag along the strip); the other screens keep the tab bar, and a stream keeps running while they are open. The code to send back to the computer floats over the picture and goes away once the computer connects. "Try without a computer" is unchanged in its words and one tap from the first screen; its "Sample: not sent anywhere" label stays on screen, and its microphone switch, which never did anything, is gone. **Fixed:** the picture was on its side in landscape. In Try the preview was never turned at all; in a paired session both the preview and the picture sent to the computer followed only the device's tilt, so a phone or iPad that started lying flat, and the iPhone app on a Mac, sent a sideways picture. The preview now uses the system's rotation coordinator, and every sent frame is marked with the same capture angle, falling back to the way the window is laid out while the device lies flat (a pure, tested table in SnapEyeKit, `CameraUpright`). Also: a bad code or a pasted answer now stays on the first screen with the reason instead of showing an empty session; a lost connection returns to the first screen and says to make a new code; the screen no longer locks by itself while the camera is on; Dim covers the whole window and clears itself if the stream stops; a refused camera says so with an Open Settings button (and the Remote's scanner says so instead of showing black); the iPad keeps its camera in Split View and Stage Manager where the system allows it; the iPhone app on a Mac can choose among its cameras by name. New strings in nine languages. Tests: layout tests in portrait and both landscapes on iPhone and iPad (picture fills the window, controls inside the safe area and clear of each other, no scroll view, no tab bar over the camera), the strip and the tab bar back, the code panel leaving on connect, a bad code, the keyboard in landscape, scanning in the picture; the CI now uploads a gallery of every camera state in both orientations on every run (`gallery-ios-iPhone`, `gallery-ios-iPad`). A simulator has no camera, so a real picture's uprightness on a device rests on the tested table and needs a check on real hardware.
- Recording viewer (iPhone, iPad, Android), rebuilt like the system's video viewer (spec in `design/RECORDING-VIEWER.md`). The recording fills the whole window at its own shape; the controls float over it and a tap hides them; nothing scrolls, upright or on its side, down to the smallest phone. A filmstrip of the recording's own pictures is the scrubber: drag or tap to move, a tick for each mark (a tap near a tick lands exactly on it), and in Trim mode two handles on the same strip in place of the two sliders, with "Keeps 0:03 of 0:06" and "The original is kept." beside them. One toolbar holds Share, Mark, Save frame, Trim, Save video (iPhone, iPad) and Delete. **Delete recording is new**, in the viewer and in each row of the list: it asks first, says which recording ("The screen recording from 5 Dec 2026 at 3:14 PM (0:42)"), that stills and copies saved to Photos and trimmed copies are kept, and that it cannot be undone; in the viewer the question is its own dark card with a teal Cancel and the one red word for the delete. It is bound to the recording itself and not to its place in the list, leaves a recording alone that changed since it was asked, and removes the thumbnails with the file (Android also shows the system's own consent step where the gallery requires it). The list shows a picture, a plain title ("Screen recording", "Trimmed copy") and the date and length; trimmed copies are numbered and a copy of a copy does not stack the word. **The black preview was the recording's own first frame, not a playback fault:** the old viewer drew the video in a small box and showed the very first frame, which for a screen recording is SnapEye's own dark Capture screen; the viewer now opens on the first moment that is not dark, large, and the first Play still starts at 0:00. Proven with generated recordings in CI; a real screen recording has not been measured, and every open on iPhone and iPad writes its first-frame brightness to the diary (numbers and error codes only, never a file name or the system's wording of an error) so the first one settles it. A recording made with the device on its side is now written upright (generated buffers only so far). A recording that cannot be played says so and offers only Share and Delete. Fixed on Android: a trimmed copy could begin seconds before the start that was chosen (the start handle now rests on the key frame the copy really begins with; on iPhone and iPad the copy is cut without re-encoding too, and a test now starts it between two key frames, checked from the file's own key frames, and shows it begins on the chosen picture). Review fixes: at a big text size Done is as large as the title and the top bar's date and length take a line each; the toolbar keeps its words at the standard size before it gives them up; "Save all marked frames" keeps its words on its side; the toolbar words on a narrow Android screen break at their space; the floating panels are darker on Android so they read over a light picture; the Android filmstrip is only photographed once its pictures are in; the list's Delete on Android is a quiet icon and its row keeps room for the title. New strings in all nine languages. Tests: unit tests for the filmstrip, trim, snap, title, thumbnail-cache and layout maths and for what Delete removes; UI tests on iPhone and iPad and instrumented tests on Android 11 and 15 emulators (fit without scrolling, opening on a picture, hidden controls, marks, frame steps, rotation, trim, delete, the unplayable case, large text, other languages, a tablet window) with a picture of each state kept in the CI artifact. Still to check on a device: real recordings, Save to Photos with the system's own question, the share sheet's contents, and Android's consent step. The store picture `04-stills.jpg` shows the old viewer.
- iPhone and iPad Studio: several cameras now all keep moving. Each camera had a capture session of its own, and a phone or tablet lets one ordinary session own the cameras, so switching on a second camera silently stopped the first and its last picture stayed on screen as if live ("only the last camera added keeps updating"). All Studio cameras now share one rig: one multi-camera session where the device supports it (each camera added and removed on its own, without stopping the others), cameras chosen from the groups the system says can run together, and picture size and rate stepped down in a fixed order (720p at 30, 24, 15, then a smaller picture at 15) while the hardware budget or heat needs it. A camera that cannot run beside the ones already on, or that is paused (another app or the Camera tab has the camera, the background, Split View, heat) or stopped, says so in words under its switch, dimmed on its scene tile and over the big picture, and starts by itself when it can; on a device that runs one camera at a time the newest one runs and the others say they are paused. Nothing waits on the main thread. Mac: a camera that fails to start or stops (an error, another app) now says so too. Tests: SnapEyeKit `CameraRigTests` (a made-up device), `StudioCamerasTests`, UI test `StudioCamerasUITests`.
- Studio Effects: pick a source by its live picture and crop, turn, straighten and mirror it right on that picture, in portrait and landscape, on every platform. Spec in `design/STUDIO-EFFECTS.md`. The panel offers only pictures worth framing (the engine now says each source's kind, the scenes that use it, whether it is on air or next, and whether it is `adjustable`; the pause card, the audio-only picture, words and scenes' leftover placeholders are gone from the list), the stage shows the source's raw picture (`source:<id>` thumbnails) with a crop box whose handles follow the finger at any turn, Straighten is a ruler from -45° to +45° that snaps to level, Mirror and Original are buttons, and nothing scrolls for the core task; an iPhone held sideways gets the stage on the left and the tools on the right. A change to a source that is on air lands when the finger lets go, and the badge says so. Scene thumbnails in the strip now show a source turned, mirrored and cropped as it is set. iOS's engine thumbnail buffer is large enough for the 480-wide source pictures. Strings in nine languages; kit, Rust, iOS and Mac UI tests; CI uploads `effects-gallery-*` screenshots. Windows and Linux (web Studio): Effects › Picture is the same one card (picture tiles, the stage with corner and edge handles, mouse, touch and arrow keys, the same tools), a whole-screen sheet on a phone and two columns when the window is short and sideways; the old drop-down, number fields and two fake previews are gone; `studio-ui-screens` holds the `picture-panel-*` shots. Tiles name On air and Next in words and wrap a name to two lines; the stage hugs the picture, says how to crop until something is cropped, and arrow keys on a crop edge mean the same on every platform (right and up crop more, held keys are throttled, and on air they land when the keys rest).
- Studio, every platform: a Studio nobody set up is blank, and adding a sound input is one choice. **Cause:** the engine started every Studio on a colour test rig with two made-up microphones ("Host mic", "Room mic"), reopened the last session whatever it held, and earlier builds loaded the sample production by themselves, so sample channels ("Host mic", "Guest mic", "Music bed"), sample scenes and titles stayed in a Studio whose owner never opened the samples; "Start a blank studio" only wrote a flag, and on Windows and Linux reopening the Studio window brought the rig back. **Now:** a person's Studio starts with one empty scene and no channels, titles, cues or clips (`HostConfig.starter_rig` keeps the rig for tests and tools; C `snapeye_studio_set_test_rig` for UI tests). The samples are only in a set-up whose owner chose them: `project_samples {on}` records the choice, saved files carry `"samples": "chosen"`, and removing them takes out exactly the sample items in the engine. **Existing installs:** a saved session or project that holds samples nobody chose is cleaned once as it opens. Only items with the pack's own ids go (a person's clip `demo-reel.mp4` or title "Demo night" is never a sample), and only when they are as the pack made them; a sample that was renamed, had its words changed, was given a real input or is shown by one of the person's own scenes is kept, and so is everything the person added (a channel they named "Host mic" themselves stays; the old colour rig's "Host mic" and "Room mic" go only while at unity gain, centred and unmuted). What the file was is kept first as a project of its own in the projects list ("Last session (with samples)", "<name> (with samples)"), which opens with its samples and mixer settings, and then the file is rewritten clean, so a later Save loses nothing more. "Start a blank studio" takes out samples by the same rules (a renamed, bound or used sample stays); "Remove the samples" takes every one. Choosing the samples where some are still in records the choice and adds what is missing (iPhone, iPad, Mac and the Windows and Linux page), and a Scene 1 holding a layout of the person's own stays when the samples load. **Mixer:** with no channels it says "No sound inputs yet." and offers "Add a microphone or input"; choosing an input adds its channel at once under the input's own name ("USB Interface, input 3" for one input of several, "… 2" for a second channel from the same input), with no name to type, and the channel's id is made in plain Latin letters within the engine's 32 characters, so inputs named in any language ("Micrófono del iPhone", "iPhoneのマイク", "Eingänge 1 und 2") are taken; renaming stays on the channel (Apple, and the Windows and Linux Studio page). Tests: `studio-core` samples tests (including a person's demo-named things), host tests of the blank start, a named project and Scene 1, iOS and Mac unit tests of the clean-up, a new iPhone and iPad UI test file, kit tests of the name, of ids from localised and long input names and of the pack's ids, and web blocks `mixer-empty` and `projects`. The store captures now ask for the samples by name (`-SNAPEYE_DEMO_STUDIO`, `SNAPEYE_DEMO_STUDIO=1`).
- iPhone Studio: a panel no longer covers the whole Studio. Every rail panel is now the floating panel of the iPad and the Mac: upright it rests under the program picture and is as tall as what it holds (Slides is a short panel of thumbnails and one row of controls), a long panel can be made taller by its grabber, the rail closes and swaps it, and the picture, Record, Go Live and the rail stay in view. On its side the phone has its own layout: the picture at the top left as large as the height allows, a two-column icon rail that fits whole with a "Go to" menu, Record and Go Live whole and apart, the scene strip whole with Preview first at its start, the panel beside the picture, and no tab bar over the Studio (spec in `design/STUDIO-PHONE-PANELS.md`). On a phone on its side the app's Studio/Slides row is no longer drawn over the Studio (the tab bar was already hidden there): the Studio menu at the top of the rail ("Go to") now carries Slides and About and support as well as Camera, Remote and Capture, so no control is shown twice; the row stays on the Slides pane and upright. This is the one change `design/STUDIO-PHONE-PANELS.md` asked of the camera screen's navigation, which needed nothing else (its strip exists only on the Camera screen, drawn above the tab view).
- Studio plan, Mac outputs (owner decision: "those should all be paid"): the Mac's virtual camera, virtual microphone, program monitor window and the Audience or Presenter picture on another display are part of the Studio plan, like Go Live. Each asks the engine's one gate before it starts (new `monitor_on` press in `entitlement::gate`, `StudioState::refuse_start`, and `snapeye_studio_refusal` in the C interface; `snapeye_studio_vcam_start` and `snapeye_studio_mic_start` return -2 when refused). Without the plan the controls stay, carry the Go Live lock and "Part of the Studio plan.", and turning one on opens the paywall (a display chosen in the capture window brings the Studio window up for it). Turning off, moving the microphone to another device, sending the monitor to another display and switching a display that is on between Audience and Presenter never ask, so a plan that lapses cuts nothing that is running, as for recordings and streams. Same rule on iPhone and iPad: Present with an AirPlay or HDMI screen connected asks the plan (on the device's own screen it stays free). The web Studio already gated its virtual camera, microphone and screen outputs; its test engine now knows `monitor_on`. The paid sentence reads "Recording, going live and sending the picture to other apps or screens are the paid parts of Studio" in nine languages; README and the App Review notes name these outputs. The same gate now covers the monitor's sound output: choosing any output other than the system default (the Headphone output picker; a virtual cable there is a microphone by another door) is refused without the plan, with the Go Live lock beside the picker and the paywall on a pick, in the engine (`set_option` `monitor_output`, `entitlement::gate`, also through `snapeye_studio_refusal`) so the phone remote and the web Studio are covered too; going back to the default is never refused. The Mac capture window's display list now carries the lock when the plan was missing at the last proof (read from the stored grant, which both Mac builds write; nothing starts the store, the licence or the Studio for it), with "Part of the Studio plan." under it as before; with no record yet it shows only that line. Tests: engine, C interface, SnapEyeKit, Mac unit and UI (`-SNAPEYE_STUDIO_PLAN free`), iOS unit.
- Studio help (iPhone, iPad, Mac, Windows, Linux): Help is now the full Studio guide instead of four paragraphs, in nine languages, bundled with the app (nothing fetched). A contents page (Start here, every topic with why it is useful before its numbered steps, eleven worked examples such as an interview, a product demo, a class, a town-hall meeting and a whole show from one phone, the words Studio uses, and what to do when something is wrong), a search over every title and line (a topic whose title holds the word comes before a glossary entry of it), and a "?" in every panel's header that opens that panel's topic; Help in the top bar and Settings › How Studio works go back to the page you were on. Paid things say "Needs a Studio plan" where they are described and the app's optional-support note stands beside every mention of the plan; no prices. Control names are drawn in the words the app itself uses (`[[Take]]` in the sources). The sources are `design/help/studio-guide.<lang>.json`, checked by `scripts/help_check.py` and built into the bundles by `scripts/help_build.py` (`--check` fails when they are stale; rules and the loading plan in `design/STUDIO-HELP.md`). New files only, apart from the call sites that open help.
- Studio Rundown, every platform (iPhone, iPad, Mac through SnapEyeKit; web Studio for Windows and Linux; spec in `design/STUDIO-RUNDOWN.md`): the panel explains itself. The show is planned as **steps**; an empty panel says why (“Set up the scene, titles and clips for each part of your show once. Then run the whole show with one button, Next.”), offers one ready button, “Add the first step” (it saves what is on air now), and shows three examples (Interview, Product demo, Class) as quiet buttons right under it (their named steps start empty, added as one edit, and one Undo takes them away). Every row says in words what its step does (scene, layout, titles shown and the others hidden, clip, brand mark, the time; a step named like its scene says “Puts this scene on air” instead of the name twice) and carries “Now” (red only while its scene is on air) or “Next” (green); an empty step reads “Empty. Nothing happens yet.” in the quiet colour, and the one line under Next (“This step is empty. Choose what it shows.”) is the one place that offers to fill it, one test for “empty” everywhere. The one primary is “Next: <step>”, quiet while the step it runs is empty; “Previous” is drawn only when it can do something; a row tap makes it next and never puts it on air; the end has “Back to the start” and no primary. Edit opens a step’s editor in place (the choices wrap, nothing is cut off at the edge; “Go on by itself” says what off means) and the bar’s button reads “Finish editing” while the open step closes with “Close” (one word, one meaning); removing always asks first and Undo takes an edit back. Follow speech is one closed row until the words of the slides are loaded; its set-up has one box that says what to paste (no choice of kinds of words, the words stay when the panel is closed). A phone that is a remote leaves a step that sends a command to the computer. Engine: `cue_arm`, `cue_add_many`, a `rundown_run` state item, undo for layout, clip and brand-mark edits that keeps the place in the show, and a time set on the step that is on counts from then.
- Studio (iPhone, iPad, Mac): opening the Studio no longer waits for the system on the main thread. At every start the app asked the system whether its speech recogniser can work on this device, and that question waits for a system service to start: about a second each time, and three to four minutes on a CI simulator that was slow to start the service, during which the Studio drew nothing and answered no tap (seen as a UI test timing out on "evaluating UI query"). The question is now asked on a background queue and the answer arrives when it is there; the recogniser itself is no longer made when the Studio is built. The other questions asked at start moved off the main thread the same way: which cameras exist, which sound inputs and outputs exist, and on the Mac the output list for the virtual microphone (which could hold the window for up to 4 s) and the camera permission. The Studio shows its picture and controls at once and the device lists fill in when they are found. New shared helper `OffMain` (SnapEyeKit) with tests; `OnDeviceSpeech.availability()` is now asynchronous and tested against a system that answers late. A UI test launches the app cold several times (`testTheStudioIsUsableSoonAfterEveryColdLaunch`; `SNAPEYE_COLD_OPENS` sets the count, 3 without it) and fails if the Studio takes more than 45 s from the tap on its tab to a usable picture and rail (the test runner's own waiting is 8 to 22 s of that on a CI simulator), if the app's main thread has not taken the Studio's first picture turn within 10 s of the Studio being built (by the app's own diary), or if any of these questions was asked on the main thread. Measured in CI over 36 cold launches on an iPhone simulator: before, the speech question held the main thread for 0.6 to 42 s (over 10 s in 4 launches) and 3 opens took 22 to 50 s; after, no question ran on the main thread and the slowest open took 13.4 s, including 3 launches in which the speech service had still not answered when the app was closed. In UI-test mode the app diary brackets each of these questions (`start step ...: entered / left after N ms`, with the thread), the main-thread watchdog names the step that is open when the main thread goes silent and writes the main thread's call stack (read from the watchdog's thread), and a failed UI-test step keeps the whole diary in its uploaded artifact.
- iPhone and iPad Studio: a "…" menu (a title's, a scene's, a destination's, a saved preset's) now belongs to a system button that keeps its menu while the list around it is redrawn. As a SwiftUI menu it never came to rest while it was open over a view that redraws (worst inside a phone's panel sheet, which follows the live picture): the app was never idle and the menu's items had no place to be pressed for VoiceOver, Switch Control and UI tests, though they were on screen. The Mac keeps the system's own menu. The menu's items are plain data now (`StudioMenuItem`), so nothing has to say by hand when a menu changed. Test fix (iOS UI): the delete test presses a menu item only once it is there and in reach, and fails if the app does not come to rest with a menu open (it had passed twice in three and four minutes with this fault).
- Studio polish pass, every platform (spec in `design/STUDIO-POLISH.md`). **Titles:** one "In this show" list holds every title and overlay (banners, tickers, countdowns, pictures and designed titles), and each row has a labelled Edit button, Show/Hide and a "…" menu. Edit opens one editor for every kind (Text, Look, Position, Timing, Layers) with a preview drawn by the engine itself over the Studio picture, marked "Preview: not on air"; nothing reaches viewers until Show, and an item already on air is never drawn twice. The engine's `design_preview` now draws any overlay kind, not only designed titles. **Clearer controls:** the top-left scene dropdown (it read "Host" in the sample) and the Stream / Record / Stream + Record selector are gone: the strip is the one scene picker, and Record and Go Live are always both shown; "Preview Mode" is a "Preview first" switch with help, and Cut and Take only show with it; "Show" / "Hide" is the one wording for titles, overlays and the brand mark; destinations have an "Include in Go Live" switch. **Quieter buttons, one design language:** Studio is always dark with one teal accent on Apple, Windows and Linux; one button hierarchy (Go Live is the only glowing button, at most one primary per panel, quiet icon buttons, deletes ask first), shared radii, spacing and glass, hints no longer drawn as errors. On iPhone, help and the plan sheet open over a panel. Web: "End stream" pressed while a destination is still starting now stops instead of starting. Strings in nine languages on both sides. The paid gate is unchanged.
- Studio: an open side panel now floats over the right of the picture instead of narrowing it (Apple and web; decision in `design/STUDIO-POLISH.md` 7.6). The picture keeps its size and place; the scene strip, the Take row and the Next picture sit beside the panel; Record and Go Live stay in reach; a narrow window keeps its sheet. **Neutral wording on the web (7.7):** other companies' product and maker names leave the strings people see (wireless display and cast devices, camera makers, virtual cable and operating system sentences, slide apps, the star row); engine sentences that still carry such names are reworded on their way to the page. The named streaming services stay in the "Add a destination" picker, with their server address, region choice and "where to find your key" line in nine languages (kept pending the owner; the Apple app shows the same list). The network video output is worded as on the Apple app: the switch reads "Send the picture to other apps on this network" and the output is labelled "Network video"; the protocol's name remains only where a message says which runtime to install.
- Studio engine: a picture overlay can be added before its picture is chosen. `overlay_add` with the picture preset and no file used to be refused ("an image overlay needs a picture"), so the "Picture" entry of "Add a title or overlay" could not be used against the real engine (the editor is where the file is chosen). It now waits without a picture, draws nothing, and `overlay_show` and the preview answer "choose a picture first" until it has one. Test in `crates/studio-host/tests/design_preview.rs`.
- Studio page: the picture leaves the right room for what sits under it (the scene strip is 122 px with its frame, the next-cue button 40, the Take row 54), so the stage no longer scrolls by 8 to 18 px, and beside an open panel the next-cue button has room for its second line. In a side panel the clean-up rows are one column (their four columns were wider than the panel).
- Windows cameras in Studio: a picture could be handed on twice. The camera thread stores a picture and then counts it; a poll between the two took the new picture under the old count, and the next poll took it again. The camera source now never repeats a picture it has delivered. Seen in CI as `the_test_camera_delivers_pictures_on_the_show_clock` (two pictures with the same time).
- Browser guest page: two device choices made close together (camera, then microphone) started two switches at once, and whichever finished last decided what the page ended on. The page now makes one switch at a time and the newest choice of both pickers wins. The web test covers both ways: one choice at a time, waiting for the self-view to show each new stream, and two choices with no wait between them; a failure reports the state of the video element and the tracks.
- Test fix (studio-ui): a block of checks that crashes no longer ends the whole run; it is reported as a failure naming the check before it, and the blocks after it still run. The preset and layout delete checks now wait for the confirm dialog's answer to reach the page, the slide countdown check moves the clock only once the engine has the countdown, and the rundown's cue layout is set in the rundown's edit mode, where the polish pass put it. No product change.
- CI: a manual `IAP review shots` workflow boots an iPhone 17 Pro Max simulator on the runner and captures the paywall over the sample Studio, one picture per plan (the yearly plan alone shows the 7-day trial), as a short-lived artifact for App Store Connect in-app product review. New launch flag `-SNAPEYE_STORE_PRODUCTS` keeps a fixed test plan but still loads the store configuration's products.
- Test fix (studio-ui): the autopilot 'Hold here' step pressed a button up to six times and then read its label with a 30 s wait, so a slow runner that had not redrawn the page yet crashed the whole run. It now presses on the clock for up to 30 s and, if the hold never shows, fails with a message that names the engine's hold and the button text. No product change.
- Test fix (Windows CI): the `source_orient` host test waited a fixed 5 s for the turned, cropped program picture, which a loaded runner with a software graphics adapter did not always meet. It now waits up to 60 s on the clock and, if the picture never matches, reports the colours it last saw. No product change.
- Store copy and docs: the 'free, no in-app purchases' wording is replaced everywhere it is plain text. README, the download page and the site FAQ now say that capture and trying Studio are free, that recording from Studio and going live need an optional SnapEye Studio plan in the official builds, how the plan is bought on each platform, that the code stays open under the AGPL-3.0-or-later and may be built from source, and the optional-support note; the privacy lines now say that only buying, restoring or refreshing a plan on Windows, Linux or the direct-download Mac contacts the licence service. No code changes.
- Studio engine C header: `studio_host.h` now includes `stdint.h` (the entitlement function added `int32_t`, which made the StudioHostC Swift module fail to build for the iOS and Mac apps).
- Direct (download) Mac Studio: the paid plan is wired to the licensing service. The same `snapeye-licence` crate reaches the app through a small C interface (`snapeye_licence_*`, macOS slice only), and `DirectStudioPlan` conforms to the shared `StudioPlanProviding`, so the paywall is the App Store build's own: plans and prices come from the service, the 7-day trial shows on yearly only, Subscribe opens Stripe Checkout in the browser and claims the licence when payment lands, Restore uses a licence key copied to the clipboard (or re-checks what is stored), Manage opens the site. The engine is told at every launch, with no plan too, and on every change. A licence that never expires (`exp` 0, the lifetime plan) is active for good, offline and without a refresh, until a signed revocation says otherwise.
- Windows and Linux Studio: the paid plan is wired to the licensing service. A new crate, `snapeye-licence`, verifies the signed licence (`SNP1.<claims>.<signature>`) offline against the Ed25519 keys pinned in `endpoints.json` (a copy of `Licensing/clients/endpoints.json`; the shared test vectors run too), refreshes it in the background, fetches the signed revocation list, and turns it into the one grant the engine takes. The app tells the engine at launch, with no plan too, and on every change; a licence for another app, without Studio, forged or revoked gives no plan, and one past its offline grace gives "expired" (Renew), never a deletion. Subscribe opens Stripe Checkout (HTTPS, Stripe's own pages only) in the browser and claims the licence when payment lands; Restore takes a licence key, a sign-in code or a Checkout session; the paywall lists the plans with the service's own prices and shows the 7-day trial on the yearly plan only. Plain capture and the free preview never call the service (no licence and no purchase waiting means no call). A phone or browser remote can only be refused. `SNAPEYE_TEST_PLAN` stands in for a licence in scripted tests.

- iPhone, iPad and Mac App Store Studio: the paid plan (design/studio-paid.md). StoreKit 2 (`StudioPlanStore`) turns `Transaction.currentEntitlements` (standalone monthly, yearly with its 7-day free trial, lifetime, and the Miller Suite and Ultimate subscriptions) into one grant, listens to `Transaction.updates`, and hands it to the engine with `snapeye_studio_set_entitlement` at every launch (with `null` when there is no plan, so the gate is on) and on every purchase, restore, renewal, lapse or refund; the last proven grant is applied first so a launch needs no network. Record and Go live carry a lock, a "Free preview" mark opens the plan sheet, and a `paid_feature` refusal opens a native paywall with the store's own prices, Subscribe or Renew, Restore purchases, Manage subscription, the optional-support line (nine languages) and "Keep trying everything else". Nothing already made is touched when a plan lapses, and the engine never cuts a recording in progress. A StoreKit configuration (`apple/SnapEye.storekit`) backs the schemes for tests; the direct-download Mac build starts no store (its plan comes from the licence).
- Studio page: the paid plan (design/studio-paid.md). A "Free preview" mark; Record, Go live, the stream, NDI, virtual camera and microphone and slide-output controls are drawn with a lock and stay pressable; a press the engine refuses with `paid_feature` opens a paywall (the refusal sentence, the optional-support line, Subscribe or Renew, Restore purchases, Keep trying everything else) instead of an error banner; Settings > Plan shows the plan, its source and end date. Subscribe, Restore and Manage call `window.snapeyePlan` (a stub until each platform wires its store or licence); nothing already made is ever hidden or removed. Nine languages.

- Studio: the record/pause/go-live buttons and the notice banner are now built with DOM calls and text content instead of HTML strings (closes two code-scanning XSS-through-DOM alerts; the screen looks and behaves the same). The i18n guard test's local file server also refuses paths outside the UI folder.
- Studio (engine): starting a recording and going live (streaming, SRT, NDI, the virtual camera and microphone, slides sent to another screen) are decided in one place, `crates/studio-host/src/entitlement.rs`; everything else in Studio stays playable. The app tells the engine what the platform proved (`set_entitlement`, C `snapeye_studio_set_entitlement`, one generic grant that standalone, lifetime, Miller Suite and Ultimate all produce); without it those presses answer `code: paid_feature` with one sentence for every platform, stopping is never refused, nothing already made is touched, and no request on the wire can grant a plan. The state carries an `entitlement` item for drawing locks. The design, product ids, gated press list and per-platform proof are in `design/studio-paid.md`; the gate stays off until an app calls `set_entitlement` (even with none), so builds behave as before until each platform is wired.

- iPhone and iPad Studio: title Parts, Mirror, and project Rename/Delete are plain buttons (system pop-up menus could not be reached by UI tests or assistive tools); every UI test now has a 15-minute cap so a stuck test can never hang CI.

- Mac and iPad Studio: each side panel opens at its own top; switching from a scrolled panel no longer leaves the next one scrolled out of sight.

- Mac and iPad Studio: a side panel (Scenes, Titles, Audio and the others) is now as tall as the window and scrolls from its top. Before, a tall panel could be centred and cut off at both ends, so its first buttons (Clear samples, Layouts) were out of reach in a small window.
- Studio: a jump in a clip no longer waits behind a decoder that is stuck reading the end of the file when there is no second decoder to take over: after half a second the stuck read is cut short and the seek is made (sound and picture). This was the occasional silent jump seen on Linux runners; reproduced 2 times in 80 under load, with the decoder state at the failure (seek waiting, both threads busy) matching, and fixed with a test for each of sound and picture.

- iPhone and iPad Studio: a Slides button in the Studio rail shows the slide on screen and the next one with Back, Next, Black and Stop, so the broadcast stays in view. With no second screen nothing covers this one.

- iPhone, iPad and Mac Studio: title presets show a live picture of the design on their cards; a title's parts are added from the engine's own list (text, box, rounded box, circle, line, picture) and a shape part can be a box, circle, oval or line.

- iPhone, iPad and Mac Studio: an Overlays card in the Titles panel for banners, news tickers, countdowns, pictures and handles: name, text, ticker items, speed and direction, countdown time with Start, Pause, Reset and Restart, colours, text size, position and size, show or take off air, and delete after a question.

- iPhone, iPad and Mac Studio: a Picture card in the Scenes panel turns (quarter turns or any angle), mirrors and crops each video source, with a preview and Reset.

- Security: serde_json moves to 1.0.157 (RUSTSEC-2026-0650/0649/0659) and serde to 1.0.230; the browser output server's query decoder no longer panics on multi-byte text. See `SECURITY-AUDIT.md`.
- iPhone, iPad and Mac Studio: a first-run welcome (sample studio or blank, with a How Studio works help for red, green and cues); saved projects in the Scenes panel (save, open, rename, delete, what opens at launch, new blank project); delete a scene (long-press a tile or the Scenes panel) or a title or overlay, each after a question. iOS no longer forces a blank start.

- Release: the macOS DMG build fails when the Finder window styling fails (it used to warn and ship a plain window), and the DMG check fails if the background image or the saved Finder layout is missing. `SNAPEYE_ALLOW_UNSTYLED_DMG=1` builds without a GUI session on purpose.
- Android: a first-run welcome explains the app in plain words (each tab in a sentence, that nothing goes to us, and that what is saved can be removed), shown once and kept under About as How SnapEye works, in nine languages.

- Android: every screen recording can be deleted straight from the Capture list, with a confirmation, without opening it.

- Android: a real choice of microphone (the phone's own, a wired or USB headset, Bluetooth) for the phone camera and for screen recordings, remembered, and a level meter that follows the real samples on the live camera and while recording. An emulator has no real microphone to prove it with; the list, the remembered choice and the meter's arithmetic are tested.

- Android phone camera: the picture is stood upright from how the phone is really held (its sensor), not from what the screen does, so a phone held sideways with auto-rotate off, or a screen kept in portrait, no longer sends a sideways picture to the Mac or computer (which applies the turn it receives). A real lens needs a real phone to prove; the turn arithmetic is tested.

- iOS: Studio starts fresh at every launch again. The engine now reopens the last saved session, which left the sample studio empty (no pictures) on the second launch; the sample loader also takes a restored session without adding anything twice, and UI tests use their own folder.

- iPhone and iPad Studio: the camera's turn is handed to the engine (as on the Mac), so the person's own rotate and crop sit on top of it; the monitor bus plays on headphones, a USB or Bluetooth output or AirPlay (never on the built-in speaker, where the microphone would hear it), and the mixer captures the input device a channel is bound to. Headphones, USB interfaces and real cameras need a real device to prove.
- Studio overlays: banners, lower thirds, tickers, countdowns and the social and comment cards take their own text colour, box colour and text size (`overlay_edit` `text_color`, `bg_color` as `#rrggbb`, `text_scale` 0.5 to 2; null puts the preset's look back), saved with the project and drawn on every output. A bigger text size makes a taller ticker strip.

### Added
- Mac Studio: every video input (built-in, USB, capture cards, virtual cameras, Continuity Camera) is a camera source by its own name, upright from the system's own orientation, remembered between launches. The iPhone app on a Mac lists them the same way (no Front/Back), has no overlap between the Studio/Slides switch and the tab bar, says "This Mac as a camera", and hides the Capture tab.
- Mac Studio sound: every device a mixer channel is bound to is captured (not only one), and the monitor plays on an output chosen in the Studio (headphones, a USB interface), falling back to the system default.
- Mac displays: any number of displays can show the audience picture at once; the Studio's Mac outputs card lists the displays and has a Program monitor window that can go full screen on a chosen display. `design/STUDIO-AIRPLAY.md` says plainly what is and is not known about several AirPlay outputs. `design/STUDIO-HUB.md` is the design and size for the Mac as a camera hub (not built).
- A phone camera's picture that arrives on its side is stood up on the Mac from WebRTC's rotation.
- **Studio projects.** Save the whole studio (scenes, sources, titles, overlays, cues, brand mark, audio channels) under a name, open it again, start a blank one, and choose which project opens when Studio starts (the one you had open last by default). New Settings > Projects panel; the first launch offers "Load the sample project" or "Start a blank studio". Engine presses `project_save`, `project_open`, `project_new`, `project_delete`, `project_launch`, `project_first_run` and the `projects` state item. Not saved: what is on air, live camera and microphone bindings of another computer, recordings and keys.
- Studio: any source (camera, capture card, phone, clip, screen) can be turned by any angle, mirrored and cropped, and it follows the source into every scene and layout (`source_orient` press, `source_orient` state items, saved in the project). The picture is turned about its tile and scaled evenly to cover it (or to show all of it for screens), so nothing is stretched and no edge shows the background; the crop is of the source's own picture, before turning. Tested on the GPU with a four-colour frame at 90, 180, 270 and six other angles, with crop, mirror, other tile shapes and a whole-picture source.

- Studio overlays: a countdown can be started, paused, reset and restarted (and waits for Start when it goes up), shows words of your choosing at zero, and keeps that clock in recordings re-rendered later; a news ticker scrolls left or right.

- Studio cameras on the Mac: a phone's picture that arrives on its side is stood up by the engine (`snapeye_studio_source_frame_bgra_rotated` takes the rotation the sender reports), tested with a sideways frame.

- iPhone and iPad Studio: a phone camera now sends an upright picture however the phone is held (a portrait phone no longer sends it sideways), and a USB camera or capture card plugged into an iPad is listed as a camera next to the built-in ones. Not provable in CI (the simulator has no camera): checked on a real device before release.
- Studio titles: shape layers can be a circle, an oval or a line as well as a box; six more entrance and exit animations (rise, drop, zoom out, pop, open sideways, open up and down); eight more designed looks (avatar, ribbon and tag lower thirds, breaking banner, chapter marker, stat badge, round bug, spotlight title); and the list of layer kinds a person can add, each ready to send.

- Release pipeline: the Google Play step names the closed track by its name (the number from the Play Console address is not accepted by the API) and checks it before uploading, the TestFlight step leaves an internal group that already receives every build alone, a version Apple returned is resubmitted through its returned submission, and `store-finish.yml` finishes the store steps of a published release without moving its tag.

- Windows: opening Studio (or settings, a picture or a recording) by starting SnapEye again while it is running no longer sometimes gives a blank white window.
- Windows replay buffer: a saved replay could be missing about two seconds from the middle when the save landed just after the buffer started a new piece. Fixed.

- Studio: jumping to another point in a clip no longer waits for a decoder that is stuck, so the sound and picture come back within about half a second.

- Studio: a looping video no longer goes silent or freezes after it wraps when one of its decoders is slow or stuck, and a hung GStreamer decoder is restarted (macOS and Linux engine; the wrap fix applies everywhere).
- Android app: the phone remote is encrypted and paired per phone. It accepts only the key of the computer whose code you scanned, the person at the computer allows each phone, and the app no longer permits any unencrypted traffic. Old pairing links stop working.

- Guest page: the answer goes back to the host by hand only; the page no longer posts it to a signalling mailbox, which the computer no longer has.

- Slides in a web browser now open on this computer only (plain HTTP to a TV on the network could not be made safe). Casting and NDI still reach other screens.

- Phone remote, secured: encrypted (TLS 1.3) with the computer's own key, which the phone checks; each phone is paired with a one-time code and a press of Allow on the computer, listed there, and removable on its own. It needs the SnapEye app on the phone; there is no browser remote.

- The remote is in the iPhone, iPad and Android apps only: the browser client's remote engine, its tests and CI job are removed, and the site, README and store text say so (nine languages). A web page can't pin the computer's key.

- Studio: the message about a missing video reader fits the computer it appears on. Linux names the packages, Windows names the Media Feature Pack and video extensions, and a Mac is no longer told to install Debian or Fedora packages.

- Phone remote security: on every platform a paired phone can now only run the show. It cannot reach files, add sources or devices, load plug-ins, change stream destinations or key maps, or invite people. Before, on Windows and Linux a paired phone could ask Studio for anything the computer could.

- Studio: a scene built from a layout no longer shows as black in preview (also in a second-screen monitor, and in the virtual camera when it sends the preview or one scene).

- Android app: the Remote shows the computer's program and preview pictures and a thumbnail on every scene, groups the rundown (current and next cue) and recording (with its time), and keeps the rest behind More. The Remote, player and About are in SnapEye's dark studio look, as on iPhone; the other tabs follow the system. The camera says when it is sending.
- Guest page: the camera and microphone pickers list the devices again (they had been left empty since the page was localised).

- Privacy wording in the browser client and the captions help says exactly what happens: nothing is sent to us, and picture and sound go only to a computer you choose to join (nine languages).

- Studio: a phone asking for small program pictures no longer shrinks the picture on the computer or iPad itself. Remotes can ask for JPEG thumbnails and read the recording time.

- Windows trim window: mark any number of moments (M; shown on the timeline, removable), save them all as full-size PNG stills next to the recording, numbered in order (Shift+S or the button), save just the frame on screen (S), and open a saved still in markup. `snapeye trim FILE --still SECONDS` does the same from the command line. A clip under 0.25 s is refused with a message instead of being saved silently, and the keys no longer depend on the video element catching up. Not on Linux yet (trimming itself is Windows only).

- Studio on Linux: importing a video on a computer without GStreamer or without a decoder for it now says what to install (error code `media_support_missing`). Before, the first said the file wasn't a video, and the second imported a clip that played nothing. The Fedora package recommends the H.264 decoder.

- Linux: every package recommends a Chinese, Japanese and Korean font (the Flatpak has none of its own and uses the computer's); fonts are found wherever the distribution keeps them; the title designer says so when no font can draw those letters.

- Android app: a Quick Settings tile starts or stops a screen recording, and the Remote tab uses two columns on tablets and phones held sideways.

- Studio: a picture is no longer stretched to the shape of its tile or layer. Cameras, phones, clips and images fill it with the overflow trimmed evenly from the centre (a two-up showed people squeezed to half their width); screens, windows and cards are shown whole.
- Studio: the scene strip's small picture of a layered scene (two-up, picture in picture, screen and camera) shows every tile, not only the first source.

- Opening a show or applying a preset no longer goes on air. It selects the show's destinations for the next Go Live, starts nothing and leaves a running stream alone; the destinations screens say when the choice is narrower than everything or waits for the next Go Live, and offer "Use all of them" (nine languages). Before, opening a show with destinations started streaming to them and stopped any other stream.

- Android app: the Remote tab is a control surface for the computer's Studio (on air and preview marks, a strip of scenes, a mixer with moving meters, mute and faders, titles with show and hide), reads the computer only while it is in front, and can be tried with no computer against a clearly marked sample studio. The Camera tab can be tried on the phone alone, with nothing sent.
- Android app: Capture has one main action (record the screen). A recording opens in a player when it ends: keep a trimmed copy, mark several moments and save or share them as full-size pictures, delete; past recordings are listed.
- Android app: the whole interface, notifications and error messages are in the nine languages (before, only the support rows were).
- Windows and Linux app, the Studio page (also served to phones and tablets) and the browser client are localised in the nine languages (en, de, es, fr, it, ja, ko, pt-BR, zh-Hans), language from the system or browser with English as the fallback. A DOM translator (`ui/studio/i18n/i18n.js`) reads one JSON table per language keyed by the English text, so engine-supplied labels and errors come out localised too; a person's own names (scenes, sources, titles, destinations) are never translated. The tray menu, dialogs and window titles use the same tables (`snapeye-app/src/i18n.rs`). `npm run i18n` fails on a missing language, a changed placeholder, or English text without a table entry; `scripts/i18n.py merge|check` builds and checks the tables from `i18n/fragments/`. Every new string needs its nine translations.
- iPhone, iPad and Mac apps: the whole interface and the permission prompts are localised in the nine languages (en, de, es, fr, it, ja, ko, pt-BR, zh-Hans). One shared catalog (`apple/Localization/Localizable.xcstrings`) plus `InfoPlist.xcstrings` per app; text built at run time goes through `tr()`/`trf()`. `LocalizationTests` fails when any key lacks a language, and `apple/scripts/l10n.py report` lists untranslated and stale keys. Every new string needs its nine translations (fragments in `apple/Localization/fragments/`, then `l10n.py merge`).
- Studio layouts: pressing a layout on a scene with no slots filled no longer fails with "has no slots filled in". The press can carry `slots` (the sources for its positions, applied together with the layout); without them the scene's own sources and then the project's others fill the positions in a stated order. A refusal now carries a stable `code` for the UIs to translate.
- Studio recording: a file writer that fails ends the recording at once (the files that can be finished are finished, the reason is in the manifest and the note) instead of leaving the page on "recording".
- Studio cameras (iPhone, iPad, Mac): a camera switch that is on can always be turned off. Reported: "Once a camera is added the toggle can't be turned off, not even after deleting the camera scene." Switching off used to ask the engine to remove the camera's source first and stopped the camera only if no message was showing afterwards, so a refusal (the scene is on air, in preview, or a layout shows it), a message left over from anything else, or a source already gone (deleting a camera's scene removes its source, so the request itself was refused) left the capture running with the switch stuck on. Now the camera stops first whatever the engine answers; the engine is asked to remove the source only when it has one, and what is left is read from the engine's state, not from a message. A source that stays is told in words (its scene is on air, in preview, or another scene or layout still shows it, and how to remove it), in nine languages, and switching the camera on again uses it instead of being refused as a duplicate. The switches follow the engine: a camera whose source is gone (its scene was deleted) is stopped and reads off, and on iPhone and iPad a camera the rig gave up on (it could not be started, or stopped and did not come back) reads off with its reason. The Mac had the same fault and gets the same fix. Shared logic in SnapEyeKit `CameraSwitch`. Tests: SnapEyeKit `CameraSwitchTests`, iOS `StudioCamerasTests` (real engine), UI tests `testACameraWhoseSceneIsInPreviewStillSwitchesOff` and `testDeletingACamerasSceneSwitchesItOff`, macOS `MacCamerasTests`.

## [1.0.0] - 2026-12-06

- Streaming addresses that are themselves the credential (a WHIP address with a token in its path, an SRT address with a stream id or passphrase, any address with a user name or a query) are kept whole in the credential store like a stream key; the state, the destinations file and messages show only `scheme://host/…`. Saved destinations from before are moved once when read. Tests: WHIP and SRT, the redacted state and file, migration, relaunch; an iOS simulator test saves a key and reads it back from the Keychain after a relaunch.
- Stream keys on iPhone and iPad: they are now kept in the iOS Keychain (this device only, readable after first unlock, not synced, not in backups). Before this the iOS and iPadOS builds had no credential store at all, so a key could not be saved there. Where a computer has no credential store SnapEye can use (a Linux desktop without `secret-tool`) the key is kept in memory until SnapEye closes and the form says so (`stream.keyStorage`). The key fields no longer say "Windows credential store" on other systems. Tests: a saved key is never in the state or the destinations file and survives a relaunch; the Mac keychain round trip.
- Studio streaming: for services whose address the person must copy, the form says plainly where both the Stream URL and the key are shown on that service (nine languages); a full address that already ends in the key (`rtmps://host/app/KEY`) can be pasted and is split. A build that may not load the NDI runtime (the sandboxed Mac App Store build) can switch NDI off in the engine (`snapeye_studio_set_ndi_allowed(0)`), so it reports NDI as not available like a phone does.
- Studio streaming presets: adding a destination starts by choosing a service (YouTube Live, Twitch, Facebook Live, LinkedIn Live, Kick, Vimeo, Restream, Cloudflare Stream, Mux) or Custom RTMP, SRT or WHIP. A service fills the name, protocol, recommended size, frame rate and bitrates, says in the person's language (nine) where to find the key, and fills the server address (with a region choice for Mux) where its documentation gives one fixed address; otherwise the person pastes the address with the key. One table in the engine (`studio_io::presets`) feeds the web UI and the Swift apps, and each entry records the pages its facts came from and the day they were read. X, Instagram, TikTok, Dailymotion and Rumble are left out until a readable official page gives their settings or address; they work as Custom. Tests: every preset parses and makes a valid destination, every text is in nine languages, every service names its sources.
- NDI on phones and tablets: the engine now reports NDI as "not available on this platform" (iOS, iPadOS, tvOS, visionOS, watchOS, Android: an app cannot load the runtime), distinct from "not installed" on a computer. Where it is not available no UI mentions NDI at all: no toggle, no install hint, no brand-mark output choice, no slides NDI output. The site and README say NDI is for computers.

- Studio media: the `gst-launch-1.0` clip and source decoders no longer outlive SnapEye. Each live decoder is recorded and killed by an exit hook when the process exits, and on Linux it also dies with its parent. (A decoder left behind after a hard kill on macOS still ends only when its pipe closes.)

- Release day runbook (`design/RELEASE-RUNBOOK.md`) and per-store release notes (`design/store-notes/`, tested); Play's beta notes now come from the Play text, not the first 500 characters of the changelog.

- Studio: the pause card in the model (`pause_card_set`: message, logo, countdown; `Studio::pause_card()`), `pause` makes a pause-card scene when nothing is set, `builtin_scene_add` for the pause-card and audio-only scenes (`SourceKind::Generated`). Pending wave.
- Studio: per-output formats (`output_format_set`, `output_format_clear`; vertical, square, portrait or a size, cut by centre, a rectangle or following a source or the top layer; saved in the project and presets) and thumbnail requests for the source strip (`thumbnails_watch`, versions in the state). Pending wave.
- Studio media: clip decoder health. `Studio::set_clip_health` / press `clip_health`: a clip waits in `preparing` until its decoder is ready (no wall-speed play with a frozen picture), a failed clip goes to `error` with the reason and falls back per its `on_end`. Pending wave.
- Studio: the overlay library (lower thirds, banners, tickers, countdowns, social handles, images, comments; presets, animations, holds, per-output, cue action, recorded in the edit list), guests (waiting, ready, live, muted; green-room preview; host cues for the transport) and a comments feed (pin, hide, ban, show on screen). Pending wave.
- Studio: shows and scheduling (`show_*`, calendar file), presets (`preset_*`), pause (`pause`, `pause_set`; a paused recording skips the pause), pre-flight checks (`preflight_inputs` and a `preflight` state item), neutral words in engine tests and docs with a lint test. Pending wave.
- Studio: rundown authoring through presses: `cue_add`, `cue_remove`, `cue_move`, `cue_rename`, `cue_set_actions`, `rundown_new`, `rundown_save`, `rundown_load`, `rundown_delete`, `rundown_undo`, `rundown_redo`, a `host` cue action for camera, audio, stream and NDI commands, cue state items with their actions, named rundowns saved in the project. Pending wave.
- Studio: the bug (a corner brand mark over the program): up to two project-level marks with anchor, margin, size, opacity, fades, safe areas, per-output switches (stream, recording, virtual camera, NDI, SRT, preview), only-while-live, presses `bug_set`, `bug_enable`, `bug_clear`, a `bug` cue action, Ctrl+B, and `bug_events` in the edit list. The compositor and the window are the video and UI workers'. Pending wave.
- Studio media: adopted the Studio window's names. `media_import {path, ...}` makes the clip, `media_scene`, `media_set {loop, volume, playOnTake, onEnd}`, `cue_media`, `media_toggle:<id>`, `media_seek {ms}`, `clip` state items in milliseconds (with the microsecond fields), volume up to 1.5, `onEnd` `scene:<id>`. Pending wave.
- Studio: media clips. A video file with its sound plays on a cue: a media pool (`media_import`, `media_remove`), clip sources (loop, start/end, volume, sound, on end: hold, black, previous scene or next cue, play on take), presses `media_play`, `media_pause`, `media_stop`, `media_restart`, `media_seek`, `media_set_volume`, `media_toggle`, `media_clip_add`, a `media` cue action, clip state items and events, Ctrl+P, Ctrl+Shift+P and Ctrl+. keys, clip plays recorded in the edit list (`media_events`, in the EDL and FCPXML, kept by ripple delete). The picture, the mixer input and the window are the video, audio and UI workers'. Pending wave.
- Studio editor: ripple delete (`edit:delete_range {from_us, to_us}`, `EditSession::delete_range`). Takes a stretch of program time out of the middle: later cuts, layout/speaking changes and titles move earlier, titles overlapping it are shortened, undo restores the length. The list records the stretches in `removed`, and `EditSession::kept_ranges()` / `EditList::kept_ranges(source_end)` gives the kept stretches of the recording for the re-render. Covered by editing tests incl. random sequences; pending wave.
- Browser guest page (`docs/app/guest/`) for "invite a guest by link": name, permissions explained, self-view with device pickers, green room, mute, camera off, leave, rejoin with a new invite; the answer code can carry the guest's name.
- Release pipeline: the draft release and candidate assembly are scripts with tests against a fake `gh` (publishing is impossible from them); App Store Connect steps are pinned to the SnapEye Studio record and add builds to the internal TestFlight groups; every store job now also checks that the run is live.

### Changed
- Linux mic clean-up check: records 12 s, leaves out the first 3 s (settling) and asks for 14 dB; it prints the hiss level second by second (cleaned/plain) so a failing run shows when the level was lost. A new test runs the same speech-over-hiss source through real GStreamer and the feeder: 18 dB lower in every run, measured the way the job does (AAC, ffmpeg highpass 4 kHz: plain -38.2, cleaned -55.3).
- Quick-mode microphone clean-up reduces noise harder (noise strength 0.6 to 0.9, floor about -22 dB instead of -17): the Linux recording check had only about 2 dB of margin on the ARM runner (8.2 dB against 10 asked, x64 11.8). Offline the same hiss test now measures about 14.5 dB, speech-first and rumble results unchanged.
- Noise clean-up starts at its working point: the noise estimate begins from the average of the first 300 ms (at the level the follower settles to) instead of diving far below the real floor and taking seconds to climb back. Hiss above 4 kHz is cut 10 dB or more from the first second (was about 5 dB over a 10 s recording); the Linux recording job now uses speech-like bursts (a steady tone is rightly taken for noise) and asks for 10 dB.
- Licence is now AGPL-3.0-or-later (was GPL-3.0-or-later), matching the owner's other open-source
  projects. Contributions come with a grant so the owner can also distribute on app stores.
- Browser camera page is now the phone side of Studio pairing: paste or scan the code (vendored jsQR, Apache-2.0), H.264 preferred, answer as text and QR (vendored qrcode-generator, MIT), Disconnect and reconnect with a new code.

### Added
- Studio listening: `solo:<channel>` is now a listen to the monitor (before the fader and mute, centred) and never changes the program or a recording; `monitor_program` adds the program to the monitor; apps that play the monitor themselves report their outputs with `output_devices` and play on the `monitor_output` choice. A host with no monitor shows its solo buttons disabled.
- Studio mixer: choosing a real input for a sample channel takes it over (its sample sound stops, its meter follows the input), and channel items say `input_name` and `source` so rows show the device and label sample sound honestly.
- Studio host C interface: `snapeye_studio_new_monitored` hands the monitor bus to the app, so the macOS app can play it (and only then offers the switch).
- Studio monitoring on Windows and Linux: channels switched to monitor play on the default output or a chosen one, with its own level. Off to begin with, and no output is opened until something is monitored. Where nothing can play it (macOS, iOS for now) the monitor switch is not shown. Hands-on check: bind a microphone, switch on Monitor with headphones, speak.
- Studio on Windows and Linux: the app captures the inputs its mixer channels are bound to (WASAPI; `pactl`/`parec` on Linux, so PipeWire works and no sound library is linked). It lists the devices with their channel counts, takes the chosen channels (one, or two summed), resamples to 48 kHz and follows devices being unplugged and plugged back.
- Studio on macOS: the plug-in catalogue is the installed Audio Units (`plugin_add` from the `plugin_catalog` item), through `studio-au`.
- Studio: channels and inputs in the protocol (`design/STUDIO-PROTOCOL.md`, "Inputs and channels"). `channel_add`, `channel_remove`, `channel_rename`, `channel_input` (bind a channel to chosen channels of an input device: mono from channel 3, a stereo pair from 5/6), `input_devices` (the host reports the system's inputs) and `input_state`; channel items carry `device_state` (`ok`, `missing`, `unassigned`, `demo`, `none`), `input`, `slots` and `monitor`, so an unplugged interface shows as missing and rebinds by itself. Plug-in slots per channel (`plugin_add`, `plugin_remove`, `plugin_bypass`; the clean-up is slot 0 and keeps its settings when the chain is rebuilt), a monitor bus (`monitor:<channel>`, `HostConfig::on_monitor`), and built-in demo sources (`channel_add {demo: "voice"|"music"}`) that give a new studio moving meters with no device. `studio_audio_rt::inputs::InputsSurface`; `CleanRig` is now shareable.
- Words lint in the web tests: `words.test.mjs` checks everything under `docs/` against the shared `design/forbidden-words.txt`; the guest and Studio tests use the same list. The guest page now clears its code and mailbox slot when a call ends.
- iOS and iPadOS: video clips in Studio (import from Files and Photos, clip scenes, transport, seek and volume), with `MediaProbe` and `TestClip` in SnapEyeKit.- Studio can play a video file's sound on a cue: `Engine::add_clip` and the `clip_*` transport (play, pause, seek, loop, volume, mute, trim, state), mic ducking under a clip, in the program mix and recording.
- Studio streaming from the host: destinations (RTMP(S), SRT, WHIP) with their own size and bitrate, keys in the credential store only, local MP4 backup, reconnect, per-destination state, and the show marked live while streaming (`studio-io::broadcast`, host stream surface).
- Studio can play a video file's sound on a cue: `Engine::add_clip` and the `clip_*` transport (play, pause, seek, loop, volume, mute, trim, state), mic ducking under a clip, in the program mix and recording.
- Studio recordings can carry sound: `Engine::start_audio_recording` sends the program mix (before the program delay, matching the live picture) and each dry input to `studio_audio::track::AudioSink`s as timestamped PCM, gap-free (silence fills a stalled device, overlap is trimmed, time zero is the recording start); the MP4 writers in studio-video encode and mux it.
- Studio: `source_add` and `source_remove` presses (and `Studio::add_source_scene`, `add_source`, `remove_source`) bring a pushed source such as a phone camera into a running show and take it out cleanly.
- iOS and iPadOS: native SwiftUI Studio tab ("light setup") over the shared engine: scenes, take and cut, program and preview pictures, mixer with microphone clean-up, record, cues, titles and the autopilot. The typed protocol client (`StudioClient`, `StudioModel`) and the views (`StudioView`) are in SnapEyeKit.- Studio: `EditSession` edits a finished recording through protocol presses (move, trim, add and delete cuts, add, move and delete title spans, transitions, undo and redo), keeping the edit list valid so the EDL, FCPXML and re-render follow every edit.
- Studio audio: lock-free device run (output callback owns the engine, input through a lock-free ring, control commands between blocks), a program sink with the virtual cable as one (`vcam-out`), VST3 parameters, sample-exact automation recording and replay, and attaching a plugin's editor to a native window.
- Quick-mode "Clean up microphone" now exists on Linux (capture process, clean-up thread, `fdsrc` into the recorder; `snapeye-cli record --clean-mic`) and macOS (the Swift recorder links the Rust engine through `snapeye-micclean-ffi`), with a hissy-microphone check in the Linux recording job and Swift tests.
- Studio cameras on Linux and macOS (`studio_video::gstcamera`, not released): V4L2 cameras on Linux and AVFoundation cameras (including a phone as Continuity Camera) on macOS as Studio video sources, through GStreamer in its own process, with a device list, sizes and frame rates, a test-pattern camera for CI, and `default_cameras()` choosing the right provider per platform.
- One-click "Match cameras" press on the Studio Cameras surface (`match_auto`, not released): picks the camera on air (else the first) as the reference and starts matching; a words lint keeps studio-camera and studio-color free of venue-specific wording.
- Studio audio: streaming 24-bit FLAC multitrack recording (`Format::Flac24`), engine input taps, live spoken standby from a microphone (`LiveStandby`) and live voice activity for the auto-director (`LiveActivity`); `[unk]` noise marks around a spoken phrase no longer block it, and look-alike phrases in the standby grammar catch near misses.
- Studio clean-up: the app drives the real chains through the shared `CleanRig` surface (stereo master clean-up), a closed acoustic-loop test for the feedback guard, and the quick-mode "Clean up microphone" toolbar option is shown only where the recorder supports it (Windows).
- iOS and iPadOS: Present tab with the system AirPlay route picker and an external-display scene (slide on the TV, controls on the device), plus `PresentationModel`, `SlideSource` and `SlideFrame` in SnapEyeKit; slides are drawn by the shared Rust engine through `StudioHost.xcframework`.- Studio clean-up: the app drives the real chains through the shared `CleanRig` surface (stereo master clean-up), a closed acoustic-loop test for the feedback guard, and the quick-mode "Clean up microphone" toolbar option is shown only where the recorder supports it (Windows).
- Studio I/O gaps closed: a fragmented-MP4 backup writer with recovery of a torn file (`studio-io::mp4`), Stream Deck key labels, ONVIF HTTP Digest sign-in, and a Linux Secret Service store through `secret-tool`; all tested locally, CI wave pending.
- Studio: titles shown while recording are kept in the edit list (`title_events`, `titles_at`) and noted in the EDL and FCPXML; a keyboard cue map (`studio_core::keys`) turns key chords into protocol presses, rebindable as JSON.
- Browser interop test: a real browser's camera page answers the Rust receiver Studio uses for phone and browser sources (`studio-io` example `browser_receiver`, `web-tests/interop.mjs`, CI job `web-interop`); the screenshot test no longer assumes the engine hands back the stand-in screen at exactly 1280x720.
- Studio camera control and colour, second pass (not released): a Linux V4L2 webcam back end (control mapping, automatic switches, pan/tilt/zoom and speeds, tested against a fake driver; real `ioctl` device for Linux), a real serial port for VISCA (termios on macOS and Linux, Windows COM), tested through a pseudo-terminal; fixed the V4L2 white balance control id; Display P3, Rec.2020, PQ and HLG conversions and a hue-keeping gamut compress; scopes rendered to pictures with graticules; side-by-side, split and difference views with CIEDE2000 numbers.
- Automated release pipeline (`design/RELEASE-PIPELINE.md`): a `VERSION` file with `scripts/version.sh` writing and checking every version consumer, semver from Conventional Commits with a release pull request, a tag-triggered `release.yml` (gate, builds for every platform into a draft release, approval environments `release` and `release-promote`, dry-run store steps for Microsoft Store, Google Play, App Store Connect, Flathub), and a single-file Windows installer `SnapEye-Setup-X.Y.Z.exe`. Replaces the `windows-v*` tag trigger.
- Studio engine host moved into its own crate (`studio-host`, no window toolkit) shared by the desktop apps; the tray app keeps only the window and its settings, and the host's protocol tests now run on every system (not released).
- Studio window: keyboard focus (and the caret in a field) now survives a redraw on every tab, so keyboard and screen-reader users keep their place; checked on all 14 tabs (not released).
- Studio: an Autopilot tab to arm and disarm the slide autopilot, see where it thinks the singers or speaker are and how sure it is, undo its last move, set sensitivity, load slides from pasted text and read from a teleprompter view (not released).
- Studio keyboard: keys run controls through the engine's key map (Space takes, Enter goes to the next cue, 1-9 choose the preview), with a Keyboard card in Setup to change, add or remove keys; the note after recording lists anything the recorder could not finish; Record uses the same encoder choice on every system (not released).
- Studio presentation mode (`studio-slides`, `studio-slides-out`, not released): a slide, song and scripture model with a deterministic text and layout engine; PowerPoint (.pptx) import into editable slides, PDF import and a headless-LibreOffice flattened fallback; OpenLyrics and plain-text songs with arrangements and a usage log; no bundled songs or scripture (everything is read from your own slides, or a Bible or songbook file you add), with song sections, repeated choruses and scripture references detected for the autopilot; a stage display that runs ahead of the audience with per-role layouts, playlists, triggers, clear layers, messages and countdown; outputs to selected monitors, stage and key displays, NDI, any browser or smart TV over WebSocket, and Chromecast (CASTV2). AirPlay is documented honestly in `design/STUDIO-AIRPLAY.md`. PowerPoint import also keeps embedded fonts, line and paragraph spacing, text outline and shadow, picture crops, tables, bar/column/line/pie charts, SmartArt drawings and the common entrance/exit animations (played click by click), with a report of what was approximated; motion backgrounds (animated GIF/APNG or a decoded video); emphasis effects and motion paths, paragraph- and word-level builds, per-run outline and shadow, table styles, area/scatter/3-D charts and SmartArt drawn from its data; Chromecast device-authentication check and next-slide preloading for faster changes.
- Studio autopilot (`studio-follow`): slides follow the singers and the speaker. Song tracker (fuzzy/phonetic word model with repeat, skip and reorder tolerance), spoken scripture references, quoted verses, key-point matching with an optional local embedding model (ONNX Runtime, downloaded by the user), teleprompter scrolling, armed/undo/manual-override controller with a status for the UI, stage-view lead scheduling, and a replay test mode. Nothing is bundled: all content comes from the user's own slides or Bible file. `studio-pilot` joins it to the slides show (slide changes with the stage lead, operator triggers as overrides, undo, JSON controls).
- Studio presentation mode (`studio-slides`, `studio-slides-out`, not released): a slide, song and scripture model with a deterministic text and layout engine; PowerPoint (.pptx) import into editable slides, PDF import and a headless-LibreOffice flattened fallback; OpenLyrics and plain-text songs with arrangements and a usage log; built-in public-domain scripture (WEB, KJV, ASV) and your own licensed translations; playlists, triggers, clear layers, messages and countdown; outputs to selected monitors, stage and key displays, NDI, any browser or smart TV over WebSocket, and Chromecast (CASTV2). AirPlay is documented honestly in `design/STUDIO-AIRPLAY.md`. Neutral wording (owner direction 2026-12-03): playlist and slide labels say "Reference", the usage log says "license_number", fixtures and sample text are neutral, and a word lint (`tests/words.rs`) guards the visible strings. Reachable from the real Studio host (`studio_host::present::PresentationSurface`, shares the autopilot's show): import (PowerPoint, PDF, ProPresenter), playlist, songs, reference text, goto/step/clear/edit, looks, countdown, built-in browser, Chromecast scan, NDI and program-layer outputs, stage roles, autopilot state, project save/open; tested through the host. Autopilot rehearsal (`auto_test` on typed words or a WAV, without moving the live show), hold and continue (`auto_hold`, `auto_continue`), lyrics-file import, and screens a shell registers (`register_screen`, C `se_screen_*`); an end-to-end test drives a deck and a lyrics file to the browser audience and stage pictures.
- Studio virtual camera and microphone (`studio-vcam`, `studio-vcam-mf`, `studio-vcam-ffi`, macOS `CameraExtension`, not released, not yet reachable from the Studio window): the program, preview or a chosen output as a webcam for other apps through a shared-memory frame ring with a no-signal card, mirror/flip and a conservative 720p30 default up to 1080p60. Windows uses the Media Foundation virtual camera (Windows 11, a small per-user registered DLL, no driver); macOS a CoreMediaIO camera extension (needs one-time approval); Linux a PipeWire video node or v4l2loopback and a PipeWire/PulseAudio virtual microphone. Windows and macOS microphones go through a virtual audio cable you install (no driver is shipped). Not possible on phones or in the browser. Ring, pixel work, and Linux camera and microphone read-back are tested in CI; macOS approval, Windows read-back on a hosted runner, and meeting apps are manual. See `design/STUDIO-VCAM.md`.
- Studio ProPresenter import (`studio-import-propresenter`, not released): read ProPresenter 7 (`.pro`) and 6 (`.pro6`) documents, `.probundle`/`.pro6x` bundles with their media, `.proplaylist` playlists and whole library folders, keeping groups, arrangements, CCLI data, positioned text with fonts, sizes, colours, outlines and shadows, backgrounds, notes and transitions, with a report of what was preserved, approximated and dropped. Tested against synthetic files only (no real ProPresenter file has been tried); format definitions are our own, derived from MIT-licensed community documentation. See `design/STUDIO-PROPRESENTER.md`.
- Studio camera control and colour matching (`studio-color`, `studio-camera`, not released): control cameras over VISCA (IP and serial), ONVIF, NDI PTZ and the operating system's webcam controls, with smooth eased moves, presets that come with a scene, and a digital zoom fallback; match several cameras to a reference camera (white balance, exposure, contrast, saturation, or a colour chart), adjusting the camera itself first and correcting the rest in the picture, held while a camera is on air; CDL and 3D LUT grades applied in the compositor and the re-render. Tested against protocol simulators and synthetic feeds with known colour errors; no real camera has been tried. See `design/STUDIO-CAMERA.md`.
- Self-tuning audio clean-up (`studio-clean`, not released): our own adaptive DSP as check boxes per feed and on the master: tone balance, level and dynamics, noise reduction, hum removal, gate, de-ess, room reduction, feedback guard, voice/music detection, auto-ducking, mic masking, BS.1770 loudness presets and a true-peak limiter, with Learn, Freeze and A/B bypass. Allocation-free, bit-identical live and offline, hosted in the audio engine as a built-in plug-in beside VST3. Tested by objective measures in CI (loudness, true peak, SNR, intelligibility, hum, sibilance, pumping, stability, latency). Quick mode gets a "Clean up microphone" option for recordings. See `design/STUDIO-CLEAN.md`.
- Studio IP camera settings (not released): adjust cameras configured through a web dashboard from Studio: image settings and PTZ over ONVIF, and vendor HTTP profiles for Axis, Reolink, Dahua/Amcrest, Hikvision and PTZOptics kept as data files, with Basic and Digest sign-in, brand detection, adding cameras from a form, and a descriptor for opening the camera's own dashboard. Tested against simulated cameras; no real camera has been tried.
- Studio IP cameras (`studio-io`, not released): discovery (ONVIF WS-Discovery, SSDP, mDNS), add by address with a connection test, RTSP receive of H.264, H.265 and MJPEG with reconnect and a health indicator, logins in the operating system's credential store, and trust-on-first-use for self-signed camera certificates. Tested against pretend cameras; no real camera has been tried.
- Native macOS app (Swift, SwiftUI and AppKit, `apple/macOS`, not released): menu bar app that mimics and extends
  Apple's Screenshot app. Screen, area and window stills with ScreenCaptureKit, Apple-style names, Desktop, folder
  or clipboard, preview thumbnail, countdown; screen recording up to 60 fps with hardware HEVC/H.264, system audio
  and microphone (one mixed track or two), webcam overlay and a separate full-resolution camera file, the phone as
  a camera (WebRTC receive side) and the phone remote (off by default). Global shortcuts Ctrl+Shift+3/4/5/6/7 work
  sandboxed. Builds as a sandboxed Mac App Store app and a Developer ID app; see `design/RELEASING-MACOS.md`.
  CI (`macos.yml`) tests the capture pipeline, written video files, the remote and parity with the Rust core, and
  runs real ScreenCaptureKit on GitHub's macOS runners.
- Studio captions in the stream (not released): CEA-608 captions embedded in the H.264 video of the stream and its backup, re-sent after a reconnect, and a sequenced retry-safe HTTP caption poster. Tested against a local ingest; not yet against YouTube.
- Studio video engine (`studio-video`, not released): a GPU compositor on wgpu (Metal, Vulkan, Direct3D 12 from one shader) with layers, crops, rotation, opacity, luma and chroma key and cut, fade, dip, slide, wipe and stinger transitions; the program renderer shared by the live show and the re-render; sources (test pattern, colour, images, screens and windows, Windows cameras and capture cards); the 5 to 30 s program delay buffer with a memory bound; ISO and program recording with the edit list, and re-rendering a mix from it; output windows. Tested on software GPU adapters in CI. Also: a caption layer burned into the program and the delayed stream, stinger animations, an independent monitor output, and a chroma keyer (despill, erode, feather, garbage and holdout mattes) with a bring-your-own-keyer pipe hook, and multi-view layouts (picture-in-picture, side-by-side, speaker plus strip, gallery, content plus sidebar) with styled tiles, animated changes logged for the re-render, and auto layout rules.
- Studio audio: a real-time engine (plugin chains per input and per bus, mixer, program delay up to 30 s, multitrack recorder with overdub alignment), a VST3 plugin host that runs each plugin in its own process so a crashing plugin is bypassed and the stream carries on, and spoken standby and resume through Vosk loaded at run time with a model you download. Not released.
- Studio live captions: local speech-to-text turned into readable timed captions (line breaking, reading speed, minimum and maximum time on screen), written as WebVTT and SRT, with a buffer that delays them to match the program. Not released.
- Studio I/O (`studio-io`, not released): NDI in and out by run-time loading with a friendly missing state, an RTMP publisher with a crash-tolerant local backup, reconnect and keyframe resume, stream keys in the OS credential store, phone-connection signalling on the remote server, the Studio remote API, MIDI and Stream Deck control. Tested in CI against fakes and an in-repo ingest; see `design/RELEASE-GATE.md` for what is not yet exercised.
- Studio mode interface (work in progress, not released): `SnapEye.exe --studio` or the tray's
  "Open Studio" opens a Studio window with a setup wizard, a switcher (Preview and Program, cut,
  fade and other transitions, hotkeys, cue advance), a scenes canvas with drag-and-resize and luma
  key controls, titles and lower thirds, a rundown editor, a mixer with plugin chains, an
  auto-director panel (pace, who is speaking, manual override with a countdown, test mode), standby
  by voice with a confirm window and undo, an edit-list editor (move cuts, change shots, re-render,
  export FCPXML and EDL), record and stream panels with an on-air indicator and local-backup status.
  The same page is served to a paired phone at `/studio/`. The engine does not start until Studio
  is opened and stops when its window closes. Tested in Chromium against a fake engine
  (`web-tests/studio`) and against the real engine on Windows (`windows-app.ps1`). A Captions
  panel controls live captions (burn-in, position, size, delay, caption file, stream data, hide now,
  correct a line).
- Windows: replay buffer (keep the last 5 s to 10 min of screen and sound in memory; save with
  Ctrl+Shift+7, the tray, the phone remote or `snapeye replay`), game mode (`record --game-mode` and a
  setting: GPU encoder first, one fixed frame rate, no pointer or webcam, low priority, and a printed
  measure of what the recorder used), recording one program's sound (`--audio-app NAME|PID`, an app
  picker in settings, `snapeye audio-apps`) and a tested GPU-encoder choice with software fallback.
  Live captions while recording (`record --captions`, Settings > Live captions): a local recogniser
  (Vosk, with a model you download) hears the recorded sound, a caption strip shows on your screen
  without being recorded, and `.srt` and `.vtt` files are saved beside the video.
  CI: `.github/workflows/windows-game-capture.yml`.
- Linux: screenshots (X11, and Wayland through the desktop portal or `grim`), the display and
  window lists, the clipboard, global shortcuts (X11 grabs, the GlobalShortcuts portal, or a
  printed "bind this command" hint), video recording through GStreamer with system sound,
  microphone and webcam overlay, the tray app (a normal window on desktops without a tray) and
  packages: .deb, .rpm, AppImage, Flatpak, AUR and a Nix flake. Tested on real X11, Wayland
  (headless Sway) and PipeWire sessions in CI. See `design/RELEASING-LINUX.md`.
- Native iOS and iPadOS app (Swift, SwiftUI, in `apple/iOS`) and the shared `apple/SnapEyeKit` package:
  the phone as a camera and microphone for SnapEye on a computer (scan or paste the link, WebRTC answer
  code to copy, share or scan back), the phone remote (pair by QR or link, buttons from the computer),
  and screen capture (in-app ReplayKit recording with microphone and camera bubble, a whole-screen
  broadcast extension that writes straight to a file, screenshots to Photos). Nothing is uploaded.
  Not released; see `design/RELEASING-IOS.md`. The iOS icon set (light, dark, tinted) is generated from the
  brand master by `apple/scripts/make-ios-icons.sh`.
- Browser client tests on Chromium, Firefox and WebKit: end-to-end flows, service worker and offline, axe
  accessibility in light and dark, keyboard and reduced-motion, phone-sized screens, visual regression
  (baselines made in CI), the shared phone-code vectors, and the remote engine against the real
  `snapeye-remote` server. The page now says why a feature is unavailable, keeps keyboard focus in the
  stage, and passes axe (landmarks and headings, contrast, target sizes, focus rings).
- Android app (Kotlin, Jetpack Compose, `android/`, not released): phone as a camera and microphone over
  WebRTC (same code format as the browser client, kept in step by shared golden vectors), pairing with
  the Windows phone remote and pressing its buttons, screen video and screenshots saved to the
  gallery, nothing uploaded. CI: JVM and Compose tests, emulator tests on API 30 and 35.
- Studio multi-view layouts (logic): picture in picture, side by side, speaker and strip, gallery grids, content and sidebar as slot templates with per-tile style; switching with easing (live, from a cue, or by automatic rules), recorded in the edit list (version 2) and noted in EDL and FCPXML exports. See `design/STUDIO-PROTOCOL.md`.
- Studio engine (logic only, not usable yet): `studio-core` (scenes, transitions, titles, rundown,
  edit list, EDL and FCPXML export, versioned project file, state/press surface), `studio-auto`
  (voice-activity detection, auto-director with look-ahead, keyword spotting, standby/resume state
  machine, recogniser interface) and `studio-audio` (mixer, meters, delay and latency compensation,
  plugin chain description). Built for WebAssembly, iOS and Android as well as the desktops. See
  `design/STUDIO-PROTOCOL.md`.
- VR per-eye capture on Windows (SteamVR, no OBS): `snapeye shot --vr left|right|both` and
  `snapeye record --vr left|right|both` capture exactly what one eye sees, lens-corrected as shown
  in the headset, with the black hidden-area border cropped off. `both` writes two files
  (`name-left-eye`, `name-right-eye`). The tray menu and the toolbar's options panel list the VR
  entries only while SteamVR is running. SnapEye loads `openvr_api.dll` at run time (never
  bundled) and connects as a background application, so it never starts SteamVR or takes the
  headset over; without it, or with SteamVR off or no headset, it says so in plain words. Tested in
  CI against a fake `openvr_api.dll` that serves a known, different, moving picture per eye.
- Windows: mark up a screenshot. The preview after a capture has a Mark up button (also in the
  tray menu, or `SnapEye.exe --markup FILE`): arrows, boxes, ellipses, text, highlight, pixelate
  and blur to hide things, crop, undo and redo; Save writes a copy next to the original (the
  original is never changed), Copy puts it on the clipboard. The pictures are drawn by one
  deterministic rasteriser in `snapeye-core`, tested pixel by pixel.
- Windows: trim a recording. The preview after a recording has a Trim button (also in the tray
  menu, or `SnapEye.exe --trim FILE`, or `snapeye-cli trim`): frame-accurate preview, start and end
  on a timeline marked with keyframes, a saved copy that is instant and lossless when the cut
  starts on a keyframe and a quick re-encode otherwise. Sound stays in step. CI records a clip
  with sound, cuts it both ways and decodes the results.
- Browser client (`docs/app`): screenshots with drag-to-crop; recording with microphone, system
  sound where the browser offers it, a webcam overlay and a separate camera file. Each feature
  appears only where the browser supports it. Tested in a real Chromium in CI.
- Phone as a camera: open a link on a phone and it sends its camera and microphone to the
  computer over WebRTC with no server (a code goes back by hand). Used as the webcam and
  microphone in recordings. Native iOS and Android apps will speak the same codes.
- Windows release workflow: push a `windows-vX.Y.Z` tag for x64 and ARM64 portable zips with
  checksums on a GitHub release, plus an unsigned MSIX bundle for the Microsoft Store (see
  `design/RELEASING.md`). The zip is portable: settings stay beside the program.
- Phone remote (`snapeye-remote`): switch it on in Settings, scan the code with a phone, and a
  page opens with buttons to take a screenshot and start or stop a recording. Off by default; a
  random secret in the link (kept in a cookie after the first visit), a safety header on every
  press, and only the buttons the app lists. The same page and server will drive Studio.
- Audio recording on Windows: system sound (WASAPI loopback) and the default microphone,
  encoded to AAC in the same MP4, on one mixed track or two separate tracks (falling back to
  one mixed track if the MP4 writer refuses two). Each source is kept on the recording clock:
  silent loopback gaps are filled, jitter and overlap are trimmed, a fast device clock is caught
  up. `snapeye record --audio none|system|mic|both [--separate-tracks]`.
- Video recording on Windows (see below), a `probe` tool that decodes recordings and checks
  size, frame spacing, motion, audio tracks, tone, and audio/video sync, and CI scenarios
  including a virtual speaker and microphone.
- Design for VR eye capture (SteamVR left/right eye, lens-corrected) in `design/ARCHITECTURE.md`; not built yet.
- Windows screenshot backend (0.2, in progress): screen, window and region capture
  through Windows.Graphics.Capture, per-display and multi-monitor stitching (including
  displays left of or above the primary), global hotkeys through `RegisterHotKey`.
  Verified in CI on a Windows desktop: full screen, region, window, JPEG, clipboard, display
  scaling at 100/150/175 percent, two displays with the second left of, above, or offset from
  the primary (negative coordinates), and the global hotkeys pressed with real key events.
- `snapeye selftest`: checks capture sizes equal display sizes in physical pixels, that the
  stitched desktop agrees with each display alone, regions across display seams and off a
  display's edge, and the active window. Optional `--expect-*` flags prove the scenario.
- CI scripts (`scripts/ci/`) that change resolution and scale, add a virtual display (driver
  and installer pinned by SHA-256), place it, and press hotkeys.
- `snapeye-output` crate: PNG, JPEG and WebP encoding, Desktop/folder saving with
  Apple-style names that never overwrite, and clipboard copy.
- CLI: `snapeye list`, `snapeye shot` (display, window, region; Desktop, folder,
  clipboard or an exact file) and `snapeye daemon` (screen and active-window hotkeys).
- CI job that takes real screenshots on a Windows runner and uploads them.
- Rust workspace: `snapeye-core` (targets, settings, hotkeys, file naming,
  `CaptureBackend` trait), `snapeye-platform` (placeholder backend),
  `snapeye-cli` (`snapeye doctor`).
- Design docs in `design/`: architecture, platform matrix, roadmap.
- Marketing site in `docs/` (landing, features, download, FAQ), with a checker
  (`scripts/check-site.py`) that keeps it mirrorable under a sub-path.
- Repository security: Dependabot (cargo, actions) with guarded auto-merge,
  CodeQL (Rust and workflows), cargo-deny, dependency review, OpenSSF
  Scorecard, zizmor, secret scanning with push protection, private
  vulnerability reporting, `SECURITY.md`.
- CI on Windows, Linux x64 and arm64, macOS, plus an MSRV (1.92, the Tauri app needs it) check.

### Commits in this release
### Changed
- looped-clip test: the creeping position stops short of the clip's end (a looping clock wraps there; frame_at now serves the last picture at and past the end)
- studio-video: every GStreamer child has a hard time limit (one-shot runs, recorder finish, stalled encoder queue), so a hang is an error in minutes; real_rerender tests exit past 300 s; hold-at-end test waits for the last picture to be composed instead of a fixed 400 ms
- studio-ui test: wait for the title bar to be laid out before measuring it (it read 0 wide on a slow runner)
- Code scanning: no ref input in the release workflows; the release PR starts the dry run on release/next itself, so every checkout is the running ref
- Code scanning: self-repository syntax ($/) for local actions and reusable workflows; pinned, checksummed ffmpeg on Windows; unmaintained-crate notices listed with reasons
- iOS UI tests: every text entry goes through enterText (tap, wait for keyboard focus, re-tap, then type); lane syncs the slide decks
- Linux CI: linux-sound.sh waits up to 30 s for the PulseAudio socket, restarts pipewire-pulse once, and prints the logs when it never answers
- clip: at and past the end ask the decoder for the clip's last picture (a seek to the very end answers with nothing); tests for hold at end and a clock far ahead across the whole clip
- Code scanning: random RTSP test-server nonce; SHA-256 digest auth for cameras (RFC 7616, MD5 only when the camera offers nothing else); linux-packages builds without a restored cache [ci skip]
- Game mode overhead check: three interleaved samples each, medians, margins, all samples printed
- iOS unit tests: cheap 640x360 15 fps canvas for the host tests that record or play clips
- clip: a clock far ahead of a slow decoder shows the newest decoded picture late instead of discarding it at every re-seek; slow-decoder test
- Windows tray script: the second markup save waits 15 s, gives the window focus and presses Ctrl+S once more, and lists the folder if it still fails
- iOS UI test: press the camera switch itself and verify its value (the tap landed on the row label on CI); fix lane diary quoting
- compile check: cargo fmt --check first (wave 32 failed on every OS on formatting the compile check did not look at) [ci skip]
- cargo fmt (module order in studio-video lib.rs broke the fmt check on every OS); looped-clip test lets the position creep while the clip catches up after a wrap (a decoder's first picture is stamped after 0 on Windows)
- Looped-clip test: do not wait for sound past the real end of the file (each such block waited 30 s; the test took 305 s, now 3 s)
- Looped-clip test: the virtual position sits half a picture into each step (a decoder whose first picture is stamped after 0 has nothing due at exactly 0); prints its progress
- Studio media: gst-launch decoders no longer outlive SnapEye
- MP4Reader: decode a clip's sound with ExtAudioFile (AVAssetReader's offline mixer hangs on a machine with no audio device), audio-read diary lines
- Clip host: a clip's health comes from its decoders, not from the poll an on-air scene leaves behind (an imported clip with no scene on air stayed 'preparing' for ever)
- iOS UI-test diary: the clip's engine state once a second
- Source poll thread is not background priority: it carries the live picture and a clip's health, and starved it left a clip 'preparing' for good on a loaded 3-CPU guest
- iOS file reader: one serial queue per reader, not one for all (a slow call on one file held up another's first picture); the diary notes when a first next begins
- iOS UI test: wait for the imported clip to become ready; shorter test clip
- iOS: FFI in-flight tracker for the watchdog, longer UI test clip, fewer pictures drawn under UI tests, unit clip test records a margin after the clip ends, canvas/fps env for UI tests
- Game mode: software fallback uses the baseline profile; overhead check compares game mode with a normal recording when there is no GPU encoder (absolute limit only with a hardware encoder)
- iOS clip import test: print the reader trace and thread census when the clip never plays
- Light recording: the recorder reads the flag once at start and writes no per-source file after it (late-opened sources included), with a test
- SECURITY: state supported versions plainly
- Studio: recorder stops dropping pictures under load (vtenc realtime off), looped-clip test measures in clip time, media files are probed outside the engine lock, SNAPEYE_STUDIO_CANVAS/FPS overrides
- soren: ios-ci suite (CI-like iOS lane in a Tart guest)
- scripts/fast/ios-ci.sh: iOS unit and UI suites in a 3-CPU Tart guest (CI-like), unit tests call the light-recording function
- Clip tests: wait up to 60 s for the first pictures and sound (a starved machine needs more than 5 s)
- Host test: play waits for the clip to say playing (its clock is held while it prepares, however long a slow machine takes)
- web-tests: wait for the guest page's device pickers (they fill in after the self-view starts)
- Test game: the beep starts after the white frame is presented, so load delays picture and sound together
- Tests: a stuck reader is judged against its own 4 s block, a clip is waited on until ready before play; clip decoders stay at normal priority (only recording setup, source polling and re-render go to utility)
- iOS unit tests: judge recordings by time and from the recorded file (colours, tone), not by live sampling or picture counts
- iOS unit tests: record in the engine's light mode too
- Settings UI test: rows with a subtitle are matched by label prefix
- vcam PipeWire job: start only the PipeWire graph, not the PulseAudio interface (pipewire-pulse refused connections on the new runner image)
- iOS UI tests: record in the engine's light mode (program file only)
- Studio: light recording (program file only; snapeye_studio_set_light_recording / SNAPEYE_STUDIO_LIGHT=1) and utility QoS for decode, poll, prepare and re-render threads on Apple, so the interface thread is not starved
- iOS: mirror the app diary to a host file, thread census when the main thread goes quiet, print it after the UI tests
- Tests: a press is judged against a 4 s render (not 150 ms of wall clock); the looped-clip sound check waits up to 50 ms before calling a short read a gap
- Recording test reads program.mp4 (the engine now also writes per-source iso files, and the largest one has no sound)
- iOS: app-side diagnostics for the CI stalls (dispatch timings, main-thread watchdog, diary dumped by the UI tests)
- Recording: the files are finished side by side, so a slow writer costs the stop its own time, not the sum (the stop holds the engine's lock, and every other request waits behind it)
- Studio shell: the Record button's 'Stopping…' ends when the engine stops recording or after 30 s (the strip's button had the same hang as the Studio view's)
- iOS diagnostics: lock wait in slow-tick lines, slow presses tagged RECDIAG, the clip test prints the last centre pixel
- Clips: a decoder is given up on after 20 s, not 5 (a starved runner's reader needs 6 s for a first picture)
- Studio: slow ticks log where the time went (RECDIAG); the Record button's 'Stopping…' ends when the engine stops recording or after 30 s
- iOS clip test waits for the third colour instead of a 14 s window (pictures trail the sound clock on a slow runner)
- UI test prints the file bridge trace after every Stop, not only after a hang
- File reader runs at user-interactive priority (a starved reader took seconds per seek and per first picture on a loaded runner, so the engine kept restarting the clip)
- iOS UI tests: longer waits for the camera scene, and a hung Stop prints the file bridge's trace (writer open/finish timings) through an invisible UI-test-only element; UI step prints element ids on failure
- codeql/scorecard: runnable by hand; codeql also on pushes to main that touch code [ci skip]
- Merge dependabot #7: cpal 0.18.2 (StreamError is now cpal::Error, stream configs are passed by value) [ci skip]
- Workflows: restore local reusable-workflow and action references (a bulk edit had turned ./.github into $/.github, which GitHub cannot resolve); no pipefail grep race in release-pr and build-android
- Store art: Google Play phone and tablet images from the Android emulator captures
- Android store captures (phone, 7 and 10 inch tablet) from CI emulators, demo data only
- iOS Settings: MillerKit sections (support, feedback, version, privacy) behind a gear on every tab + UI test + screenshots; accurate seek lead-in 0.3 s (a 2 s lead-in took 4 s on a loaded runner); CI unit step prints diagnostics; demo remote title
- Linux CI: the Wayland recording job runs on Ubuntu 26.04 ARM (24.04's portal-wlr cannot share a wlroots screen), no source build
- Linux CI: wait until our portal-wlr owns its bus name (an activatable entry made the script go on early, and the portal started the packaged backend)
- Linux CI: show the portal backend's own start-up lines when the recording never starts
- Linux CI: build portal-wlr without -Werror; piped microphone sound is counted (rawaudioparse) instead of stamped on arrival, so its first buffer cannot start the file minutes in
- Android store shots: hide the emulator's not-responding dialogs
- Android store shots: save with screencap so they survive the uninstall; add the About screen
- Serve support.js from the remote server (the page imports it)
- Studio Settings › Support: feedback, rate and share, other apps and funding rows, in MillerKit's words and nine languages
- fuzz.yml: cargo-fuzz 0.13.2 [ci skip]
- fuzz.yml: install cargo-fuzz without --locked (its lockfile no longer builds on nightly) [ci skip]
- Android CI: create the folder before pulling screenshots off the emulator
- Store art: real iPhone and iPad simulator captures with nine-language captions
- Store captures: -SNAPEYE_DEMO drawn camera picture, StoreCaptureTests (skipped unless SNAPEYE_STORE_SHOTS), apple/scripts/store-captures.sh, and the 6.9in iPhone and 13in iPad captures (demo data)
- QA: the Hank browser smoke is a regression suite
- Code scanning: self-repository uses ($/), hash-pinned python deps for studio-slides, libFuzzer targets + fuzz workflow; zbus 5 kept, dependabot told to skip zbus majors [ci skip]
- Android: store-shots job and test (demo-data pictures on phone and tablet emulators), screenshots pulled from the right folder
- Android: MillerKit support sections on the About tab (feedback, rate, share, funding off for Play installs, other apps) in nine languages
- Store art: real Mac captures lead the Mac set, gallery lists every target
- Cargo bump follow-up: keep zbus 5 (6 dropped the blocking API), cpal 0.17 on the Windows paths [ci skip]
- Store pictures: SnapEye --store-art draws the three Mac App Store images (2880x1800, demo data only); area picker gets a size readout and a dimmed surround
- Linux: stay on zbus 5 (the dependabot bump to 6 removed the blocking API and renamed the value types, so the Linux build failed)
- Linux CI: the Wayland job on Ubuntu 24.04 builds the current xdg-desktop-portal-wlr (0.7.1 rejects sway's screen-copy format)
- Store art: localized device-framed renderer, nine-language captions, review gallery (provisional Studio renders)
- Settings: MillerKit feedback, rate, other apps, support, version and privacy rows (shared SnapEyeAboutSections, Mac Settings, UI test, screenshot)
- Merge dependabot bumps: cargo (18 updates; roxmltree/cpal/rcgen/jiff API adapts), setup-node 7.1.0, web-tests deps [ci skip]
- Linux CI: print the portal backend's start sequence and package versions when the Wayland recording never starts
- Linux CI: the recording script builds optimised (the mic clean-up must keep up with real time); trace screen-copy formats on the Wayland job
- Linux CI: probe sway with grim and trace the portal backend on the Wayland job
- Store listings in nine languages: Play and Microsoft Store texts, Flathub metainfo translations, tests
- rtcio: random SSRCs without a fixed salt (code scanning alerts 19 and 20)
- QA: Soren suites (Rust, browser client, Swift package, Android, Hank browser smoke)
- README: rewrite for 1.0.0 (platforms, Studio, build, testing, privacy) [ci skip]
- Android bubble tests: render the bubble view with PixelCopy; overlay window tested for placement
- Linux: the recorder times everything by the system clock (a source's own clock could start the file 90-200 s in and fill the gap with copies); the Wayland script retries the portal when wlroots has no screen-copy format yet and says so when it never starts
- Clip 'preparing' clears once the decoder has delivered; looped-clip test separates lock contention from a gap; recording tone test finds the tone wherever start-up put it
- Linux: the recorder helper repeats the last screen frame every tick while a portal source is quiet (variable-rate sources give one frame on a still desktop); test with a source that sends one frame and then nothing: about 120 frames in 4 s
- apple CI: the UI step prints every failing test's assertion (it showed only the last 60 lines, hiding two of three failures)
- Linux mic check: skip settling, ask 14 dB, print per-second hiss; GStreamer feeder test with speech-like bursts
- Linux CI: print the middle and end of the Wayland recorder log (the first try printed nothing after the head), buffer-level debug
- Windows tray script: wait for the second launch to hand over before counting processes (and list them if one stays); the page call returns one string and the checks on it cast to bool
- tick_split: gate the render so a press is made while it is provably in flight (no retry loop)
- Linux CI: the Wayland record script really exports SNAPEYE_RECORDER_LOG and GST_DEBUG (the first diagnostics commit lost the export, so the log came back empty)
- App: web views get the debugging port from the app itself when SNAPEYE_WEBVIEW_DEBUG_PORT is set (WebView2's environment variable is overridden by wry's own arguments); the tray script's file window check fails hard again
- studio-host: the pre-flight's host facts are sent by the clock (every second), not every 60 ticks, so slow machines report in time; the destinations/pre-flight test takes its turn with the other heavy tests
- pick.rs: the test hook's answer has a test (merged into the existing tests module)
- Windows tray script: a closed web view debugging port is reported with the full browser command line and skips the page-side file window check loudly; unit tests for the file window's kinds and test hook
- studio-vst3: the hung-plug-in test uses a plug-in that really hangs, so it no longer races a zero deadline
- Clip import/seek test: wait for pause, seek and stop to take effect (async on a slow runner) and print the engine and reader state when one never does
- wave 24: tick_split tests no longer depend on timing (presses are checked against the render phase they were made in; the blocked-poll test checks the poll had not returned); Windows MP4 writer starts its video at clock zero when the first picture arrives late
- Linux CI: keep the recorder's log (pipewiresrc/videorate debug) and print it when the Wayland frame count is wrong
- Clip health in the shared shell: MediaClip.preparing/failed/reason, Preparing… and Couldn't play this clip on the clip row, strip tile and program picture
- Windows tray script: start the app with no leftover web view browser process (so its debugging port opens), wait for the port and say what is listening if it does not
- Media state fixture regenerated for the clip health fields (preparing, failed, reason); the page reads them; slides page tests wait for async imports
- Clip reader: accurate seek reuses one AVAssetReader instead of two; seek timing in the trace; xcframework script follows cargo's target dir
- Quick-mode mic clean-up: noise strength 0.9 for a real margin on the Linux hiss check
- Clip transport test waits for the clip to leave preparing (slow runners prime for longer)
- host: the slow-press log line says how long the last tick's parts took (begin, render with no lock, finish_tick, locked part after the render)
- rpm: recommend the OpenH264 plugin; the Fedora smoke test installs it before recording
- Linux: portal recording back to keepalive frames (no compositor clock source); the recorder helper asks the pipeline to finish from a side thread so a blocked source cannot stop it nudging the source
- wave 23: thumbnails are never starved by a slow renderer (held off while behind for at most a second); host tests that wait on a software renderer wait for as long as it takes
- studio-host test: AirPlay alternatives text names the browser output (lowercase)
- iOS UI tests: ids only (no label workarounds) now the shell keeps child ids
- iOS tests: wait for a clip to leave preparing; pick the program file (other isolated files can be larger now)
- iOS UI tests: panel close is the sheet's Done button
- iOS: external displays register with the engine as slide outputs (se_screen_*), speech permission asked only when the autopilot listens, Studio without a large title, UI tests adapted to the new shell
- Studio: studio-root on a background so child ids survive; Stopping… state back on Record
- Studio slides page: rehearsal needs words or a WAV recording (sent as text or data); the button waits for one
- Studio slides page: imports send file bytes (decks, lyrics), hold/continue and install-speech-model on the autopilot, rehearsal from pasted text, Find Chromecasts with notes and problems; protocol ids for the new presses
- Windows tray app: every monitor is offered as a slides screen (borderless window per display), list kept current while Studio is open
- Studio page: slides kind and role labels from the engine, stage clock time zone sent once
- studio-host: autopilot rehearsal, hold and continue, lyrics-file import, shell screens (Rust and C), position kept across list edits, end-to-end test
- Studio shell design pass: full-bleed picture with floating materials, labelled rail, solid panels, layout chooser, teal Go Live, Cut/Take group, iPhone icon row, demo pictures; before/ screens kept
- Studio shell: Pause (button beside Go live, Ctrl+H, Paused pill), More scenes and the pause card editor in the Scenes panel
- Studio tests: a timeout names the check and block it happened in; the clip play test prints the clip item and program when the picture does not change
- wave 22: dropping a clip kills a decoder's waiting process (AbortFn) so its threads end; loop test allows the sound's natural end margin; setup timing test judges the slowest tick against the machine's own mean; STUDIO_CLIP_TRACE=1 prints clip health and pictures delivered
- UI tests print the element tree and found ids on any failed assertion
- Windows: the encoder helpers the MF encoder needs are not gated behind ffmpeg-tools; brand-mark host test waits for 2.5 s of stream (slow software renderer); compile check also builds the app without test features
- Studio ids match the web shell: studio-go-live, studio-strip-<scene id>; UI tests follow
- Studio: built-in Paused and audio-only scenes exist in the starter show and stay out of the strip, main-source list and digit keys until used
- host extras: the audio-only picture's style follows the studio's visualizer setting; test
- host: state item for the preview guides
- Virtual camera gets frame_for(VirtualCamera): its own format, brand mark and overlays; host test through the real engine
- Live source-strip pictures: host 'thumbnail' picture request (PNG data URI, never starts the engine), page renews thumbnails_watch and fetches only changed versions; tested end to end in the host and in the page
- Studio: built-in scenes (Paused, Audio only) hidden until used, add_builtin_scenes, visualizer style
- host extras: unused argument
- host extras: the pause card's settings come from the studio (pause_card_set is core's press now); doc
- Studio: pause card settings in the model, pause makes a pause-card scene when none is set, builtin_scene_add for pause-card and audio-only scenes
- rename the sanctuary output role to monitor (OutputRole::Monitor, set_monitor_scene, TickOutput.monitor, AuxRenders.monitor) across studio-video, studio-host and the docs; words lint no longer exempts it
- host extras: project output formats and the shells' thumbnail request go to the engine each tick, thumbnails kept for a picture channel (StudioState::thumbnail_frame, snapeye_studio_thumbnail), guides_set and pause_card_set presses, pause card and visualizer sources registered, program mix fed to the visualizer; host tests through the real engine
- Studio web shell: picture fills the window; Take/Cut/transition float only in Preview Mode; Next-cue chip; output mode and main source in the top bar; labelled rail with live dots; clean source tiles and photo-like demo pictures; Auto-director moved into its panel; shortcut legend behind ?
- recording takes an output format: the program file is cut to a vertical/square/portrait shape (ISO camera files keep their size), manifest keeps the canvas and records program_format, the re-render draws at the canvas and cuts the same way (RenderExtras); test
- Studio: per-output formats (output_format_set/clear) and thumbnail requests (thumbnails_watch, versions in the state)
- studio extras: pause card source (message, logo, countdown), preview-only guides (safe areas, thirds, cross, shape markers), audio visualizer source (bars/wave from the mix, cover picture); tests
- output formats: 9:16 / 1:1 / 4:5 presets, per-output crop (centre, manual rectangle, follow a camera or the top layer with easing) applied before the bug and overlays; recording keeps the program's shape; tests
- live thumbnails for the operator's strip: Engine::set_thumbnails / thumbnail / TickOutput.thumbnails (strided shrink of the newest source pictures, scenes placed from their layers, rate and behind-skipping), tests
- studio-host: report each clip's readiness (preparing/ready/failed with reason) to the show every tick
- overlay test: drop an unused import
- studio-host: aux pictures (preview, scene frames) drawn in the render phase with no lock; slow-tick test uses the engine's render delay; WebM-aware recording (manifest notes in the Record note, edited cut keeps the writer's type) with a forced-WebM record and re-render test; clip tests skip loudly without a decoder
- re-render draws the overlays that were on air (EditList::overlay_draws_at) after the bug; test
- EditList::overlay_draws_at for the re-render
- Studio media: preparing, failed and reason fields on the clip item
- Windows: a missing H.264 encoder is refused with the Media Feature Pack words (path marked unverified), gate row for the manual check
- Studio media: clip decoder health (preparing, ready, failed) with on_end fallback; document match_auto
- overlay library drawn per output: lower third, banner, ticker, countdown, social, comment, image (PNG/SVG/WebP/GIF) laid out with the title renderer, phases and slides, per-output switches via Engine (bug first, overlays on top) for recording, stream and frame_for; tests
- Studio web shell: picture-first stage, source strip with tally, right rail with slide-over panels, record/go-live bar, teal accent, narrow layout; panel screenshots at three widths (light/dark)
- cargo fmt (studio-vcam words test)
- clips: health (Preparing/Ready/Failed with a plain reason after a prep timeout) on video, audio and Clip, mirrored in ClipPosition; second decoders opened lazily once the first produces, Apple opens serialised, a stuck app reader no longer hangs drop; decoder_available(); engine-level test with a blocked reader
- wording: no religious or venue-specific words in studio-video / snapeye-platform tests, fixtures and comments; words lint over the shared list
- wave 21 triage: gst-discoverer declared everywhere (CI, deb, rpm, Nix) with a plain error naming the package; clip tests relative to the runner and load-aware (INCONCLUSIVE above STUDIO_MAX_LOAD); callbacks tests not on Windows; slow-start test judges the length it really ran; tone test stands down on a reported tail loss; package smoke records without audio; dnf retries
- Host wiring for the engine's guests, comments, destinations and pre-flight: cue bus, guest transport under the engine's guest model, chat into comment_add, enable cue, preflight facts
- gst: read our own MP4s and delay segments with single-thread libav (no pictures held back at the end), writer checks its file's sample count and reports pictures GStreamer lost at EOS, delay segments carry spare tail pictures; engine render-delay test hook
- web-tests: words lint over docs/ from the shared list; guest page clears its code and mailbox slot after a call
- Clip reader: GCD-callback track loading, cached asset/track, failure surfaced as -1, trace env, 4-open pressure test under full CPU load
- studio-host: Chromecast scan and connect, NDI and AirPlay listings, protocol section for the presentation surface
- Cameras surface: one-click match_auto press
- Neutral wording in studio-camera and studio-color, plus a words lint
- studio-vcam: neutral wording and a forbidden-words lint over the vcam crates, scripts and docs
- studio-host: presentation program layer as a compositor source (lower/full/luma), tested
- gate: guest presses wording
- Studio: overlay library, guests, comments; words lint uses the shared word list
- Studio: neutral words (no religious or venue-specific words in the page, its sample data, tests or docs of ours) with a lint test; scenes are Wide shot, Close-up and Side shot
- studio-io: neutral wording in tests, fixtures and sample data; words lint over the shared list
- studio-host: presentation imports ProPresenter documents with a report; project save and open; tests
- Studio UX (Apple): picture-first shell in SnapEyeKit (top bar, rail with slide-over panels, source strip with tally, Go Live), destinations panel, demo engine, words lint, screenshot gallery; sequential audio reader; flake fixes
- studio-host: presentation outputs (browser built in, shell-registered screens/NDI/Cast), stage roles and layouts, autopilot state and presses, engine tick; tests
- iOS: clip diagnostics trace every reader next call (time, result, AVAssetReader status)
- studio-host: remove the duplicate base64 dependency that broke the manifest
- studio-host: presentation surface on the real engine (import, playlist, songs, reference text, goto/step/clear/edit, looks, countdown, triggers) sharing the autopilot's show; host tests
- Neutral wording in the speech clips and tests; words lint over the audio crates
- Cargo.lock
- Guests: invite by link into a green room, admit, mute, remove, reconnect; Chromium guest end to end
- iOS: clip playback test back to strict colours, with reader-call, clip-state and manifest diagnostics on failure; runs as its own xcodebuild step
- Studio: shows and scheduling, presets, pause, pre-flight checks; neutral words in the engine crates
- Apple tests: neutral words (no venue terms in visible strings), and a lint that scans every Apple Swift source for them
- Live chat into the comments feed: Twitch anonymously over IRC, YouTube with the owner's API key; host surface and tests against stand-in servers
- iOS: live decode and streaming encode registered with the engine (simulator tests with the real fixtures); logo picker for the shared brand mark card; rundown editor and brand card UI test
- slides: word lint allows the internal kind id literal
- slides: kind and role labels (kindLabel) with protocol table, shared design/forbidden-words.txt
- slides: neutral wording (Reference text, license number, neutral fixtures), forbidden-word lint test
- Multistream: destinations with matching settings share one encode, join and leave while live, platform presets, health reading
- web: guest page for invite-by-link (name, permissions, self-view with pickers, green room, mute, leave, rejoin), tests, gate and changelog
- Autopilot: clip script uses talk fixtures
- Autopilot: rename scripture module to reference, talk fixtures and neutral test names
- Studio stream card on the host's streaming surface: destinations with a hidden key, start and stop each, states and figures, local backup, NDI
- Autopilot: neutral wording (Lyrics / Reference quotes / Talking points, reference text file), reference field with bible alias
- design: STUDIO-UX.md, the program-first Studio experience, neutral words, feature list
- iOS: playing-clip test waits for the clip's colours (slower under load); VideoToolbox hardware key guarded for iOS 17
- iOS: Stopping… state and a longer stop wait; clean clip type names again; a playing clip reaches the program picture and the recorded sound (simulator test)
- studio-host: the tick thread uses the engine's begin, render, finish split (a press never waits for a picture to be drawn); the slow-tick test is on; black resends; tests take turns
- Apple Studio: live H.264 decode and streaming encode (VideoToolbox/AudioToolbox) with tests and bridge, cue editor, rundown and clip-tone tests through the real engine
- WIP Apple Studio: live H.264 decoder and streaming encoder (VideoToolbox) + bridge, cue editor
- iOS clips: register the clip-reader callbacks; addClip follows the final protocol (import makes the clip, then media_scene); clip tests pass on the real engine
- iOS: keep the shared media views as the macOS worker consolidated them (undo my local rewrite)
- iOS clips: use the shared media views and importMedia; tests skip until the Apple reader callbacks can probe a clip
- Studio: rundown authoring presses (cue_add/remove/move/rename/set_actions, named rundowns, undo and redo) and the host cue action
- engine: preview, sanctuary and requested scene pictures are drawn in the tick's render phase (set_aux_renders), present() shows them without GPU work
- clips: a panic in a decoder ends that clip instead of killing its readers; locks tolerate poison; regression test; 1080p decode floor is half real time (number still printed)
- Flatpak CI: report the sandbox's encoders and record 2 s inside it
- Studio clips: the 'black' end blanks the picture; host test for hold, black, previous and next cue with a generated clip
- WebM (VP9 + Opus) fallback when no H.264 encoder is installed: encoder choice, writer, audio mux, file extension and Record note via SinkFactory::extension/note and Manifest.notes; CI job with base+good plugins only
- App-registered live encoder for streaming (C ABI like the other callbacks): VideoToolbox hook, preferred by start_best; tested with a stand-in app encoder
- Studio stream: RTMP/WHIP get the stream-marked picture, SRT its own; test that the brand mark shows on the stream only with its stream switch on
- engine: tick split into begin_tick (under the lock), TickJob::render (GPU, no lock) and finish_tick; compositor changes made meanwhile are queued; ThreadedSource for blocking sources; tick() unchanged for callers
- Studio (Apple): brand mark card, Mac key chords for the engine's key map, cue clip-action menu, clip playback test is real; real-engine bug fixture
- Studio streaming from the host: destinations, keys in the credential store, MP4 backup, reconnect, states, live flag (studio-io::broadcast + host stream surface)
- clip audio: a read ahead of what is decoded no longer drains past the queue (panic poisoned the clip locks); regression test
- studio-host: starter rundown with three cues so the Rundown page has something to go through; cue_bug test uses it
- studio-host: the operator's picture has the brand marks that are on for the preview; host test per output
- dependency audit: Apple live H.264 decoder callbacks (+C ABI), no GStreamer prewarm with the app writer, Linux packages declare GStreamer as hard deps and CI installs without recommends and records 2 s, run-time dependency table in design/RELEASING.md
- re-render: media clips come back from their own files following the edit list's clip events (play/pause/seek/loop/end, black on end); RerenderJob::start_with_media
- studio-host: a test that shows a press waits for a slow tick (ignored with the reason until the video engine can render outside the lock)
- macOS Studio clips: Apple clip reader callbacks (frame-accurate seek, file info), real-engine transport test passes, playing-clip test records the host gap as a strict expected failure
- bug (corner mark): per-output drawing after the program (stream, recording, others via Engine::frame_for), linear-light premultiplied blend, cached final-size scale, SVG at final size; re-render draws recording marks with fades; tests
- Studio clips play for real: the host opens a decoder for each media source, makes the picture and sound follow the show's clip clock, keeps idle clips primed, and says Preparing… until they are ready
- macOS Studio: Mac window uses the shared clips card; real-engine transport test skips with the engine's refusal until Apple probing lands
- Studio media (Apple): one set of views: the shared StudioView clips read the engine's real item kind (clip, position_us, hasAudio), real-engine fixture + tests, duplicate MediaClips removed
- prepare_timing: judge ticks by the mean tick; host: log slow presses with lock wait vs run time
- pick: two compile fixes found by the Windows and Linux check
- Studio: the system's file window (Common Item Dialog on Windows, GTK chooser on Linux) behind studio_pick_file; Choose… buttons for the brand mark and the media pool; tray script checks the command
- clips: seamless loop wrap/jump-back (spare decoders keep the head decoded, swapped in on a jump), Apple clip reader callbacks (seek by time, info) + C ABI, tests
- iOS clips: rename my probe/clip types so they sit beside the macOS worker's shared media views
- iOS: video clips in Studio (Files and Photos import, probe, clip scenes, transport, seek, volume) with kit, real-engine and UI tests
- Studio brand mark: an operator 'We are live' control (the engine's live press) for marks that wait for the stream; host test covers live and cue_bug
- Linux: recorder's pulse source stops providing a clock (one clock for picture and sound); CI prints the pipeline and audio devices on a recording failure
- Studio brand mark: the host sends the logo as a data URI (PNG, WebP, SVG up to 300 KB) and the page draws it on the card and the program tile
- Cargo.lock for studio-io's studio-video dependency
- No ffmpeg in the product: phone pictures decode through studio-video's system decoder, the ffmpeg encoder is a test-only feature; CI interop runs with ffmpeg removed
- Studio bug: cue_bug press, live press, bug on cue items
- Studio brand mark card (picture, corner, size, opacity, fades, outputs, only while live, safe area, show now), program-tile preview, cue action; host test through the real engine
- Studio: the bug (corner brand mark): marks, per-output switches, presses, cue action, key, edit-list events; clip_follow test imports without the auto clip
- Cargo.lock for studio-host's jpeg encoder
- Studio media: read files with the video engine's own media reader (no ffprobe or ffmpeg at run time); JPEG thumbnail
- Studio media: core adopted the page's names, so the host only probes the file before the engine imports it
- Studio media: media_set and the other clip presses take 'clip' as well as 'id'
- Studio media wired to core's clips: the host probes files (ffprobe) and takes a thumbnail (ffmpeg), turns the page's import, scene and remove into the engine's pool and clip presses; heavy host tests take turns
- Studio media clips (Apple side, part 1): media pool and transport views in SnapEyeKit, file probe and import, Mac Studio clips section, tests with a generated clip
- Studio media: adopt the Studio window's names (clip items, media_scene, media_set, cue_media, media_toggle:<id>, onEnd scene)
- studio-video: play a video file with its sound on a cue (clip decoders: GStreamer, Media Foundation; position-following source, timeline, probe, thumbnail, tests)
- clip_follow test: drop an unused import
- Clip sound follows the show's clip clock (follow_clips, per-clip volume), tested with the real Studio
- studio_audio::clip re-exports studio_core::audio_track::ClipAudioSource (one shared trait)
- studio-core: keep the media impl before the test module
- Studio: media clips (pool, clip sources, play on take, media presses and cue action, clip events, recording and exports)
- Studio audio: a video file's sound on a cue (clip player, transport, volume, trim, ducking, recording), tested in studio-integration
- studio-vcam: cargo fmt
- studio-host: win_outputs only where it is used (clippy dead code off Windows)
- Studio: Media tab (pool, transport, clip scenes with progress, cue actions, keys) against a proposed protocol and the fake engine
- studio-core: ClipAudioSource (pull-by-position audio of a clip played on a cue)
- SnapEyeKit: TestClip.make, a generated video with sound for tests of clip playback and import
- SnapEyeKit: MP4Reader.seek(toMicros:) and durationMicros with a generated-clip test (for clip playback on cues)
- Noise start-up: only steady bands start at the settled level, so speech at the start is not taken for noise
- Windows audio output listing via MMDevice with checked HRESULTs on an MTA thread; host no longer enumerates at engine start
- studio-video: the setup-phase test judges ticks against the machine's own tick time (Windows runner ticks slowly); stage timings in the real-file delete test and --nocapture in the studio-video job
- snapeye-gst-record leaves with _exit once the file is complete; fix the pipeline test's expected width
- studio-video: HTML titles: calc(), flex-wrap, box-shadow and text-shadow (blurred); design/STUDIO-TITLES.md lists what titles can do
- studio-video: HTML titles: JPEG, WebP and SVG pictures (SVG redrawn at the size shown), WOFF and WOFF2 fonts
- studio-video: animated HTML titles are drawn at their age every frame in the live program and the re-render; still ones are drawn once
- gate: studio-video rows: titles subset, drift correction, Windows writer thread
- studio-video: HTML titles: @font-face (files and data URLs), font-family, @keyframes (opacity, lengths, colours, transform; easing, delay, iterations, alternate), picture and font lookup beside the recording; documented subset
- studio-video: HTML titles: flexbox (row, column, gap, grow, shrink, justify, align) and grid (tracks, fr, repeat, gap, span)
- studio-video: HTML titles: transforms
- studio-video: HTML titles: linear and radial gradients, PNG images (data URLs and files), background images
- studio-video: audio drift correction: the recorder steers each file's sound onto the recording clock with single dropped or repeated frames; two-hour 100 ppm simulation stays within 5 ms
- studio-video: the Windows MP4 writer runs on a thread behind a bounded queue and trims the AAC delay like the GStreamer one (unverified on Windows)
- gate: wave 18 results for studio-video (Linux suite and real MODNet passed; Windows and macOS stopped at timing tests now fixed)
- iOS/kit: duration helper without deprecated timeRange; blocking loaders at user-initiated priority
- Studio page: errors are recorded and shown in the window (and sent to the app log); the tray script reads the page's state through the web view's debugger when the window looks blank
- macOS: re-render test takes its expected length from the engine's own recording duration and prints the numbers
- gate: studio-video rows updated with what is built and what is not; crash trace names the faulting module and lists loaded modules
- Linux: portal recording drops frames only (no invented frames on a clock jump), the helper no longer blocks on closing a stuck source, and a forced stop names the recorder and prints its log
- Studio: log the engine start and turn a failed start into a message; the window says why when the engine never answers; the tray script dumps the app log when the window looks blank
- studio-video: timing tests: fix leftovers (clippy)
- Probe: the wanted tone is judged on the best half-second after onset, not one window; isolation (no other tone) stays strict
- iOS tests: recording length is compared with the engine's own manifest, long waits for a slow runner, diagnostics printed; blocking track loaders replace deprecated AVAsset.tracks
- studio-video: timing tests judge against the runner's own tick speed and prove a 1 s writer startup does not stall; Windows access-violation trace (CI) to name the crashing frame
- web: camera answer QR avoids version 23, which jsQR cannot read back (reproduced offline across every length)
- iOS: Record follows the engine's recording phase (Starting… then Stop recording); archive job builds the engine xcframework
- Noise clean-up: start the noise estimate at its working point; Linux mic check uses speech-like bursts and asks 10 dB
- Linux: snapeye-gst-record, a small recorder that finishes a recording on stop even when the PipeWire source is quiet (dlopen of system GStreamer, no build deps); the app uses it when installed; packaged everywhere
- studio-video: gpu.rs tests module last (clippy)
- Linux: Stop on a portal recording waits 3 s at most (robust moov refreshed every 250 ms), says so when it kills the recorder; CI times Stop on a still desktop
- studio-video: Windows CI picks the software adapter for 'fastest' (hosted runners' virtual adapter crashes the process), studio-gpu-smoke tries each adapter in a child process; the slow-setup test no longer depends on absolute timings
- Linux: portal recordings keep a refreshed moov so a cut-short file still plays; mic clean-up check skips the learning time
- web: camera page answer QR gets a four-module quiet zone and at least 3 px per module (jsQR read nothing without it on dense codes)
- studio-host-ffi: pushed-camera test skips without a graphics adapter; Apple store archive job builds the Studio xcframework
- Apple archives: build the Studio host xcframework (rustup targets) before xcodebuild archive, in apple-archive.sh and release-macos.yml
- Studio: Record starts asynchronously (the files open on a thread, the tick thread starts the clock), 'Starting…' on the page, a second press cancels; host tests wait for the recording and assert the press returns at once
- studio-host: prewarm the recording encoders when the engine starts
- studio-video: Record latency: encoder and element probes are cached and run in parallel (default_sinks cost 1.2-1.8 s every call), prewarm_recording, async begin_prepare/commit_recording with a RecordingPhase for 'Starting...'
- studio-host sound test: recorded length within 100 ms + a frame of the stopwatch (60 of 60 runs, alone and under load)
- studio-host sound test: strict checks by default with frame-aware tolerances (audio vs video, video vs manifest); 60 of 60 runs pass, alone and under load
- studio-video: real-file ripple-delete re-render test on every OS (length, shot colours at known times, beep alignment, no click at the join)
- studio-host sound test: the recorded length must match what the user saw within 80 ms (strict by default)
- studio-video: recordings are held to their real length (last picture to the stop slot, sound cut at the stop instant or topped up with silence), GStreamer writes on a thread so beginning a recording and the first ticks never wait for the pipeline to start
- SnapEyeKit: OnDeviceSpeech lifted into the kit (iOS and macOS import one implementation; both app copies deleted)
- studio-video: clippy fix in the ripple-delete test
- studio-video: the re-render honours ripple deletes: pictures read through the kept stretches, sound and captions remapped with the same ranges
- studio-host sound test: strict A/V (40 ms) and manifest-length checks by default; ffmpeg installed in CI; the 50 ms 'as the user saw it' check is opt-in until begin_recording's initial pictures move before the origin
- macOS Studio: Apple on-device speech feeds the autopilot (follow_external_speech + follow_words), scripted-words test
- iOS: reader hook passes read_audio (re-renders carry sound)
- macOS Studio: tone session trimmed with edit:delete_range and re-rendered through the engine with sound, tested
- studio-video: the GStreamer writer takes the AAC encoder's delay out of the sound (start 21 ms late, end 43 ms long before), so audio and video agree with each other and the recording's length
- Studio editor: drag on the ruler to choose a stretch to cut out; marks show where time was cut; host reports removed ranges
- macOS Studio: sound in recordings (AAC through the shared MP4Writer), MP4Reader.readAudio and the bridge's read_audio, tone test through the engine
- Studio editor: cut out a stretch (ripple delete) with undo; host test and Chromium checks
- Studio editor: ripple delete (edit:delete_range) and kept_ranges
- Audio recording: drop stale catch-up blocks so the sound cannot run ahead of the picture; files end at the stop instant; tests reproducing the skew
- studio-host-ffi: optional read_audio in the reader callbacks; Mac bridge passes none yet
- studio-host-ffi: ReaderCallbacks gained read_audio; pass None until the Swift reader provides it
- studio-host: the audio engine never replays a stall as real time; the sound test checks tone and length and prints the A/V skew (strict 40 ms under STUDIO_STRICT_AV)
- iOS: a tone fed to the microphone input is in the recording (simulator test through the real engine)
- studio-video: stall note in manifest.problems; read_audio on ReaderCallbacks so Apple re-renders carry sound
- studio-video: the re-render carries the recorded program sound, cut like the picture with 10 ms dips at joins and the trimmed end; AAC priming taken off after decoding
- studio-host-ffi: snapeye_studio_feed_audio (mixer input audio) + Swift wrapper
- snapeye-app: HostConfig gained phone_bind; the app took no value, so Windows and Linux builds failed (wave 16)
- studio-host: two-phase recording start (prepare, then one origin for pictures and sound); the audio engine counts on the show clock; fixes the build after studio-audio-rt's origin argument
- studio-video: one recording origin: prepare_recording (slow setup, files open) then begin_recording(origin); program file made at the engine's size up front; slow-start tests
- iOS: recording sound track is a real assertion now that the host feeds audio
- Audio recording starts from the video recorder's origin Instant; several input devices and camera-microphone matching; tests for late start, stall and jitter
- iOS: register the sound-track hook (write_audio) with the engine; sound test skips until the host feeds audio
- studio-video: audio in Windows MP4s (AAC stream through Media Foundation), start_recording_with_audio, audio a writer cannot take is reported, Windows tone/pitch/sync test
- studio-host: record the program mix and inputs' sound (audio sinks), feed_audio for host-captured inputs; recording test that reads the tone back where the writer writes sound
- studio-video: audio in GStreamer MP4s (AAC muxed at finish), decode_audio, tone/pitch/sync test; delay codec tolerates a dropped last picture
- studio-host-ffi: write_audio in the sink callbacks (fixes main after the audio sink change); Mac bridge passes no audio yet
- SnapEyeKit: MP4Writer gets an AAC sound track (appendAudio), with tone and sync round-trip tests
- studio_audio::track re-exports studio_core::audio_track's AudioBlock and AudioSink (one shared type with studio-video)
- studio-integration: audio recording test uses a type alias (clippy)
- Studio audio: timestamped gap-free audio blocks for recordings (program and per-input), tested in studio-integration
- studio-video: clippy fix in callbacks test
- studio-video: audio into recordings (plumbing): RecordingAudio sinks, per-file lanes with lead-in silence, FrameSink::write_audio, memory and callback sinks
- macOS Studio: program recording through AVAssetWriter (shared MP4 wrappers), tested through the engine
- studio-core: audio_track (AudioBlock, AudioSink) shared by the audio and video engines
- iOS: recording through the engine with MP4Writer/MP4Reader (AVFoundation) in SnapEyeKit; two-second record test on the simulator
- iOS: four tabs so nothing pages or hides behind More (Present is a switch inside Studio); reachable-without-paging UI test
- Cargo.lock: studio-video dependency of studio-host-ffi
- studio-host-ffi: register the app's MP4 writer and reader (snapeye_studio_set_sink_callbacks / set_reader_callbacks)
- iOS UI tests: find tabs that the iPad top bar pages off-screen (Next Page), with the sidebar as a fallback
- iOS: pushed camera picture reaches the program in the simulator; refusals stay visible across polls; recording gap recorded honestly
- studio-host: engines share one GPU device (Gpu::shared) so parallel engines don't create and drop devices at once
- studio-video: Gpu::shared, one device per process for engines and tests (parallel software devices have crashed)
- studio-video: app-registered MP4 writer and reader callbacks (VideoToolbox through Swift on iOS and macOS), used by default_sinks/open_iso ahead of GStreamer
- Android bubble pixel test: use the window's real bounds and points well inside the circle
- studio-vst3: plain conversion instead of a transmute (same type on aarch64 Linux)
- studio-host: split the hooks test from the preview test, log each step, stop the engine explicitly (to localise the Windows crash)
- web: camera page is the phone side of Studio pairing (paste or scan the code, H.264 preferred, answer as text and QR, disconnect and reconnect), vendored jsQR and qrcode-generator, interop test
- studio-host: phone_host example clippy
- Studio phone card shows the pairing QR code (dark on white in both themes)
- Studio phone end to end: a real browser camera page paired with the real Studio host (picture in the program, Phone mic meter), in the web-interop job
- studio-io: pure-Rust QR codes for the pairing card (state item qrSvg), scanned back in a test
- studio-host: the phone's microphone feeds a Phone mic mixer channel, lost state recovers, re-pairing keeps the source; pure-Rust Opus decoding (no ffmpeg)
- Studio phone camera: its sound gets a mixer input (added when paired, removed on close)
- Mixer and engine: add_channel and remove_channel while running
- studio-host: clippy (as_chunks)
- Studio phone camera on studio-io's PhoneSource: ffmpeg decoding, lost and reconnect, sound buffered for a mixer input
- studio-io: phone and browser sources decoded and bridged to the show (PhoneSource, SourceSink), tested over real WebRTC
- iOS: local cameras as Studio sources (AVCaptureSession, pushed pictures), simulator tests; picture test skips until the video engine starts on the simulator
- Studio: phone or iPad as a camera over WebRTC (pairing card, decoded pictures as a Phone camera scene, no-signal notice); host test with a loopback phone sender
- studio-video: request only device limits the adapter offers (iOS simulator Metal allows 15 inter-stage variables)
- studio-video: Media Foundation live H.264 decoder on Windows behind the same H264Decoder API, access-unit splitter, checked-in streams tested on every OS
- studio-video: clippy fix in h264live test
- studio-video: live H.264 decoder (Annex-B in, newest picture out, size from the SPS) through GStreamer
- macOS Studio: BGRA pushed-camera frames with row stride, Swift add/remove/push wrapper and test
- studio-video: push-source stale age, BGRA frames, 30 fps threaded test with removal mid-run; protocol section
- studio-host: forward source_add/source_remove to the studio's own presses and keep the picture engine in step
- Studio: refuse removing a source that fills another scene's layout slot
- Studio: source_add / source_remove presses for sources pushed while live
- macOS: native Studio window, build flavours, arm64-only archive, pushed camera frames, bounded audio calls
- WIP macOS: native Studio window over the shared SwiftUI views, build flavours, arm64 only
- iOS: words through the real engine drive the autopilot with no model (simulator test); recogniser clock aligned to the engine's
- Autopilot: host-words tests (reference, undo and override) and protocol doc
- studio-host: run the recording tests on Windows again (an access violation there may be a real product crash; the next wave names the test)
- macOS editors: no window server is a clean error and an explicit skip; STUDIO_REQUIRE_GUI in the macOS audio job
- studio-host: the two recording tests are skipped on Windows (the test process died on the CI runner); the tray-app script covers Windows recording
- iOS: separate unit and UI test runs (fixes the launch flake); on-device speech feeds the autopilot words, not PCM
- studio-host: pushed sources (source_add, source_remove, set_source_frame) for phone and iPad cameras
- studio-video: PushSource/PushHandle and Engine::add_push_source/set_source_frame for pictures fed from outside
- Studio: add and remove a pushed source with its scene at runtime
- Studio: focus and caret survive a redraw on every tab; Enter still takes from a scene or transition control; tests wait on state
- Autopilot: external speech (host sends recognised words), no model or installer needed
- iOS: native SwiftUI Studio tab; typed Studio protocol client and shared views in SnapEyeKit
- Studio: host test records, edits and re-renders through the protocol; stage keyboard test retries when a redraw steals focus (root cause of the flake); CI repeats the drag checks 5x
- Studio editor: Re-render from the edit list (progress, cancel); tests wait on state instead of racing it (title, shot, render)
- Studio editor: swap a shot's scene (edit:set_shot); exports use the session's own methods
- make_fixtures: the table fixture's expectations now include the cell text (tables are drawn)
- studio-slides: clippy fixes in the chart tests
- studio-slides: SmartArt pyramid, funnel, target, Venn, timeline and picture lists; gate row
- studio-slides: radar, bubble, stock, surface and combo charts
- studio-slides: word builds with fly, wipe and zoom move the words on their own layer
- studio-io: MP4 test writes the encoder settings first; header waits up to five seconds for the sound settings
- Android bubble pixel test: keep the app on screen so newer Android shows the overlay
- Linux: Wayland recording lays the desktop over a live black clock source in a compositor (no pipewiresrc keepalive, which stopped EOS finishing); check_media prints ffprobe's error
- App drive: wait for the shortcut recording to finish writing before checking it
- macOS Studio: virtual camera ring writer and virtual microphone (cable) outputs in the host, with tests
- studio-video: recorded captions follow the edit (remap_cues, property-tested) and are burned into the re-render; real-file edit + re-render test on every OS
- studio-video: re-render as a background job (start/status/cancel) honouring edited cuts, scene swaps and title spans with the HTML/CSS title renderer
- Studio tests: wait for the stage drag to land before checking it
- Editing test: use a scene that differs from the shot it lands in
- Editor: edit:swap_scene (alias of set_shot) in protocol, doc and drift check
- studio-slides: SmartArt from its data model (list, process, cycle, hierarchy, matrix); gate rows and changelog
- studio-host: the program renders at the project canvas size; the page and previews get a scaled copy; host-level recording test
- iOS: open a real .pptx or PDF with the document picker; size measured
- Studio editor over EditSession: cuts, trims, titles, undo/redo, export; host unit test, Chromium and tray checks (batch 4)
- studio-slides: area, scatter and 3-D charts (2-D projection with depth faces), a convex-quad shape
- iOS: slides through the shared Rust engine (StudioHost.xcframework, StudioDeck SlideSource) with simulator tests
- studio-slides: emphasis effects (grow/shrink, pulse, spin, colour change) and motion paths are played, read from their behaviours in the PowerPoint timing
- Cargo.lock: studio-vst3 depends on studio-plugin-window on macOS
- Studio audio: out-of-process VST3 editors on macOS get a window of the worker's own, with a test through the real worker
- Test plug-in: ignore stand-in window handles on macOS; record the out-of-process editor limit
- propresenter import: new Run outline/shadow fields (None)
- Studio audio: editor windows on Linux (X11) and macOS (NSView, AU generic view), plug-in resize frame, editor contract in the protocol doc
- studio-video: program at canvas size (Engine::at_canvas_size), Frame::scaled for previews, per-output sizes
- Cargo.lock for studio-host-ffi on studio-host
- macOS: studio-host-ffi is a thin layer on studio-host; Info.plist keeps version variables; real pptx/PDF deck tests
- studio-slides: outline and shadow per run, paragraph- and word-level builds, table styles from the deck's definitions (and the built-in Medium Style 2 family)
- Editor: edit:set_shot and EDL/FCPXML export from the session
- studio-video: the program file is made at the size the engine renders, not the project canvas (the host renders 640x360 under a 1080p canvas, so every program write failed)
- studio-host: on_audio hook (program sound, left and right, AUDIO_RATE)
- App drive: record 10 s so the trim check has footage even when capture starts late
- studio-host: picture readers (program, opt-in preview), mic feed for the autopilot, per-tick hook
- macOS: present slide decks through se_deck_* on the presentation windows
- Extract the Studio engine host into crates/studio-host (no window toolkit); snapeye-app keeps the window and settings; protocol tests run on Mac
- Studio audio: plug-in editor window (Windows) with a test that opens the test plug-in's editor, checks size and repaint
- Slides host surface: SlidesHost (load, render PNG, stage JSON, report) and the se_deck_* C interface in studio-host-ffi, with a synthetic-deck entry; fix a duplicated doc comment that failed clippy
- Drop stale proptest regression seed
- Editor: clippy fix, lockfile for new test deps
- Studio: edit session for finished recordings (cuts, titles, undo) as protocol presses
- Studio audio: Audio Unit hosting (studio-au) tested on Apple's built-in effects; ASIO decision recorded
- macOS Studio: program pictures and autopilot microphone through the engine host, presentation windows fed by the engine
- CHANGELOG: presentation import fidelity, motion backgrounds, Cast auth and preload
- RELEASE-GATE and Cargo.lock: presentation rows after embedded fonts, spacing, animations, tables/charts, motion, Cast auth and queue
- studio-slides: motion backgrounds (GIF/APNG, video through any frame reader), Cast device-authentication check, Cast queue preload and jump for low-latency slide changes, with simulator tests
- Studio: titles lane in the editor timeline from the real edit list; speech engine install in the Autopilot tab (batch 3)
- Studio audio: VST3 parameters, automation record/replay, editor attach; engine hooks; gate rows
- macOS: Studio engine host (studio-host-ffi), native Studio window sharing the web UI, xcframework for macOS and iOS
- Autopilot: first-use speech engine installer (pinned SHA-256, protocol status), Linux microphone via recorder program, PipeWire and real-download CI tests
- Studio: Autopilot tab (arm, position and confidence, undo, sensitivity, load, teleprompter) and tray-app checks (batch 2)
- iOS: Present tab with AirPlay route picker, external display scene, PresentationModel in SnapEyeKit
- Studio cameras on Linux and macOS: GStreamer CameraProvider (V4L2, AVFoundation, test source)
- Studio audio: lock-free device run (ring, owned engine, control commands), program sink and virtual cable output
- CI: create and unlock a login keyring for the Secret Service test; interop on Chromium only, Firefox limit stated in the gate
- vcam: move the Linux test module to the end of the file (clippy items_after_test_module)
- CI: webcam stand-in check skips cleanly when there is no clip
- CI: tone programs outlive the whole per-app test (90 s); the stand-in camera clip is the first recording's own camera file
- Quick-mode mic clean-up on macOS: snapeye-micclean-ffi, MicCleanup.swift in the recorder, Swift tests; app toggle; workflows build the library; gate row
- studio-slides: native tables, bar/column/line/pie charts and SmartArt-from-saved-drawing in the PowerPoint import, pie wedge and rising-line shapes, with pixel tests and reports
- RELEASE-GATE: remove duplicated rows from a merge
- Studio: keyboard cue input through the engine's key map, with a Keyboard card to rebind (batch 1)
- Gate: ProPresenter row records local CI result and the manual real-file check
- macOS: phone camera receiver keeps its video track (real WebRTC test), presentation output + AirPlay picker, app unit-test target, Mach service id
- Autopilot engine host: PilotHost + protocol surface in the Studio engine, microphone opens only while armed (Windows), recorded-audio live-loop CI test through real Vosk
- gate: studio-video rows record GStreamer MP4, HTML titles, alpha stingers, delay codec, MODNet
- studio-video: neural matting with MODNet's pinned ONNX (Apache-2.0 verified), checksum-checked model store, real-model test in the studio-onnx job
- Cargo.lock: studio-clean-metrics dev-dependency of snapeye-platform
- Quick-mode mic clean-up on Linux: capture process, clean-up thread and fdsrc into the recorder; CLI --clean-mic; CI noise-floor check
- Studio audio: streaming FLAC recording, engine input taps, live standby and voice activity from a microphone; gate rows updated
- studio-slides: PowerPoint animations (appear, fade, fly, wipe, zoom; entrance and exit, by click) mapped into the slide model, played by the show and drawn mid-animation, with a report line for the rest
- studio-video: clippy fix in gst tests
- studio-video: H.264 segment codec for the delay buffer (hardware first, software if allowed, lossless fallback), Engine::enable_delay
- vcam: layout and slides-only camera sources via the compositor; Windows virtual microphone through a virtual audio cable (CableOut) with a CI job; gate rows
- iOS: App Store basics lint test, portal capability list, loopback host mirrors the Mac receiver
- Android: record sound from other apps (playback capture) mixed with the mic, with tests; bubble pixel test
- studio-io: cargo fmt on the browser receiver example
- Clean-up: app uses the shared CleanRig surface and a stereo master; closed acoustic-loop test; quick-mode option shown only where supported
- studio-video: stingers from videos with alpha (WebM VP9 alpha, ProRes 4444) through GStreamer
- Camera and colour: V4L2 back end, serial VISCA on a real port, P3/Rec.2020/PQ/HLG, scope and compare pictures
- studio-slides: line spacing, paragraph spacing, text outline and shadow, picture crops from PowerPoint, with render tests
- studio-integration: clear clippy in keys test (unused import, shared helper dead-code)
- studio-video: HTML/CSS title renderer (bounded subset, unsupported constructs reported), 14 tests
- studio-pilot: join the autopilot to the slides show (AdvanceTo with stage lead, manual override, undo, JSON controls, teleprompter) with end-to-end tests; gate rows say the truth
- web: browser-to-Studio-receiver interop test, size-tolerant screenshot check, CI job, gate and changelog
- gate: remove duplicated notes after rebase
- studio-io: MP4 backup, Stream Deck labels, ONVIF HTTP Digest, Secret Service store; gate rows updated
- vcam: Windows IMFActivate object (E_NOINTERFACE cause), Linux camera and microphone hosted by Studio, preview source, honest gate rows
- Webcam: read a video file through the real Media Foundation camera path (--webcam file:CLIP) with a CI check; hardware encoder probe and simulated-GPU-failure fallback checked on the runner; gate rows say what stays manual
- Android CI: Maven Central mirror first, writable Gradle cache, 6 retries with longer backoff
- Studio: recording uses studio_video::default_sinks (Media Foundation on Windows, GStreamer elsewhere)
- Studio: titles in the edit list and exports; keyboard cue map
- studio-video: MP4 recording and re-render on macOS and Linux through GStreamer (platform encoder), default_sinks/open_iso
- studio-slides: load fonts embedded in PowerPoint decks (plain, EOT and XOR-obfuscated EOT), persist them in the project, report used/unreadable faces
- Studio: the note after Record lists the recorder's problems; the CI script prints it
- studio-video: a file that cannot be finished no longer loses the manifest, edit list and other files
- Gate: markup and trim proven by wave 8e33d07
- RELEASE-GATE: presentation rows proven by wave 20e1084 for the built parts
- windows-app.ps1: Studio refusals (HTTP 422) are replies, not nulls; wait for the web view to paint; recording failure shows the real error and file sizes
- Linux: find and export SWAYSOCK before swaymsg in the Wayland record script
- App: start the replay buffer off the event-loop thread, and list audio apps and cameras off it, so COM is never set up multithreaded there (tao's OleInitialize panicked)
- Linux: avoid grep -q races in the sway record script
- Linux: wlr portal backend sees the Wayland socket (activation environment), waits for sway's output and the backend's bus name; Flatpak drops the invalid own-name
- Linux: Wayland frames back to keepalive-time=1000 (GNOME Shell's setting) with videorate filling gaps; Flatpak on GNOME 49 / freedesktop 25.08 (Rust 1.98)
- App: log every panic (message, thread, backtrace) to app.log; app CI captures stderr and dumps it when the app dies
- Speech: near-seed is marginal on the espeak voice (reported, not counted); Windows voice still held to it
- Remote survives a panicking controller (500, logged, test); replay buffer rests while a recording runs; app CI dumps app state if it stops answering
- Linux: Wayland recording repeats frames through a live compositor element instead of keepalive; Flatpak merges lib64 into lib instead of passing -D to autotools
- cast_sim: wait for the sender's loaded count (the TV can fetch the picture before the LOAD reply is counted)
- Voice: ignore leading and trailing [unk] noise marks before the attention-word rule
- Protocol doc test tolerates CRLF; pin md/toml/yml to LF
- Linux: repeat the last Wayland frame on a still desktop (keepalive-time), webcam job waits for the device and re-applies permissions
- Windows installer job: use the Inno Setup the hosted image already has (choco refused to downgrade)
- Android CI: retry the build job's Gradle run with backoff and dependency refresh
- Markup and trim open/finish commands run async so window work stays off the main thread
- Speech: look-alike decoy phrases in the standby grammar so near misses are heard as themselves; log what the service test hears
- Keep the vendored OpenVR header LF and make the ABI tests tolerate CRLF
- Flatpak: install the CMake tray libraries into /app/lib so pkg-config and the runtime find them
- iOS loopback test: wait for slow CI simulators, report ICE state on failure
- gate: honest state for the virtual camera and microphone rows
- Wave dry-runs the release pipeline; wave-jobs.yml holds the shared jobs (no cycle with the release gate); gate row updated
- RELEASE-GATE: honest state for import fidelity and stage view rows
- Gate: remove stale duplicate placeholder rows
- Linux: wait for the portal, grim and plugins-bad for the Wayland and webcam jobs, retry pactl until WirePlumber is up, /dev/video chmod
- vcam: keep the PipeWire feeder alive through the probes
- vcam: PipeWire camera job probes what the runner can publish and degrades to a warning
- Gate: explain the clean-up SNR measurement and bar
- Studio: phone layout fits wide-font runners (grid children shrink); clean-up presses refuse controls a feed doesn't show (wave 4 fixes)
- web-tests: Firefox/WebKit-on-Linux robustness (permissions only on Chromium, skip phone-link steps without a recorder, no false failure when only the stand-in is unusable)
- clean_wer: judge SNR on noise removal only (leveller and tone balance move gain and colour on purpose)
- vcam: wave 4 fixes (plist via xcodegen properties, v4l2 device permission, PipeWire property quoting, labelled Windows start errors)
- Keep golden files LF on Windows: .gitattributes plus CRLF-tolerant golden compares
- studio-video: Windows MP4 reader starts the clock at the first picture (encoder delays one frame)
- Nix: drop gst-vaapi (the va plugin is in gst-plugins-bad since GStreamer 1.28)
- Design: automated release pipeline (semver tags, all platforms, approval gates)
- Microsoft Store: product name SnapEye Studio reserved (9NP76PPPCS87); manifest display name matches; release notes
- macOS: bundle id com.blainemiller.snapeye, Glint-style build-dmg.sh with branded background, cask template
- Download page lists every platform with Soon/Available switches driven by docs/assets/downloads.json
- wave.sh: keep state per wave so several waves can be tracked
- Studio UI: header rows wrap and shrink on a phone; overflow check names the widest element (wave 2 fix)
- local-ci: only medium and higher zizmor findings fail the workflow lint stage
- Linux: webcam job uses the shared v4l2loopback installer
- fmt
- web: fix Firefox crop drag (native image drag cancelled pointer), stop waiting forever for a screen frame; tests probe whether the screen stand-in produces frames
- Linux: fix wave-2 failures (GTK deps in ci.yml, Nix on Rust 1.99, Arch !lto, Rocky smoke without Xvfb, Flatpak elfutils, v4l2 install)
- Linux: mock portal hands out a fresh screenshot per call; sway record script survives pipefail ls
- studio-follow: multi-window embedding match; audio e2e gates on safety; record wave audio numbers
- Fix one-app sound heap corruption (PROPVARIANT freed a stack blob) and load Vosk with its neighbouring DLLs
- studio-video: wave 2 fixes (finish the MP4 before reading it, first picture before its stamp, lavapipe single thread)
- Docs: record speech accuracy bar change and that real-speech accuracy is manual
- vcam: fix wave 2 failures (DLL build step, CMIOExtension plist key, v4l2loopback install, PipeWire diagnostics)
- studio-slides-out: rustfmt
- Speech: load libvosk.dll with its own folder on the search path; caption accuracy bar 0.5 for espeak voice
- studio-slides-out: Micros is a u64 alias (fixes the Windows-only compile error in the monitor window path)
- Android CI: pre-resolve dependencies with retries before the emulator (Maven 429)
- App drive: reference every GDI+ assembly for the pixel helper
- CI waves run as one combined workflow so a wave is one result and at most one email
- web-tests: ignore Chromium's in-incognito installability error (Playwright contexts are incognito)
- ProPresenter import: align zip features with studio-slides (9.9, deflate-flate2)
- zip 9 in studio-import-propresenter and studio-slides (RustSec advisories); refuse hostile archive entries
- studio-slides: zip 9.9 (RustSec), size caps, package-escape refusal, zip-slip/bomb/symlink tests for untrusted decks
- macOS: settings model gains captions block and clean_microphone to match the Rust golden
- Local CI script; refresh the golden file for the new settings fields (captions, clean_microphone)
- Fix two clippy lints on main (type complexity in AudioTap, chunks_exact in captions)
- gate: clean autopilot row wording
- studio-follow: workflow dispatch only (waves), gate rows pending wave
- ProPresenter import: fill Deck.report from the import report
- studio-follow: design note, gate rows, changelog
- studio-follow: ONNX Runtime sentence embedder (feature onnx), WordPiece tokenizer, real-model test and CI job, embedder-aware scoring
- Slides: stage runs ahead of the audience (lead, AdvanceTo, role layouts), import fidelity report, gate rows pending wave
- Slides: no bundled scripture (owner decision), detect song sections/repeats/scripture in imported slides, follow views, wave-only workflow
- studio-vcam: VirtualCamera is Send and only one can be on per process
- Studio: virtual camera hosted in the app (Controller, Windows camera fed from the program); Send wrapper for the camera handle, which also fixes quick_vcam's build
- studio-vcam: Controller (state, presses, UI item) for the Studio virtual camera card
- vcam: workflow is wave-only (workflow_dispatch), added to wave.sh, gate rows pending wave
- studio-vcam-mf: drive the media source directly like the Frame Server (always testable on Windows); CI step
- vcam: overlay API takes a struct (clippy), tests updated
- studio-vcam: Windows registration and ring folder tests
- vcam: quick-mode tray entry (screen plus webcam as a camera, Windows), overlay compositor with tests
- Gate rows and changelog for presentation mode
- Studio UI: virtual camera and microphone card; tests
- Slides as a compositor source: SlidesSource, lyrics-over-camera and luma-keyed deck tests through the compositor
- Studio: camera pictures, on-air, grades and scene recall wired each tick; auto layout rules and inputs set in the Rig; gate notes
- Studio UI: ProPresenter import report, layout_clear per scene; tests
- Studio video: remove autolayout (the rules are studio_auto::AutoLayout's now); gate row updated
- Studio video: VcamOutput, the virtual camera as an OutputSurface (feature vcam), tested through the ring
- Slides: clippy
- Slides: NDI output, SlidesSink engine for MIDI/Stream Deck/remote, monitor windows (Windows) with two-monitor CI job
- Slides: browser output Playwright test, demo server example
- Studio auto layout: guests join and leave at once, gallery paging, speaker enlarge with dwell, slot assignment through Studio::set_layout_slots; protocol doc
- Studio layouts: snap, auto_assign, per-tile luma key, zoom centre, unused slots
- vcam: design record (research, decisions, manual checklists), gate rows, changelog
- CleanRig: accept webloud as well as web_loud
- Studio UI: label the master's level box Glue
- vcam: macOS camera extension (CoreMediaIO), C reader library, cable detection, macOS CI job and owner checklist
- Camera items carry the camera's own dashboard (url, title, embeddable) for the UI fallback panel
- Studio: add cameras of every kind from the page (VISCA, ONVIF, brand, USB, digital zoom); camera factory enabled in the app with the OS credential store
- Studio layouts: editor presses (save, delete, assign, clear, cue layout), tiles and custom flag on layout items, scene_layout items, wire shape for tiles
- Studio video: re-render draws every on-air scene from scene_tiles_at (closes the layout transition gap), with a test
- studio-follow workflow: fix YAML
- Studio video: retire the parallel layout model; layouts are studio-core's, drawn from scene_tiles with tile highlights from TileLayer.speaking; auto layout now chooses studio-core layout ids and applies them to a Studio; goldens and tests moved onto it
- Studio layouts: tiles of any scene at a time from the edit list (outgoing scene of a transition in a re-render)
- Studio UI: Layouts tab (picker, hotkeys, motion, slot assignment, snapping editor with per-tile style, auto layout, cue layout action, program tiles, phone picker); tests
- studio-follow: audio end-to-end test (Vosk + espeak-ng), partial-word feeder, workflow
- vcam: Windows Media Foundation camera source DLL, readback example, feeder Windows mode, CI script and job
- Studio integration: protocol ids as a machine-checked list (camera and clean-up surfaces covered), a layout switched over the wire is drawn by the real compositor; gate rows pending wave
- ProPresenter import CI: dispatch-only, in the wave list; gate row pending wave
- Web: Browser gate rows (pending wave), crop robustness and pointer diagnostics, README notes
- Presentation mode: show control, outputs hub, stage/key feeds, browser output over WebSocket, Chromecast CASTV2 sender with simulated receiver, mDNS discovery, AirPlay research
- CI: studio-slides workflow (python-pptx fixtures, LibreOffice flatten, wasm32, Windows and macOS goldens)
- Live captions while recording on Windows: audio tap, snapeye-captions glue, CLI flags, tray app strip and settings, CI test
- ProPresenter import: map into studio-slides decks and songs, render tests through the slide engine
- studio-follow: song tracker, scripture parser, speech follower, autopilot controller, lead, replay, teleprompter, simulator and timeline/property tests
- studio-vcam: read-only ring, RingReader, Windows registration and MF virtual camera helper
- Studio video: scenes with studio-core layouts drawn from scene_tiles and re-rendered from tiles_at with styled tiles, speaking highlights, source thumbnails and on-air set for the camera rig; gate rows pending wave
- Camera factory: host-supplied transports (HTTPS, pinned certificates) via standard_with
- Studio: speaking events (tiles, edit list, autopilot), slides cue action and host cues, presentation overlay source
- Gate: clean-up rows pending wave, remove duplicated rows
- Gate: fix the IP cameras row (stray column) and mark it pending wave
- studio-clean: CleanRig control surface (cleanup state items and presses), protocol doc paragraph, tests
- Gate: Studio I/O rows say pending wave (tested locally only)
- ProPresenter import: format, drop slides feature until the slides crate is used
- Studio: ProPresenter library import (.pro, .pro6, bundles, playlists, folders) with import report
- Studio camera control glue: HTTPS HTTP client for vendor profiles with pinning, credential lookup from the secret store, cam_add arguments for added cameras, chunked replies
- Gate: audio, speech and caption rows say pending wave; note built-ins, ducking, masking, standby
- Gate rows for the Windows game capture work (pending wave)
- Android gate rows: pending wave (per-push CI is off)
- Linux gate rows: pending wave, with honest notes; shellcheck clean
- Studio: self-tuning clean-up hosted on the microphones and master in the app, with its surface (check boxes, strength, bypass, learn, freeze, loudness); tests
- Gate: markup and trim built, tests pending wave
- iOS gate rows: pending wave (green on d259513 before waves)
- vcam: Linux CI scripts and workflow (V4L2 readback, PipeWire node, virtual microphone round trip)
- studio-vcam: pump, Linux v4l2loopback/PipeWire sinks and pactl virtual mic, vcam-feed and vcam-verify tools
- Gate: camera and colour rows say pending wave (tested locally only)
- Studio video: layout engine (presets over named slots, assignment, snapping, tile styles drawn by the compositor, animated changes logged for the re-render, keyed presenter tile) and auto layout rules; golden and equality tests
- Android: icon with the teal glass lens pupil (new brand master)
- studio-clean: StereoCleanPlugin for stereo bus slots (linked dynamics and limiter), tested in the engine
- CI: build and test workflows run in waves instead of on every push; wave.sh and CI-WAVES.md (owner decision)
- Studio auto layout: derive Default
- Studio layouts: layout model with presets, motion as a pure function, project fields, rundown cue, presses and state, edit list v2 layout events, auto-layout rules, EDL comments and FCPXML markers (golden files), protocol doc
- Gate: NDI PTZ and ONVIF TLS transports now exist in studio-io; say so
- studio-audio-rt: stereo plugin slots on buses (linked master processing), ducking and masking wired into the engine
- Studio IP camera settings: vendor HTTP profiles (Axis, Reolink, Dahua, Hikvision, PTZOptics) as data with Basic/Digest/token sign-in, brand detection, per-vendor camera simulators, dashboard panel descriptor, cam_add/cam_remove presses; gate row and docs
- Studio control: route MIDI notes, Stream Deck keys and remote commands to the presentation engine; slides requests on /api/studio
- studio-vcam: frame ring (seqlock, overrun/underrun/format change), config, health, no-signal card, mirror/flip, YUV conversion, session, capability text
- Android: new brand icon (adaptive, themed, notification, Play 512) with a size test
- Studio UI: Autopilot panel, per-role stage views with lead and position marker, optional Bible and songbook files (nothing bundled); tests
- macOS: regenerate app icon from the teal-lens master; recording shown by a red dot badge on the menu bar mark
- iOS: regenerate icon set from the teal-lens master (square corners on every overlay, new dark gradient stops)
- Studio self-tuning audio clean-up: studio-clean DSP crate, metrics crate, tests, engine hosting, quick-mode microphone option, design doc and gate rows
- App icon: teal glass-lens pupil instead of a red one (owner preference); all sizes regenerated
- iOS: new brand icon set (any, dark, tinted) from the master SVGs, generator script, catalogue slot test
- macOS: brand app icon set and menu bar template images (recording state draws a red pupil), generator script and asset catalogue test
- Design and gate: virtual camera and virtual microphone (owner idea)
- New app icon: a viewfinder around an eye with a red record pupil; mono variant; all shipped sizes regenerated
- studio-slides: slide/song/scripture model, deterministic layout and text engine, PPTX/PDF/OpenLyrics importers, built-in public-domain scripture
- Studio: Studio::take_scene_changes hook (program and preview changes with origin), camera presses in the protocol doc, camera rig in the protocol drift tests
- Studio I/O: NDI PTZ and camera control through the NDI receiver (NdiPtzApi), SOAP transport with HTTPS and pinning for ONVIF control
- Design and gate: picture-in-picture and Zoom-style multi-view layouts (owner idea)
- Studio: camera control rig joins the app's surface and tick; page merges camera items from both surfaces
- Studio video: colour grades are stored with a recording (grades.json) so the re-render can reuse them
- Design and gate: formatting-preserving slide import and ProPresenter library import (owner idea)
- Studio camera control and colour matching: studio-camera (VISCA, ONVIF, NDI PTZ, UVC, smooth moves, presets, digital zoom, hardware-first match, Cameras surface), per-source colour stage in studio-video, simulators and known-error colour tests, docs and gate rows
- Design: presentation content is parsed from the user's own slides; nothing is bundled (owner decision)
- Design and gate: autopilot that follows singers and speakers; audience and stage views with a lead (owner idea)
- Remote: test that every script the Studio page imports is served
- Studio UI: optional Presentation tab (slides, songs and scripture, outputs, stage display, looks, livestream layer, phone clicker); busy state for camera discovery; tests
- cameras test: loopback latency may be 0 ms
- CameraManager: discovery and tests run in the background (the page keeps answering), health handle for other threads
- Design and gate: presentation mode (slides, songs, scripture, multi-screen, Chromecast, AirPlay) (owner idea)
- Studio UI tests: wait for the fader press instead of racing the re-render
- Per-app audio: keep the activation objects alive (heap corruption), traces; game mode drops to 30 fps without a GPU encoder
- Studio: network camera manager joins the app's surface; page reads its camera items
- studio-video: install onnxruntime from a hash-locked requirements file
- Changelog: Studio IP cameras
- Studio IP cameras: add-by-address with ONVIF read-back and first-picture timing, camera manager surface (discover, test, add, trust, remove) with logins only in the credential store, tested; gate row
- Studio IP cameras: ONVIF device information and stream address (WS-Security digest), HTTP client, trust-on-first-use certificate pinning, tested against a pretend camera
- studio-io: clippy fixes in discovery
- Studio IP cameras: WS-Discovery, SSDP and mDNS discovery merged into one list, tested against simulated responders
- Studio IP cameras: supervised camera source (reconnect, continuous timeline, health), H.264/H.265/MJPEG verified by decoding what arrives
- Studio UI: Cameras tab (PTZ, presets, per-camera controls, network cameras with test and trust, embedded camera page, colour matching with lock, scopes and drift) with tests
- Studio IP cameras: RTSP client (Digest/Basic, TCP interleaved and UDP, H.264/H.265/MJPEG depacketisers, health stats), test RTSP camera, certificate pinning, tested
- macOS gate: DMG dry run, MAS static checks, webcam paths and captions proven in CI run 47020351107
- studio-color: colour maths, CIEDE2000, white balance, curve/CDL fit, 3D LUT and .cube, scopes, chart locator and solver, MatchSession; synthetic multi-camera tests
- Studio integration: a directed recording's edit list matches the files it wrote (EDL and FCPXML), doc and surfaces agree both ways
- Studio: Record writes real media through the video engine, the director hears the mixer channels, heard phrases reach the autopilot (standby_heard); tests and CI
- studio-io: CameraDescriptor, the shared type for network cameras
- Studio I/O: NDI input thread with reconnect, macOS Keychain store, gate wording
- Studio UI: self-tuning clean-up check-box panel (feature toggles, strength, working meters, Learn, Freeze, Bypass, master loudness) with tests; keep focus handling from eating clicks
- Studio encode on Windows: Media Foundation H.264 and AAC encoders producing stream packets, selected first; end-to-end test parametrised by platform
- Design and gate: IP cameras with a web dashboard (owner idea)
- Studio: captions controls reach the real engine (burn-in layer, hide, delay, correct, rehearsal lines); page keeps typed text across polls; tests and gate
- studio-io: clippy fixes in the encoder code
- Studio encode: ProgramEncoder seam, ffmpeg software encoder (x264+AAC) with encoder selection, NV12/PCM helpers, capture-to-RTMP end-to-end test decoded back
- macOS: live captions (on-device recogniser, cue rules and SRT/VTT golden-tested against Rust), caption panel, gate rows
- Gate: say how the exports are checked
- Studio core: structural property tests for the EDL and FCPXML exports (continuity, well-formedness) over random edit lists
- studio-video: fix clippy repeat_vec_with_capacity in the neural input
- Web: microphone clean-up option (the browser's own noise, echo and level control), tested
- Linux: X11 on-screen picker (drag a region, point at a window), driven by real pointer events in CI
- Studio integration: a microphone through the real audio engine cuts the real compositor's picture
- Studio video: titles on air are recorded and replayed in the re-render, Latin-1/Greek/Hiragana glyphs for the built-in title renderer
- macOS: DMG build and verify scripts, manual release workflow (dry run without secrets), MAS static checks, live webcam overlay and camera-file test
- studio-audio-rt: built-in processor host and composite host, so clean-up DSP shares chains with VST3 slots
- Linux CI: Wayland recording on headless Sway with the wlroots portal; V4L2 camera via v4l2loopback (best effort)
- CI: studio-video and studio-onnx move to their own workflow so shared-CI cancellation cannot hide their results
- Design and gate: camera control (optical zoom, PTZ, exposure, white balance) and colour matching across cameras (owner idea)
- Design and gate: self-tuning audio clean-up as check boxes (owner idea)
- Web: fix title bar overflow on narrow screens, trace page state in test logs
- TESTING: what studio-video can only show on a real GPU or device
- Studio video: neural matter behind the Keyer contract (ONNX Runtime loaded at run time, feature onnx), pre/post-processing tests, model list with licence notes, studio-onnx CI job with a hand-built model
- Workflows: pin the Arch image, fix action version comments, scope auto-merge write permissions to its job
- Studio: Rig hosts the real video engine (GPU or software), autopilot and audio-rt mixer on a tick thread, started on open and stopped on close; chroma and mixer reach it; fix a PowerShell syntax error in windows-app.ps1
- Replay: --separate-tracks; game mode test measures the game's own work, not frames per second; per-app audio trace; docs
- gate: macOS intro wording
- macOS gate rows: tested (CI run 47011642770 green: core with live ScreenCaptureKit, app, sandbox entitlements, UI tests)
- Studio video: Engine::chroma_items and chroma_surface_press for the Surface wire format
- CI: CodeQL, Scorecard and the supply-chain scan run on pull requests and their schedules, not on every push to main (owner decision)
- Studio UI: chroma state and presses over the wire format; ?engine=http for the full page; tests
- Studio video: chroma key presses (on, set, preset, pick, keyer, external) and per-layer state for the Studio page, per-scene effects, external keyer wired through the engine; tests
- CI: one run per workflow and branch with at most one waiting
- macOS: Debug builds unsandboxed so UI tests can read the app's output
- Studio UI: chroma key and background removal controls per layer (eyedropper, tolerance, softness, despill, erode, feather, light wrap, garbage and holdout mattes, views, keyer choice) with tests
- Studio devices: midir and hidapi back ends (features), hardware-free smoke tests, CI job on all three OSes
- Studio WebRTC: phone/browser receiver (offer code, mailbox answer, H.264 and Opus out) and WHIP publisher on webrtc-rs, tested over loopback; gate rows updated
- Studio: Start menu shortcut and open-at-sign-in toggle; gate rows
- Studio: mixer joins the engine (mute, gain, levels) in the app and the adapter; wire-format tests
- Android: bubble test builds its lifecycle off the main thread
- Studio UI: captions panel (controls, live hearing line, program burn-in preview, corrections) with tests; boolean click args
- macOS: controls window opens at launch in UI-test mode (AppKit window), shared model
- Studio SRT output: MPEG-TS muxer (cross-checked with ffprobe on real x264/AAC), SRT publisher on the shared streaming supervisor, tests against a real SRT listener
- Studio video: light wrap, numeric matte-error tests on known-alpha synthetic frames, neural matter contract with a deterministic fake, licence notes; gate row
- Studio integration: control door reaches the audio engine's own mixer behind a lock
- Android: hands-free connecting through the computer's mailbox; gate notes
- Android: camera bubble over screen video (overlay permission, camera foreground type), emulator test
- studio-audio-rt: Engine::mixer_ref for the control surface's read side
- studio-video: Windows test for the screen as a capture source
- Studio integration: Autopilot split from the studio it drives, Projected/PilotSurface for engines behind a lock, mixer set_option checks the id before the value, studio-integration crate (protocol doc vs real parts, director into the real compositor, audio engine mixer)
- Studio video: chroma keyer (despill, erode, feather, garbage and holdout mattes, colour picker), external keyer hook over a pipe, tests and golden
- macOS: compositor geometry and pixel tests; gate row
- macOS: audio mixer (one mixed track), phone camera receiver (WebRTC), folder bookmark for the sandbox, release-gate rows and changelog
- iOS: RecordingWriter (shared by the broadcast extension, tested with synthetic media), real WebRTC loopback test, unit-test target; gate rows
- Design: CorridorKey is supported through the external-keyer hook only (owner decision)
- Studio: live caption tool on the real microphone (cpal), sidecar files on stop, CI smoke on the virtual microphone
- Studio video: stinger animations from PNG sequences (live and re-render), preview and independent sanctuary outputs through the engine, tests
- Studio: standby wired to the engine (duck mics, music bed, exact restore), StandbyListener for live audio, and a stricter near-miss rule (every word must resemble its phrase word: 'cut the seed' no longer matches 'cut the feed')
- Design and gate: chroma key and background removal; CorridorKey licence position
- studio-io captions: cues longer than two 608 lines become consecutive captions instead of losing words
- Studio captions in the stream: CEA-608 in H.264 SEI for stream and backup, resync after reconnect, sequenced caption POST outbox, tested against the local ingest
- Studio speech workflow also runs on caption changes
- Studio: live captions (open-speech Vosk recogniser with word times, caption session, sidecar writer, accuracy and timing e2e test, gate rows)
- Studio video: caption cues carry an id (provisional replaced by id), explicit line breaks honoured
- Studio video: caption layer (timed cues burned into the program and the delayed stream, wrap, safe areas, fade), captions.json with recordings, re-render with captions; golden and end-to-end tests
- Studio: studio-captions (cues, readable-caption rules, line breaking, provisional cues, WebVTT/SRT with golden files, delay buffer)
- studio-io: RTMPS over rustls with the system roots, TLS test ingest, address fallback
- Studio: phone page and /api/studio on the remote server, Windows CI for Studio mode, gate rows, changelog, UI design note
- Studio: window and lazily started engine in the tray app (Open Studio, --studio), protocol adapter for the page, wire-format tests
- CI: studio-ui job (Chromium against the fake engine, screens uploaded)
- Studio UI: switcher, scenes, titles, rundown, mixer, auto-director, standby, edit-list editor, stream and record, setup wizard, phone remote view; deterministic fake engine; Playwright tests
- Studio I/O: honest gate rows, licensing position for NDI, changelog
- Fix workspace resolution: cpal 0.16 (shares alsa-sys with midir; 0.18 conflicted on the alsa native library link)
- Studio video: release-gate rows, changelog and testing notes
- Linux CI: mock portal exposes lowercase version; clearer Sway checks
- Studio video: Windows glue (Media Foundation cameras, MP4 writer and reader, output windows) in snapeye-platform; capture-backed screen sources; output set; Windows tests
- Studio: WASAPI/CoreAudio/ALSA device backend (cpal, optional feature), capture tool, device CI job; plugin instances are Send; tests find class ids by name (byte order differs on Windows)
- Studio: gate rows and changelog for audio engine, VST3 host, speech, multitrack
- Studio control: composite surface, /api/studio protocol endpoint on the remote, MIDI mapping and router, Stream Deck protocol and glue, all tested with fakes
- Design and gate: live captioning (owner idea)
- macOS CI: fix workflow YAML (colon in a step name)
- macOS docs: RELEASING-MACOS.md, TESTING.md macOS section with the TCC research
- Android: Robolectric on API 35 only (one jar); gate rows and changelog
- Studio video: live engine, ISO recording with edit list and manifest, re-render through the compositor (equals live frame for frame), tests
- Studio: spoken standby/resume end-to-end test (Vosk, TTS clips, state machine) and its CI workflow with pinned downloads
- Studio: studio-speech (Vosk recogniser loaded at run time behind the studio-auto Recogniser interface, audio helpers)
- Studio phone sources: signalling mailbox on the remote server, token links on any page, phone.js connection code in Rust (checked against a browser-made code)
- macOS: live ScreenCaptureKit tests for CI, recording ends at stop time; drop get-task-allow check
- Apple CI: push runs no longer cancel each other
- App test: reference the loaded System.Drawing assembly
- CI: run the Studio engine tests as their own step on every OS
- macOS: offline video writer mode with bounded waits and a dropped-frame counter (fixes flaky frame count on slow runners)
- iOS UI tests: find tabs by label so iPad's floating bar and sidebar work
- VR: drop an unused field
- studio-io: stream keys in the OS credential store (Windows Credential Manager), redaction, key-free stream targets
- Browser client: Firefox/WebKit/Chromium e2e, PWA, a11y, mobile and visual suites; a11y fixes in the page
- VR recording: the eye is drawn at the texture's origin, so crop from there
- Studio video: program delay buffer (compressed segments, byte budget, shrink events, 30 s cap) with tests
- studio-io: RTMP publisher, local test ingest, streaming supervisor with backup recording and reconnect
- Studio: out-of-process VST3 hosting (worker, shared-memory audio, crash and hang isolation), chain state save/restore, tests against a real test plugin
- Studio: VST3 host (module loading, instance, state, scan) and a Rust-built test plugin (gain, tone, crasher)
- studio-video: clippy fix in tests
- Studio video: sources (test pattern, colour, image, scripted, show clock), simple title rasteriser, program renderer with live and edit-list plans; re-render equals live test
- Windows: replay buffer, game mode, one program's sound, encoder selection; tests for each and for the capture countdown
- SnapEyeKit: compare resolved paths in inbox test
- Linux packaging (deb, rpm, AppImage, Flatpak, AUR, Nix), CI install tests, release notes and gate rows
- macOS CI: TCC / ScreenCaptureKit probe job
- macOS CI: use the pinned upload-artifact SHA already in use
- macOS: SwiftUI menu bar app, ScreenCaptureKit capture, recorder, hotkeys, remote, project.yml, entitlements, UI tests, CI app job
- Studio video: wgpu compositor (layers, transforms, crop, opacity, luma and chroma key, cut/fade/dip/slide/wipe/stinger), model-checked tests, CI job on software adapters
- iOS: RELEASING-IOS.md, release gate rows, changelog
- Android CI: show what Robolectric was given when tests fail
- studio-io: test clippy fix
- studio-io: clippy clean
- Studio I/O: NDI input and output by run-time loading, with a fake NDI runtime test shim
- iOS app: SwiftUI phone camera (WebRTC), remote, capture (ReplayKit in-app + broadcast extension), UI tests, CI
- Android: release notes doc, signing setup, manual signed-build job (publishes nothing)
- studio-audio-rt: clippy as_chunks
- Android: instrumented tests (WebRTC loopback with the browser code format, MediaCodec recorder, gallery, app launch) and the emulator job
- Studio: studio-audio-rt engine (input and master plugin chains, program delay, multitrack recorder with overdub alignment); fix chain bypass latency
- Linux: tray app (tray or window fallback, installer, reveal), recording and app CI jobs, ~/Desktop fallback
- macOS: Swift core package (naming, settings, hotkeys, capture pipeline, video writer, remote server), golden tests shared with Rust, CI job
- Web: test the remote engine against the real snapeye-remote server (fake_controller example), run in CI
- Studio: wire protocol doc, release gate rows (engine logic only, rest stays unbuilt), changelog
- Web tests: shared phone-code golden vectors (offer/answer, compressed/plain, bad inputs) at tests/fixtures/phone-codes.json
- Android: camera, capture and about screens, QR scanning, store basics, icon; lint clean
- Studio: studio-audio crate (mixer graph, meters, soft clip, delay and latency compensation, plugin chain description and host trait with fakes)
- Trim: re-encoded clips start at their first kept picture; app tests drive the markup and trim windows; changelog
- SnapEyeKit: phone-code codec (deflate-raw), remote client, camera session, design tokens, tests; Apple CI with browser interop
- Linux: VR target unsupported in the recorder
- Linux recording (GStreamer pipeline, encoders, audio, webcam, portal ScreenCast), mp4 reader; ignore the automatic whole-screen monitor
- TESTING.md: how Linux is tested in CI
- Linux CI: mock desktop portal test and a headless Sway session
- Docs: VR row in the release gate, changelog, testing notes
- Tray and toolbar: VR eye capture and recording, shown only while SteamVR is running
- Markup and trim windows in the tray app: Rust commands, markup.html, trim.html, preview buttons; fmt
- Studio: studio-auto crate (voice activity, auto-director with look-ahead, keyword spotting, standby/resume state machine, fake recogniser, replay harness, property tests)
- Linux backend: the VR eye target is reported as unsupported there
- VR per-eye capture on Windows: SteamVR loader, mirror-texture feed, --vr for shot and record, fake openvr_api.dll and CI job
- VR per-eye capture: eye and hidden-area crop maths, test pattern, OpenVR ABI table checked against the vendored header
- Android: also resolve the API 35 Robolectric jar offline
- Android: Robolectric runs offline from a Gradle-resolved Android jar (CI download failed)
- Core logic for the replay buffer, encoder selection, game mode and one app's sound; capture countdown as a tested function
- Studio: studio-core crate (scenes, transitions, titles, rundown, edit list with EDL and FCPXML export, project file, state/press surface)
- Linux backend: X11 and Wayland stills, displays, windows, hotkeys, clipboard; CI on a real X server
- Trim: snapeye trim command, probe --length, CI job that records, cuts (copy and re-encode) and decodes the clips
- Trim: Media Foundation inspect and trim (keyframe copy, or decode from the keyframe and re-encode)
- Trim: planner chooses keyframe copy or re-encode, frame snapping, output names
- Markup: fix arrow head test
- Markup: annotation document, undo/redo and a deterministic rasteriser (arrow, rectangle, ellipse, text, highlight, pixelate, blur, crop)
- Android: remote screen with Compose tests against a fake SnapEye host; CI workflow
- Android: phone remote client, pairing and model with tests
- Android: Gradle project and the phone-camera code codec, proven against shared golden vectors
- Revert "Release 1.0.0"
- Design: Tauri stays on desktop; Swift on Apple devices, Kotlin and Compose on Android
- Browser client as an installable app shell (full window, panels, tab bar on phones, offline); native first, web second recorded in the design
- Browser client redesign: a workspace with a stage, a library and grouped settings
- Phone as a camera: WebRTC link and code, no server; used as the webcam and microphone in recordings
- Browser client (docs/app): screenshots with crop, recording with mic, webcam overlay and separate camera file, features shown only where the browser supports them
- Docs: site, README and security notes match what works; web-first plan and Studio-as-a-mode
- Document releasing; changelog
- Windows release workflow: x64 and ARM64 portable zips, unsigned MSIX and bundle for the Store, checksums, tag-driven GitHub release
- Raise MSRV to 1.92 (Tauri needs it); wait for the remote's port to close in the test
- Uninstall: pass the cleanup command line to cmd as written; retry Esc in the toolbar test
- Uninstall: run the folder cleanup from the temp folder without a console flag clash; name leftovers in the test
- App test: drive the remote with HttpClient so the 303 pairing reply can be read
- App test: click the toolbar's padding before Esc; read the 303 reply from the error; design: Studio is a mode of SnapEye
- App test: find windows by enumeration; print how long the settings window took
- Phone remote: a web page on the local network that drives the tray app
- App: embed the UI with custom-protocol so plain cargo builds work; log window errors; Studio cross-platform design
- Tray app (Tauri), per-user installer, webcam performance fixes, snapeye-cli rename
- Webcam overlay: camera capture, test-pattern camera, GPU-side overlay, separate full-resolution file
- Two audio tracks: list system first (the MP4 writer reverses stream order)
- probe: read audio from the reader whose output type was set; clippy clean
- probe: read audio buffers as bytes (not guaranteed aligned for f32)
- probe: skip empty audio buffers
- Tests wait for the recorder and overlay to be ready instead of guessing; fresh decoder per audio track
- Relicense to AGPL-3.0-or-later; probe wrap-around; microphone access message and CI consent; audio offset
- Audio optional by default; correct the virtual audio driver pin; video tests say --audio none
- Audio recording on Windows: system sound and microphone, kept on the recording clock
- Video recording on Windows: capture to H.264 MP4, record command and hotkey, probe tool
- Exclusive fullscreen: probe the game's window and refuse only when it is unreadable
- Exclusive-fullscreen detection with a clear error; native test window; script fixes
- HDR capture, on-screen picker, test game and synthetic input; CI scenarios
- CI: run Windows displays on the working branch
- CI: mixed DPI, 4K high-scale and HDR probe scenarios; per-display config scripts
- Windows gaps verified in CI; docs and site status updated
- selftest: probe the edge of a real display, not the desktop's bounding corner
- CI: correct CDS_NORESET flag so the second display actually moves
- CI: explicit exit codes; wait for the driver installer
- CI: multi-display scenarios via a pinned virtual display driver; 175% scale
- CI: set the display resolution before the scale (small modes only offer 100-125%)
- Add selftest, display scale reporting, and Windows display CI
- Fix CI: raise MSRV to 1.88, test the placeholder directly, strict Windows capture
- Windows stills backend: capture, output, hotkeys, CLI
- Site: keep meta descriptions within 160 characters, and check it
- Add marketing site, repo security tooling, and community files
- Scaffold SnapEye: core model, platform seam, CLI, docs, CI
