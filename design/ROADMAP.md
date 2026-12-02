# Roadmap

- [x] 0.1 Workspace, core types, settings, hotkeys, naming, CLI `doctor`, CI on Win/Linux/macOS
- [ ] 0.2 **Windows stills**: WGC screen/window/region, PNG to Desktop and clipboard, global hotkeys
  - built: capture, stitching, output, CLI, hotkey registration
  - verified in CI (`Windows displays`): screen, region, window, JPEG, clipboard; scaling 100/150/175%; two displays left/above/offset (negative coordinates); hotkeys via real key events
  - left: physical-hardware spot check (HDR, mixed-DPI monitors, 200%+ scale, exclusive-fullscreen games), region drag overlay and window picker (arrive with the 0.4 app shell)
- [ ] 0.3 **Linux stills**: portal ScreenCast over PipeWire, same outputs; Flatpak manifest
- [ ] 0.4 **App shell** (invisible tray app, no shell needed): tray icon and start at login, Apple-style capture toolbar with Options, post-capture thumbnail, settings window, installer. See ARCHITECTURE.md "Product shape"
- [ ] 0.5 **Video**: screen to MP4, hardware encode, system audio + mic as separate tracks
- [ ] 0.6 Webcam overlay (corner/size) and separate full-res webcam file
- [ ] 0.7 Game mode: GPU-resident path, perf budget tests, replay buffer
- [ ] 0.7b **VR eye capture** (SteamVR): pick left or right eye, lens-corrected, still or recording, no OBS; see ARCHITECTURE.md
- [ ] 0.8 Annotation/markup editor, trim for video
- [ ] 0.9 Packaging (free: Store MSIX + GitHub exe/portable like Blip; see ARCHITECTURE.md "Product shape"): MSIX + Store listing assets, Flatpak on Flathub, deb/rpm/AppImage/AUR
- [ ] 1.0 Microsoft Store release
- [ ] macOS (after Windows and Linux): ScreenCaptureKit backend, menu-bar app, Mac App Store + notarised DMG; dual-licensed by the owner, see ARCHITECTURE.md

Open items before 1.0: confirm the "SnapEye" name is clear (trademark and
Store name reservation), code-signing certificate for GitHub builds, icon.

## Studio track (after SnapEye 1.0)

A second app on the same engine: multi-camera mixing and switching, a rundown with cues, VST3 audio
plugin chains, titles and transitions, NDI, an auto-director with look-ahead, voice-triggered
standby, an edit list with an editor, music recording, and streaming to YouTube. Pre-recorded
workflows are as important as live ones. The first slice is built around a church stream (slides
plus a capture-card camera, luma key, cue switching, cleaner sound with the user's own plugins).
It is a mode inside SnapEye, not a separate app (quick mode stays the default). It is cross-platform by design: a shared Rust engine, a wgpu compositor, and native shells, with
phones and tablets first as cameras and remote controls (a no-install web page, then native apps) and
then an iPad Studio. See [STUDIO.md](STUDIO.md).

## Native first, web second (decision 2026-12-02)

The native apps are the product; the browser is a second client (see `ARCHITECTURE.md`, Native first).
Order: the Windows release, then the iOS and Android apps (SwiftUI and Compose over the shared Rust
core), macOS, Linux, with the web client following each feature where a browser can do it. The
Windows tray app currently draws its windows with a web view (Tauri); replacing that with native
windows is the next architectural decision.
