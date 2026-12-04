# Studio autopilot: follow the lyrics and the presenter (`studio-follow`)

Status: built and tested on synthetic and synthesised input; **not yet proven on a live service**.
Read "What was not tested" before relying on it. Spec: `design/STUDIO.md` ("Autopilot", "Presentation
mode"). Gate rows: `design/RELEASE-GATE.md`.

## What it is

`crates/studio-follow` is pure Rust with no I/O and builds for desktop, wasm32, iOS and Android (CI
checks all of them). A recogniser (Vosk now; whisper or a browser build later, behind the existing
engine interface) hands over recognised words with times and confidences; the crate turns them into
"where we are" and, when armed, slide changes. Nothing is sent anywhere and **nothing is bundled**:
all lyrics, verses and key points come from the user's own slides (`studio-slides` implements
`FollowTarget` / builds `SpeechSlide`s) or a reference text file the user adds.

| Module | Job |
|---|---|
| `text` | normalisation, phonetic skeleton, fuzzy word similarity (homophones, plurals, near misses) |
| `song` | **song follower**: a hidden Markov model over the words of the lyrics (all sections laid end to end) |
| `scripture` (module) | spoken and written reference citations, partial citations, ranges |
| `speech` | **speech follower**: spoken references, quoted verses, key points (lexical + phrase + optional embedding) with an order prior |
| `embed`, `onnx`, `wordpiece` | sentence embeddings: deterministic fake for CI, real model through ONNX Runtime (`--features onnx`) |
| `teleprompter` | smooth scrolling that follows a script or notes by the presenter's place |
| `controller` | **autopilot**: armed switch, safety gates, undo, manual override, `Status` for the UI |
| `lead` | stage-view lead and audience/program scheduling with the program delay |
| `replay` | replay test mode: transcript or audio through the tracker, returns where it would have advanced |
| `partial` | low-latency words from a recogniser's partial hypotheses |
| `sim` | error-injecting generators of recogniser output with known truth (used by the tests) |

### Song follower

States are the lyric words. Each recognised word is matched against every state with a tolerant
similarity. Transitions: stay (held notes, harmony duplicates), step on, skip 1-3 words (words lost to
the band), and **jumps** to the start of any line: cheaper to a section's first line and inside the
same song (repeat the chorus, back to the bridge, tag ending), costlier otherwise. A small floor
lets it re-acquire from anywhere (lost, or the song order changed). Extra words, fillers ("oh",
"yeah") and low-confidence words move it little. The committed place has hysteresis: the next line
needs probability mass held for two words, a jump needs more mass for four words, and **a move is
never made on prediction alone: the new line's words must actually have been heard**. A set of
songs is one target (groups), so it can re-acquire against the whole set.

### Speech follower

* **References**: "turn to John chapter three verse sixteen", "first Corinthians thirteen four through
  seven", digits, "one oh five", single-chapter books, partial ("verse twenty eight" continues the
  book and chapter). A reference waits for its numbers (0.9 s of silence or the next word) before it
  counts. If a prepared slide shows it, that slide is shown; **otherwise the reference is only
  reported**, no text is invented. With a user-added reference text file, the quoted passage text is attached.
* **Quoted verses** are matched from their words (inverted index, then local alignment) against the
  user's reference slides and reference text file.
* **Key points**: idf-weighted overlap of recent speech (half-life about 8 words) with each slide's
  text and notes, plus phrase alignment, plus (optional) sentence embeddings, times an order prior
  (next slide best, +2, back one, then far jumps costlier). An advance needs evidence above a
  threshold, a margin over the current slide, and two consecutive agreeing evaluations (three for a
  far jump), so tangents do not lose the place.

### Safety (the owner's principles), all in `controller`

* Armed/disarmed switch. Disarmed still tracks (the UI can show "where I think we are") but never moves anything.
* `Status` (serde) for operator and stage views: state, shown slide, believed slide and line,
  confidence, sensitivity, the last advance with its reason, undo deadline, last refusal reason.
* Per-event sensitivity (moves the confidence bars). A step of one slide needs at least the
  sensitivity-dependent confidence (0.45 default); two slides 0.75; more 0.9. Never twice within 0.7 s.
* Undo within 6 s restores the slide and pauses autopilot.
* A manual trigger always wins, pauses autopilot for 4 s, then autopilot resumes from the new place.
* Replay mode runs a recorded service and reports where it would have advanced.

### Lead (audience and stage views)

`LeadPlanner::stage` shows the next (and the one after) on the stage view when the time left in the
current slide, estimated from how long lines have been taking, is below the configured lead (or always).
`LeadPlanner::schedule` gives each output its due time: the room as soon as the words are recognised;
the program feed at the sung time when the slides are mixed in before the program delay buffer, or at
sung time plus the delay when they are layered on the already-delayed feed, never earlier than now.

## Measured results

### Timeline tests (CI, deterministic)

Transcript streams generated from known structures with injected errors (`sim.rs`). "Noisy" =
12% of words dropped, 12% substituted, 8% harmony-like duplicates, 5% inserted wrong words, 5%
"oh"s, and runs of low-confidence words. A slide change counts as *wrong* if it is not to the section
the performers are actually in.

| Scenario | Slide changes | Wrong | Missed | Slowest advance after the first word of the section |
|---|---|---|---|---|
| Song in order, noisy (40 runs) | 240 | 0 | 0 | 4.2 s |
| Chorus repeated, noisy (30 runs) | 180 | 2 | 2 | 2.4 s |
| Verse skipped, noisy (30 runs) | 120 | 1 | 0 | 5.7 s |
| Bridge sung before verse 2, noisy (30 runs) | 150 | 4 | 1 | 7.9 s |
| Set of two songs, in order / second song first (20 runs each) | 180 / 180 | 0 / 1 | 0 / 0 | 2.0 s / 4.8 s |
| Heavy errors (35% dropped, 30% wrong, low confidence), 30 runs | n/a | 0 of 168 advances | | |
| Lost start (singing begins at the bridge) | | reacquired after 1.0 s | | |
| 25 s presenter tangent mid-song | | 0 wrong, 0 missed | | |
| Random words at low confidence (100 x 120 words) | | at most 30 advances in total (asserted) | | |

Talk-style (key points, 25 runs each, 6 slides, presenter keeps 55% of slide words, 10% dropped, 8% wrong):
in order 0 wrong / 0 missed, mean delay 6.0 s (max 10.3 s); skipping a slide 0 / 0, 6.0 s; going back
0 / 0, 6.4 s; with a 25-word tangent before each slide 0 / 0, 2.6 s; with the fake embedder 0 / 0, 8.0 s.
These delays are long on purpose: the follower waits for enough spoken content to be sure.

Reference citations: a table of about 90 spoken and written forms (the parser knows all 66 books and
common abbreviations; the table exercises about 50 of them, plus numbered books, ranges, single-chapter
books, Psalms in several spoken forms) and 12 sentences that must not parse (mark my words, "I have a job for you").

### Audio end-to-end (CI, real recogniser)

Measured in wave run 47044454001 (commit 082c3e0; Vosk small en-us, espeak-ng synthetic clips). The
clips are synthetic speech, not people, so treat these as a floor on plumbing, not a forecast.

| Clip | Word error | Slide changes | Right | Wrong | Missed | Mean delay |
|---|---|---|---|---|---|---|
| Spoken talk (key points, reference) | 48% | 6 | 4 | 0 | 2 | 4.6 s |
| Sung-like, in order | 27% | 6 | 5 | 0 | 1 | 2.7 s |
| Sung-like + band noise + pitched harmony (12 dB) | over 100% (insertions) | 6 | 0 | 0 | 6 | none |
| Sung-like, chorus repeated, verse 2 skipped | 28% | 4 | 1 | 0 | 3 | 2.4 s |

Reading it honestly: nothing advanced wrongly in any row, but on the harmony-plus-noise clip the
recogniser produced more junk words than were sung and autopilot stayed put, and the repeated-chorus
clip lagged. The CI test therefore gates on no wrong advances everywhere and on progress only for the
clean in-order clip. Real singing over a PA is expected to behave worse than the clean row and a
band worse still; the manual check list below is the real test.

## What was not tested (the owner's manual check list)

Everything below needs a real service. None of it is covered by CI.

1. **Real singing.** The "sung-like" audio is a robotic voice reading lyrics slowly at varying pitch.
   Real singing has vibrato, held and elided syllables, melismas and different vowels, which hurts
   recognition much more. Expect the real word accuracy to be lower than in the table.
2. **PA bleed and the band.** Vocal microphones pick up the PA, drums and guitars. The test adds
   low-passed noise and a pitch-shifted delayed copy, which is not the same as a room. Clean
   per-vocal feeds from `studio-dsp` help; verify with the band at full volume.
3. **Room and microphones.** Reverb, handheld versus headset, distance, feedback suppression.
4. **Accents, other languages, names.** Only the small US English Vosk model with an English
   synthetic voice was run. Other languages need their own models and have not been tried.
5. **Real arrangements.** Songs that repeat lines many times, lines the leader improvises, "spontaneous"
   live music, medleys with key changes, call-and-response with the audience singing louder than the lead.
6. **Real talks.** A presenter who ignores the slides, speaks very fast, or uses unrelated words for a point.
7. **Latency in the real chain.** Recogniser latency is measured on file-fed audio, not a live device pipeline
   with the program delay.
8. **Operator use.** Whether the sensitivity default, 4 s manual pause and 6 s undo window feel right.

Suggested manual check: record two Sundays' vocal microphones, run `replay_audio` over them with the real
deck, and compare the advances to what the operator did. Set sensitivity per event and keep autopilot
disarmed (tracking only) the first time.

## Datasets and models considered

* **Sung lyric datasets** (searched 2026-12-02; licences read from search snippets only, confirm on each
  host page before use): vocadito (CC BY 4.0, 40 short solo vocals in 7 languages, little English),
  SingStyle111 (CC BY 4.0, multilingual, phrase-aligned lyrics). English-lyric sets rejected for
  licence: CLIP lyric intelligibility (CC BY-SA 4.0), MUSDB18 lyrics extension (CC BY-NC-SA 4.0), CSD
  Children's Song Dataset (CC BY-NC-SA 4.0). No CC0 English sung-lyrics set was found. **None is
  used yet**; CI uses synthesised sung-like audio, so this gap is stated rather than hidden. A
  vocadito-based check of English excerpts is the obvious next step.
* **Open singing-voice synthesis** was not integrated; espeak-ng only approximates singing.
* **Embedding model**: all-MiniLM-L6-v2 (Apache-2.0) through ONNX Runtime (MIT), downloaded by the user
  and by the `follow-onnx` CI job against pinned SHA-256 sums; never bundled. The default without it is a
  deterministic hashed bag-of-words embedder (no meaning, only overlap).
* **Test audio**: espeak-ng (GPL-3.0) runs as a separate program in CI only; nothing of it is linked or shipped.

## Joined to the slides (`studio-pilot`)

`ShowPilot` owns a slides `Show` and an `Autopilot`. Words go in; slide changes come out as
`AdvanceTo` (the stage runs ahead by the configured lead, the audience follows). Any operator action
that moves the show (next, previous, goto, rundown) is a manual override: autopilot pauses, then
resumes from where the operator put the show. Undo shows the previous slide again at once. Song
lyrics, reference citations and key points come from the deck's own slides and notes (via
`studio_slides::detect`), quoted text from a reference text file the user added. The window drives it with
JSON (`arm`, `disarm`, `sensitivity`, `undo`) and reads the status back. Tested with simulated
singing and speech through a real `Show` (`crates/studio-pilot/tests/pilot.rs`). Still to do in
the Studio window itself (owned by `se-studio-ui`): the arm switch, position and confidence display,
undo button and sensitivity control, calling these functions.

### The engine host and the protocol

`PilotHost` (in `studio-pilot`) is what the Studio engine owns: the loaded slides (a long-running
`Show`), the autopilot and a recogniser that exists only while autopilot is armed. Arming starts the
recogniser (and, on Windows, opens the microphone from the engine's tick thread); disarming stops both,
so nothing is listened to while it is off. `PilotSurface` puts it on the Studio protocol, so the window
and the phone remote drive it:

| Press id | Argument | What it does |
|---|---|---|
| `follow_load` | `{mode: "songs"|"speech", slides: [{id, group, lines[], notes}], reference? , lead_ms?, script?}` | load the slides to follow |
| `follow_arm` | `true`, `false` or none (toggle) | start/stop listening and following; refused with a reason when no slides or no speech model |
| `follow_undo` | none | take back the last automatic move |
| `follow_sensitivity` | 0..1 (also `set_option`) | move sooner or wait for more certainty |
| `slides_next`, `slides_prev`, `slides_action` | a slides `Action` | operator triggers; autopilot pauses and resumes |

State: one item `{kind: "follow", state: off|armed|paused, listening, shown, stage, audienceInMs, believed, confidence, sensitivity, undoUntilMs, lastMove, refusal, heardWords, error}`.
The speech engine installs itself: `follow_install` downloads the official Vosk library (v0.3.45, Windows x64 and Linux x64) and the small English model from their release URLs, checks each against a SHA-256 pinned in `studio-pilot/src/installer.rs`, then unpacks into the app's own data folder (`%LOCALAPPDATA%\\SnapEye\\speech`, `~/.local/share/SnapEye/speech`); progress is the `install` object in the follow item (`phase` idle/downloading/verifying/unpacking/ready/failed, `item`, `done`, `total`, `error`) and `canInstall` / `hasModel` say what to show. A mismatch deletes the download and installs nothing; archives that try to leave their folder are refused; plain http is refused outside tests. Downloading is done by the system `curl`. `SNAPEYE_VOSK_LIB` and `SNAPEYE_VOSK_MODEL` still override it for a user who has their own.
Tested: scripted-listener tests through the protocol (everywhere), and recorded WAV clips through the real Vosk model inside the host (`studio-pilot/tests/live_loop.rs`, in the audio CI job).
Linux microphone: a recorder program (`parec`, else `pw-record`, else `arecord`, or `SNAPEYE_RECORDER`) read as raw 16 kHz audio, so the app links no sound library; tested with a fake recorder everywhere and with PipeWire and a virtual microphone in the `follow-linux-mic` job (not yet run in a wave). Not built: macOS in the app (Studio is Windows and Linux for now); other CPU architectures for the installer (the official library is x86-64 here); the window controls (`se-studio-ui`).

### External speech (iOS, Mac App Store)

Apple apps may not download and load a recogniser, so the host recognises speech itself (Apple's
on-device speech) and sends words. `follow_external_speech` with `{"on": true}` makes arming need no
model, hides the installer (`canInstall: false`, `speech: "external"`) and keeps `listening` false (no
PCM microphone is opened here). `follow_words` with `{"words":[{"text","start_ms","end_ms","confidence","final"}], "at_ms"?}`
feeds them: times are on the show clock in ms, or relative to `at_ms` when it is given; `final: false`
words are a partial hypothesis (passed on as they stabilise, as Vosk partials are), `final: true` ends the
phrase. Words are ignored unless autopilot is armed. Tested through the protocol with scripted words.
