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
