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
