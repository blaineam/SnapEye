# Release gate

Owner rule (2026-12-02): **nothing is released (no tag, no GitHub release, no store submission, no
"available" wording on the site) until every feature below is built and has test coverage, on every
platform.** This file is the single checklist. Each worker keeps its own rows current in the same
commit that lands the work. A row is only "tested" when a test runs in CI and would fail if the
feature broke; a manual check does not count. Where free CI cannot exercise a feature (a real GPU
encoder, a headset), say exactly what is tested instead (the selection logic and fallback, a fake
device) and what remains manual, so the owner can decide.

Legend: Built = works in the app. Tested = covered by a CI test. `-` = not started.

## Capture app: Windows

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Full screen, window, region capture; scaling, multi-monitor, HDR | yes | yes | |
| Global hotkeys | yes | yes | |
| Save to Desktop or folder; PNG, JPEG, WebP; Apple-style names | yes | yes | |
| Copy to the clipboard | yes | yes | CI reads the picture back from the clipboard |
| Capture countdown | yes | - | add a test |
| Preview after capture | yes | yes | |
| Annotation (markup) of screenshots | - | - | |
| Video trimming | - | - | |
| Screen video, 60 fps | yes | yes | |
| System audio and microphone, A/V sync, separate tracks | yes | yes | |
| Per-app audio | - | - | WASAPI process loopback |
| Webcam overlay and separate full-resolution camera file | yes | partly | real Media Foundation webcam path is only tested with the test camera |
| Hardware encoding (NVENC, AMD, Intel) | yes | partly | CI tests the software encoder; test selection and fallback logic |
| Efficient game capture: measured overhead, no hooks | partly | - | add a frame-time overhead test against the test game |
| Game mode | - | - | |
| Replay buffer (save the last N seconds) | - | - | |
| VR per-eye lens-corrected capture (SteamVR) | yes | partly | `--vr left\|right\|both` for shots and recordings, and tray and toolbar entries shown only while SteamVR runs. CI loads a fake `openvr_api.dll` (built from Valve's own header) that serves a different moving picture per eye and checks every screenshot and recording against it, plus the friendly errors for no SteamVR, not running, no headset. **Manual, needs a real headset:** that SteamVR's own mirror texture has the picture, orientation and colour format the fake assumes (including the hidden-area mesh's up/down direction, which decides the crop), and where a user's `openvr_api.dll` lives. Run `snapeye shot --vr both` once on a headset before release. |
| Live captions in quick mode (a caption overlay while recording, and an SRT/WebVTT file saved beside the video) | partly | partly | Built: the caption engine (`studio-captions`: cues from partial and final recognitions, 42-character two-line boxes, 17 characters per second reading speed, 1 to 7 s on screen, WebVTT and SRT with golden files, sidecar writer beside a recording) and the open-speech Vosk recogniser (`studio-speech`), local only. Unbuilt: the floating caption window, hooking the microphone and the recorder in on Windows. Measured in CI by the `Studio speech` workflow once it runs: word accuracy at least 70% and cue timing on TTS clips; real voices and rooms are manual |
| Tray app, toolbar, settings, installer and uninstaller | yes | yes | |
| Phone remote | yes | yes | |
| Portable zip and MSIX packaging | yes | yes | release workflow dry run |
| Microsoft Store listing submitted and certified | - | - | needs the owner's name reservation |

## Linux (SteamOS, Ubuntu, Debian, Raspberry Pi OS, Fedora, Rocky, Arch and others)

CI is `.github/workflows/linux.yml` (code on real X11 and Wayland sessions, x86-64 and arm64) and
`linux-packages.yml` (packages installed in clean containers). `design/TESTING.md` says what each
test proves; "Tested" below is only set once those jobs are green.

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Stills on X11: screen, window, region, displays, window list | yes | - | real Xvfb with two RandR monitors |
| Stills on Wayland: portal Screenshot, `grim` on wlroots | yes | - | mock portal and headless Sway in CI. Not covered: the GNOME (Mutter) and KDE (KWin) portal backends and their permission dialogs; single-window capture does not exist on Wayland (region and screen do) |
| Clipboard (X11 `xclip`, Wayland `wl-copy`, in-process fallback) | yes | - | read back with `xclip` and `wl-paste` in CI. GNOME Mutter's clipboard rules are untested |
| Region picker overlay (drag a rectangle) | - | - | Linux has `snapeye-cli shot --region` and the tray app's capture area; an X11 overlay like Windows' is not written |
| Global shortcuts: X11 grabs, GlobalShortcuts portal, bind-this-command fallback | yes | - | X11 with synthetic key events and portal protocol with a mock in CI. Not covered: a real GNOME 48 or Plasma portal |
| Video: H.264 via GStreamer (VA-API, V4L2, x264, OpenH264), 30 fps cap on low-power CPUs | yes | - | X11 in CI. Wayland records through the portal's ScreenCast and PipeWire, which CI runs on headless Sway. Not covered: a real GPU encoder, a Raspberry Pi 5, a Steam Deck |
| System audio and microphone (PipeWire/PulseAudio), mixed or separate tracks, A/V sync | yes | - | real PipeWire with two virtual cards in CI; the audio offset setting is not supported |
| Webcam overlay and separate file (V4L2) | yes | - | CI uses GStreamer's test pattern as the camera; the V4L2 device path is not exercised without hardware |
| Tray app (StatusNotifier tray; a normal window on desktops without one), settings, installer | yes | - | CI starts the real app on Xvfb with a fake tray host and without one |
| Phone remote | yes | - | shared with Windows |
| Packages: .deb, .rpm, AppImage, Flatpak, AUR PKGBUILD, Nix flake | yes | - | installed in clean containers in CI; Rocky 9 is Flatpak-only (see `RELEASING-LINUX.md`) |

## macOS (native Swift, `apple/macOS`)

CI is `.github/workflows/macos.yml` on hosted macOS runners, where Screen Recording is pre-granted
(`design/TESTING.md`). "Tested" is only set once those jobs are green for the current code; until then it
says `pending CI`.

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Stills: screen, region, window (system picker), HDR as SDR | yes | pending CI | real ScreenCaptureKit stills in CI for screen and region; the window picker is a system UI and is not driven in CI |
| Save to Desktop / folder / clipboard; PNG, JPEG; Apple-style unique names; countdown; preview thumbnail | yes | pending CI | fake source for pixels and names, UI test for the app flow. WebP: built only where ImageIO can encode it (reported, never faked). The thumbnail window itself is not asserted |
| Video up to 60 fps, hardware HEVC/H.264, MP4 | yes | pending CI | production writer on synthetic frames read back (size, frames, codec, duration) plus a real 2.5 s recording in CI |
| System audio, microphone, mixed into one track or separate tracks, A/V sync | yes | pending CI | timeline/mixer maths and file-level A/V offset tested on synthetic audio; the runner has no microphone, so the microphone path is manual |
| Webcam overlay and separate full-resolution camera file | yes | pending CI | compositor geometry and pixels tested with a synthetic camera frame; the camera file writer is the tested video writer. The runner has no camera, so AVCapture device capture is manual |
| Phone camera receiver (WebRTC, same code format as `phone.js`) | yes | - | app code builds; shared code format is covered by SnapEyeKit golden tests. No CI test drives a connection |
| Phone remote server (Network.framework, cookie auth, `X-SnapEye`, off by default) | yes | pending CI | rules and a real loopback socket round trip |
| Menu bar app, settings, launch at login (SMAppService), global shortcuts (Carbon) | yes | pending CI | UI test drives the real app on a fake source. Hotkey delivery and launch at login are not exercised in CI |
| Shared logic equals the Rust core (naming, hotkeys, settings JSON, audio maths) | yes | pending CI | one golden file asserted by Rust and Swift |
| Mac App Store build: sandbox, entitlements, privacy manifest | yes | pending CI | CI builds Release sandboxed and fails if an entitlement is missing. Not uploaded or reviewed; icon artwork is a placeholder (`RELEASING-MACOS.md`) |
| Notarised DMG for GitHub | - | - | steps written in `RELEASING-MACOS.md`; needs the owner's Developer ID and notary profile, not run |

## Phones and tablets (native)

| Feature | Built | Tested | Notes |
|---|---|---|---|
| iOS and iPadOS app: phone camera (WebRTC answer, QR scan, copy/share/QR of the answer code, flip, mic, dim) | yes | partly | codec and session logic tested (golden codes shared with the browser and Android, both directions); a real WebRTC connection (offer, answer code, ICE, DTLS, video frames received) is tested in-process on the simulator with generated frames; the UI flow is tested on iPhone and iPad simulators. Not in CI: a physical camera and microphone (runners have none), and a connection to the real Windows app or a browser |
| iOS and iPadOS app: phone remote (scan or paste, buttons from `/api/state`, press) | yes | yes | client tested against a fake server with the real auth rules; simulator UI test pairs, presses and unpairs |
| iOS and iPadOS app: capture (in-app ReplayKit recording with mic and camera bubble, whole-screen broadcast extension, screenshots to Photos, iPad shortcuts and pointer) | yes | partly | the recording writer the extension uses is tested with synthetic frames and audio (playable .mov, H.264 video plus app sound and microphone as separate tracks, size and duration), as are file naming and the hand-over folder; simulator UI test reaches the screen. ReplayKit itself and the system broadcast picker cannot run on a CI simulator, and saving to Photos needs a permission prompt, so those stay manual |
| iOS and iPadOS app: App Store basics (icon, privacy manifest, usage strings, release doc) | yes | - | `design/RELEASING-IOS.md`; nothing submitted |
| Android app: phone camera (WebRTC, foreground service, code format shared with the browser) | yes | partly | CI: golden vectors both ways with the browser client; emulator test runs the real WebRTC stack (offer code in, answer code out, frames arrive) with a generated picture. Hands-free connecting through the computer's mailbox (`/api/signal`, link with `&s=<id>`) is built and tested against a fake host; the Windows/Studio side must put `&s=` in its link. Manual: real camera/microphone, a locked screen on a real phone, reconnect after Wi-Fi loss (a lost link needs a new offer from the computer) |
| Android app: remote control (pair by QR or link, buttons, press) | yes | yes | Fake host that follows `snapeye-remote`; Compose UI tests; QR reading |
| Android app: screen capture (MediaProjection, MediaCodec, screenshots to the gallery) | yes | partly | CI tests the encoder (video, video with audio sync), gallery saving and names, frame to picture. The camera bubble (round overlay window, appears in the recording) is tested for permission gating and show/hide, not for pixels. Manual: the system consent dialog, a real recording with the bubble, system (playback) audio, which is not built (screen and microphone only) |
| Android app: store basics (id, adaptive icon, rationale screens, privacy text, signing job) | yes | partly | Signing job runs only by hand with the owner's secrets (`design/RELEASING-ANDROID.md`); no listing made |

## Browser client

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Screenshots, crop, recording, webcam overlay, separate file | yes | yes | Chromium only today; add Firefox and WebKit |
| Phone as a camera (link and code) | yes | yes | |
| Installable, offline | yes | - | add a test |

## Studio mode

Studio's engine logic is built as pure crates (`studio-core`, `studio-auto`, `studio-audio`; the
"engine rows" below) and tested in CI on Windows, macOS and Linux, and built for WebAssembly, iOS
and Android. **None of it is usable by a person yet:** the compositor, device input, the Studio
window, NDI, a VST3 host, recording and streaming are unbuilt, so Built stays `partly` or `-`.

| Feature | Built | Tested | Notes |
|---|---|---|---|
| Chroma key and background removal: built-in keyer (despill, edge, garbage mattes), optional neural matting with a permissive model, external-keyer hook | partly | partly | Layer 1 built and tested: the keyer in the compositor (chroma-space matte with tolerance and softness, despill, erode and feather up to 6 px, garbage and holdout boxes, light wrap, colour-picker helper), live and in the re-render. Tested on software adapters against an independent model, golden images, and numeric matte error on synthetic green-screen frames with known alpha (hair-like one-pixel lines, soft edges, a half-transparent veil, spilled skin; thresholds in `tests/chroma_matte.rs`). Layer 3 built and tested: the external-keyer pipe hook against a real child process. Layer 2: the `Keyer` contract and a deterministic fake are tested; the ONNX Runtime matter is NOT built (needs the model chosen: licence notes in `neural.rs`, MODNet Apache-2.0 and BackgroundMattingV2 MIT found from search results only, weights terms and RVM's GPL-3.0 unverified, pinned LICENSE files to be read before choosing), and cannot run in CI without a model download. Unbuilt: the Studio window controls. Manual: quality on real green screens and real hair. CorridorKey is never bundled or linked; only through the hook, installed by the user under its own terms|
| Sources and scenes, switcher, transitions, titles | partly | partly | Video engine (`studio-video`): wgpu compositor (layers, transform, rotation, crop, mirror, opacity, picture-in-picture) with cut, fade, dip, slide, wipe and stinger, checked pixel by pixel against `studio-core`'s own transition maths on lavapipe, WARP and Metal in CI; program renderer for a live `Studio` and for an edit list; simple built-in title renderer (bitmap font, ASCII only); sources: test pattern, colour, still image, screen/window/region through the capture backends, Media Foundation cameras and capture cards (Windows; the built-in test camera is what CI runs); output windows (program, preview, sanctuary) with a Windows window. Stingers play from a PNG sequence (PNG carries alpha) through the engine and the re-render; program, preview and sanctuary outputs show different scenes (sanctuary independent of the program). Unbuilt: HTML/CSS title rendering, stingers from a video file with alpha, camera/capture-card sources on Linux and macOS, the Studio window. Manual: a real capture card and real cameras, a second monitor
| Luma key, cues and rundown | partly | partly | Luma key (black or white to transparent, soft edge) and chroma key on the GPU, tested against the `studio-core` key maths including the soft edge, and a slides-over-camera scene. Rundown engine as before. Unbuilt: keyboard/MIDI cue input
| Mixer and VST3 plugin hosting | partly | partly | Built: the engine (`studio-audio-rt`: per-input and per-bus plugin chains, mixer, latency compensation, program delay, recorder) and a VST3 host (`studio-vst3`: module loading, scanning, state save and restore, each plugin in its own worker process with shared-memory audio and crash and hang isolation: a dead plugin is bypassed and reported). Tested against a real VST3 binary built from this repo (`studio-vst3-testplugin`: gain with latency, tone, crashes on demand): load, chain order, bypass, state restore, latency, crash and hang. Plugins are mono per channel; no plugin editor windows or parameter automation yet. Unbuilt: the audio-device backend (WASAPI), AUv3. Manual: Sonible and other commercial plugins (never bundled)
| ISO recording, edit list, editor, FCPXML and EDL export | partly | partly | Built: ISO recording (each source to its own file at its own size and rate, the program to another, `edit-list.json` and `iso.json` beside them) and the re-render, which draws the edit list over the ISO files through the same program renderer as the live show; tests prove the re-render equals the live program frame for frame (lossless sinks) and that an edited list changes the mix. Windows writes and reads real H.264 MP4 through Media Foundation (hardware encoder when present; CI has the software one) and compares a real re-render with the live picture by PSNR. The edit list and exports as before. Unbuilt: the editor window, titles in the edit list (a re-render has no titles yet), audio in the ISO files (the audio recorder writes its own), MP4 recording on Linux and macOS. Manual: opening the exports in Resolve, Premiere and Final Cut
| NDI in and out | partly | partly | `studio-io::ndi`: the NDI runtime is loaded at run time (never linked or bundled), a friendly "not installed" state, source discovery, receive with sender timestamps (video as BGRA, planar float audio), send of the program. CI runs it against a fake `Processing.NDI.Lib` built from the public header's function table (known pattern in, recorded frames out, start-up failure, missing entry point). **Not exercised:** the real NDI runtime (not installed on runners; its licence is the user's to accept), real NDI sources on a network, NDI groups and failover, getting frames into the compositor and the program out of it (the Studio wiring is unbuilt) |
| Auto-director with look-ahead delay | partly | partly | Engine: voice-activity detection, the director (minimum shot, cool-down, wide on crosstalk or silence, least-recently-used, manual override, pace), replay harness and property tests. Audio half built: `ProgramDelay` (0 to 30 s, stereo) in `studio-audio-rt`, tested so a beep stays exactly on its flash when video is delayed by the same seconds. Video half built: the program delay buffer (5 to 30 s, compressed segments, byte budget, shrink events), tested for exact timing, no lost or repeated frames and the memory bound. The compressing codec is a lossless software one; the hardware H.264 segment codec is unbuilt, so on a real 1080p camera the budget will shorten the delay. Unbuilt: live microphone input |
| Standby and resume by spoken keyword | partly | partly | Engine: grammar and phrase matching with attention word and thresholds, cancel window, standby/resume state machine. Built: `studio-speech`, a Vosk recogniser (Apache-2.0, loaded at run time with a model the user downloads, grammar-limited, no pretrained wake-word model). Tested in CI (`Studio speech` workflow, Windows and Linux) with offline text-to-speech clips of the phrases, near misses and background talk, and a whole-service standby and resume run. Unbuilt: live microphone input into it, the standby scene, ducking and music bed wiring. Accuracy on real voices and rooms is manual
| Live captioning: captions burned into the program, WebVTT/SRT sidecar, and sent to YouTube as caption data | partly | partly | Video half built (`studio-video` caption layer): timed cues drawn as styled text on a plate (bitmap font, ASCII only), word wrap, position, safe margins, fade in and out, shifted by the program delay for the stream output, written to `captions.json` with each recording and applied again in a re-render. Golden images, the delay shift and a recording of a known track are tested. Speech half built (`studio-captions`, `studio-speech`): cues from the local recogniser with provisional-then-final replacement by id, readable-caption rules, WebVTT and SRT with golden files, a sidecar writer, a `CueBuffer` that shifts to the program delay; speech accuracy and timing are tested on TTS clips in the `Studio speech` workflow once it has run. Unbuilt: wiring the live microphone to the compositor, caption data to YouTube, non-Latin text (needs the HTML/CSS title renderer) **Caption data in the stream (`studio-io`):** cues (`studio_captions::Cue`, final ones only, already shifted to the program clock) become CEA-608 CC1 pop-on captions (two 32-column lines, loaded ahead so they appear at the cue start, back-to-back cues swap without a clear) carried as CEA-708 `cc_data` in an H.264 SEI message, added to every frame of the stream and of the local backup. CI streams to the in-repo RTMP ingest, parses the captions back out of the received access units with a 608 decoder and checks every caption appears in order; with a connection cut mid-caption, the backup holds each caption exactly once and the resumed stream re-sends the caption that should be on screen (the cue on screen at the cut is shown whole after reconnect, nothing garbled or repeated). YouTube's HTTP caption POST has a sequenced, retry-safe outbox tested against a local server (failed, hung-up and lost-reply cases keep one batch and one sequence number until accepted), **but YouTube does not publish the POST layout** (the help and HLS pages only say captions can be POSTed to a signed ingestion URL, and give the format to caption vendors by form), so the body format is a commonly implemented guess, unverified. **Not verified:** that YouTube honours embedded 608 on RTMP ingest (its pages document "Embedded 608/708" and one caption track, and are silent on RTMP), a real YouTube stream showing captions, the 608 character set is Latin only (other languages need the POST path or 708 service windows, unbuilt), the 30 or 60 s broadcast delay YouTube suggests for POSTed captions is the user's setting |
| Multitrack music recording | partly | partly | Built: one WAV per input (32-bit float), all started on the same block so tracks share a zero point, dry or post-plugin monitoring, overdub alignment by skipping the device's round-trip latency, writes on a separate thread. Tested with generated tones. Unbuilt: FLAC, the audio-device backend, the test against the virtual audio driver in CI
| RTMP, SRT and WHIP streaming (YouTube), local backup | partly | partly | `studio-io`: an RTMP publisher (handshake, chunking, AMF, H.264/AAC), a supervisor that writes the local backup first (crash-tolerant FLV) then streams, drops non-key video when the network lags, reconnects with backoff, re-announces and resumes on a keyframe, and stops with a plain message on a refused key. Stream keys live in the OS credential store (Windows Credential Manager; the real round trip runs on the Windows runner), never in settings, project files or logs. CI streams to an in-repo RTMP ingest and checks codec, resolution, frame rate, audio format, clean end, a dropped connection and a refused key. RTMPS uses rustls with the operating system's trusted roots (tested with a self-signed certificate: trusted, untrusted and wrong-name cases). **Unbuilt:** SRT, WHIP, wiring the hardware H.264/AAC encoders in `snapeye-platform` to the supervisor, the MP4 backup (it is FLV for now). **Not tested:** a real YouTube or other third-party server (the ingest is our own, written from the spec), macOS Keychain and Linux Secret Service storage |
| Phone and browser as Studio sources (WebRTC) | partly | partly | `snapeye-remote` has the signalling mailbox (offer and answer by id, bounded, expiring, token and header protected, tested) so the phone's answer returns without typing; `studio-io::phone_code` reads and writes the `phone.js` code, checked against a code made by the real browser module. **Unbuilt:** the receive side of the media (a WebRTC stack on the computer, or the Studio window's webview running `createHostLink`), the phone page that uses the mailbox. **Not tested:** a real phone |
| Phone remote for Studio, MIDI and Stream Deck control | partly | partly | The state/press surface and wire format (`design/STUDIO-PROTOCOL.md`) are built and tested, and now served: `POST /api/studio` on `snapeye-remote` carries presses with arguments and option changes (faders), a composite surface joins switcher, rundown and mixer, tested with the real `Studio` and `Mixer`. MIDI: mapping (JSON), router (notes, controllers with rising-edge presses and scaled faders, program changes) and a `midir` port behind the `midi-hw` feature, tested with a fake port. Stream Deck: key reports, paged image upload, brightness and reset for the V2 family (Original V2, MK.2, XL) and the key-to-control glue, tested with a fake HID device. **Unbuilt:** the Studio UI, the `hidapi` device (the protocol is written from the community documentation and has never touched a physical deck), drawn key labels (faces are coloured), the browser remote page using `/api/studio` (`docs/app/engine.js` is owned by the browser work). **Not tested:** a real MIDI controller and a real Stream Deck |
| Studio parts work together through the protocol | partly | partly | `studio-integration`: every id in `STUDIO-PROTOCOL.md` is understood by the merged surface; the auto-director cuts the studio the real compositor renders (needs a GPU adapter: the test prints SKIPPED and returns where there is none); the audio engine's mixer obeys protocol presses, also when the engine sits behind a lock. Not covered: the real app wiring end to end, the Studio window |
| Studio engine builds for the browser (WebAssembly), iOS and Android | yes | yes | CI job `studio-portable`: `cargo check` of the three crates for those targets. The web and phone clients that use it are unbuilt |

## Release steps (only when every row above is yes and yes)

See `RELEASING.md`. The first release number is 1.0.0.
