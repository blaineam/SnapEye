# Releasing SnapEye for Windows

## Cut a release

Releases are cut by the automated pipeline (`design/RELEASE-PIPELINE.md`): merge the "Release X.Y.Z" pull request,
the tag `vX.Y.Z` builds everything into a draft release, and nothing is published until the owner approves the
`release` environment. `VERSION` is the one place the version lives (`scripts/version.sh`); the Store wants the
first release to be `1.0.0` (the MSIX adds a fourth number, `.0`, which the Store reserves).

A dry run (build everything, publish nothing): run the `Release` workflow from the Actions tab (the default inputs).
The Windows files are in the run's `release-candidate` artifact for 30 days.

## What is in a release

- `SnapEye-X.Y.Z-windows-x64.zip` and `-arm64.zip`: portable. A `portable.txt` beside the program
  keeps settings in `SnapEyeData` next to it. `SnapEye.exe --install` installs it for the user.
- `SnapEye-Setup-X.Y.Z.exe`: one file, per user, no administrator prompt (Inno Setup carrying the app's own `--install`).
- `SnapEye-X.Y.Z-windows.msixbundle` (workflow artifact only, `store-windows`): both architectures, **unsigned**, for
  the Microsoft Store, which signs it. It is not attached to the public release because it cannot be
  installed by hand without a certificate.

## Microsoft Store (free)

One-time (done 2026-12-03): the Store name "SnapEye" was taken, so the reserved product name is **SnapEye Studio** (Store ID `9NP76PPPCS87`, https://apps.microsoft.com/detail/9NP76PPPCS87; the reservation must be submitted within three months or it is lost). The package display name in the manifest matches it. The three repository variables below are set from the product identity page. Original instructions: reserve the name in Partner Center, then set three repository variables from the product
identity page (Settings > Secrets and variables > Actions > Variables):

- `SNAPEYE_MSIX_IDENTITY_NAME` (Package/Identity/Name)
- `SNAPEYE_MSIX_PUBLISHER` (Package/Identity/Publisher, the `CN=...` string)
- `SNAPEYE_MSIX_PUBLISHER_DISPLAY` (Package/Properties/PublisherDisplayName)

Until they are set, packages carry a placeholder identity and the Store will reject them. Each
release: upload the `.msixbundle` from the run's artifact in a new submission, fill in the listing,
and submit. The package declares `runFullTrust` (the app is a normal desktop program), microphone
and webcam, and a command-line alias `snapeye-cli`.

Inside the Store package the per-user installer (`--install`) is not needed, and "start with
Windows" through the registry does not apply; a packaged startup task is a later improvement.

## Not covered yet

- Linux packages (deb, rpm, AppImage, Flatpak) and macOS.
- Code signing for the GitHub-release exe (SmartScreen will warn until it builds reputation, or a
  certificate is added).

## Run-time dependencies (what a user must have installed)

The rule: **nothing to install** on macOS, iOS, Windows and Android. On Linux the package manager installs everything the
package declares. Audited 2026-12-04 over every `Command::new(` in non-test code and every GStreamer path in
`studio-video`/`snapeye-platform`. "Verified" says what a test proves; the rest is by reading the code.

| Feature | macOS / iOS | Windows | Linux |
|---|---|---|---|
| Screen/Studio recording (MP4 + AAC writer) | App writer through callbacks (AVAssetWriter, VideoToolbox): `studio_video::callbacks::SinkCallbacks`; the GStreamer writer is a fallback only when the app registered none and GStreamer is present. Verified: `tests/callbacks.rs` (no GStreamer). | Media Foundation (H.264 encoder MFT, AAC): built into Windows (N editions need Microsoft's Media Feature Pack). Verified in the Windows job. | `gst-launch-1.0` and `gst-discoverer-1.0` (clips; deb `gstreamer1.0-plugins-base-apps`, rpm `gstreamer1-plugins-base-tools`) with plugins base, good (mp4mux, ximagesrc, v4l2), bad (h264parse, openh264/va/nv encoders), libav (AAC), ugly (x264, recommended). Declared below. |
| Re-render / reading recordings | Reader callbacks (AVAssetReader): `ReaderCallbacks` incl. `read_audio`. Fallback GStreamer if present. | Media Foundation source reader. | `decodebin` through gst. |
| Video clips on a cue (decode, probe, thumbnail, seek, loop) | Reader callbacks + `snapeye_studio_set_clip_reader_callbacks` (seek, info). Verified without GStreamer: `tests/clip_callbacks.rs`. **The Swift side must register it (se-macos); until then clips fall back to GStreamer on a Mac that has it and fail on iOS.** | Media Foundation source reader (rotation applied). Written and clippy-clean for the msvc target; run by the Windows wave. | `gst-discoverer-1.0` + `gst-launch-1.0` (arm's-length processes). |
| Live H.264 from a phone camera | App decoder callbacks (VideoToolbox): `snapeye_studio_set_live_decode_callbacks`. Verified without GStreamer: `tests/h264live_callbacks.rs`. **Swift side pending.** | Media Foundation H.264 decoder MFT. | gst `h264parse ! decodebin`. |
| Streaming encoder (H.264 + AAC for RTMP/SRT/WHIP) | App encoder callbacks (VideoToolbox + AudioToolbox): `snapeye_studio_set_live_encode_callbacks` (contract in `studio_host.h`). Verified with a stand-in app encoder: `crates/studio-io/tests/callback_encoder.rs`. **Swift side pending.** | Media Foundation H.264 and AAC MFTs. | None yet (the ffmpeg encoder is test-only). |
| Cameras / capture cards | The app pushes frames (`snapeye_studio_source_frame*`); `default_cameras()` (GStreamer) is not used by any host. | Media Foundation. | `gst-device-monitor-1.0` + `v4l2src`. |
| HTML/CSS titles, images, SVG, fonts, WOFF2, captions burn-in, **bug (corner mark)** | Pure Rust (resvg, fontdue, png/image). Nothing. | same | same |
| Neural background removal | ONNX Runtime is **not** shipped and not required; off unless the user supplies the library. The model download uses the system `curl` (macOS and Windows 10+ include it; Linux: `curl` is Recommended). | same | same |
| Stored credentials (stream keys) | Keychain (API). | Credential store (API). | `secret-tool` (libsecret-tools, Recommended); without it keys are not kept and the app says so. |
| Virtual camera | App extension. | Own DirectShow/MF source + `icacls` (built in). | `pw-cli`/`pactl`/`pacat`/`gst-launch-1.0` (PipeWire/PulseAudio). |
| Slide import of Office files | Optional: needs LibreOffice (`soffice`); the import says so when it is missing. | same | same |
| `ffmpeg` / `ffprobe` | Never in product code: `studio-io` only behind the dev feature `ffmpeg-tools`; `studio-host` uses them in tests only (skipped when absent). | same | same |
| Everything else exec'd | `open`/`osascript`-style OS tools only. | `explorer`, `taskkill`, `cmd`, `icacls` (all built in). | `xdg-open`, `notify-send`, `update-desktop-database`, `wl-copy`/`xclip`, `grim` (all Recommended or optional; the feature just does nothing without them). |

### Linux package declarations

| Package | Hard dependencies for GStreamer | Notes |
|---|---|---|
| `.deb` | `gstreamer1.0-tools`, `-plugins-base`, `-plugins-good`, `-plugins-bad`, `-libav`, `-x` (was only Recommended: an install without recommends had no recorder) | Recommends: `-plugins-ugly` (x264), PipeWire/Pulse plugins, `curl`, `libsecret-tools`. |
| `.rpm` | `gstreamer1`, `gstreamer1-plugins-base`, `-good`, `-bad-free` | Recommends: `-good-extras`, `gstreamer1-plugin-libav`, `-ugly` (x264 is in RPM Fusion), `curl`, `libsecret`. |
| Arch `PKGBUILD` | `gstreamer`, `gst-plugins-base`, `-good`, `-bad`, `gst-libav` | optdepends: ugly (x264), pipewire plugin, VA, `curl`, `libsecret`. |
| Nix flake | gstreamer, base, good, bad, ugly, libav already in the wrapper's plugin path | none missing. |
| Flatpak | GNOME runtime GStreamer + `org.freedesktop.Platform.openh264` extension (declared) | **Unverified:** whether the runtime's `avenc_aac` is present without the `ffmpeg-full` extension; if not, recordings carry no sound there (the manifest says so). Needs a Flatpak CI run with a 2 s recording. |
| AppImage | uses the system's GStreamer (documented) | not self-contained on a bare system. |

The deb and rpm jobs in `linux-packages.yml` now install **without recommended packages** and run `smoke.sh` with
`SMOKE_RECORD=1` (a 2 s recording must produce an MP4), so the declared dependencies must be enough on their own.
Not run locally (no container runtime here): the first CI run is the proof.

**Known gap (honest):** if no H.264 encoder exists (a distribution without openh264 or x264), recording says
"No H.264 encoder found" and offers no VP9/Opus fallback yet.

