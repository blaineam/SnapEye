# What each answer rests on (internal, not sent to Apple)

First checked against bc6cdd7, re-checked against main on 2026-12-06 after the iOS rework (0c87d6f4 .. 4114288a).

## Verified in code
- No accounts or sign-in: no auth code in `apple/iOS/App`; only credential is this phone's pairing key for the user's own computer, in the Keychain (`Keychain.swift`).
- Purchases: the only item is the optional SnapEye Studio plan (StoreKit, products listed in answer 7). It gates Studio recording and going live only; capture, camera, remote and the rest of Studio work without it. Re-check the gating and the paywall in code against the shipped build before sending. MillerKit hides its donation row in App Store builds (`Distribution.allowsExternalFundingLinks`).
- No user-generated content shared between users: nothing in the iOS app sends content to other users. Not reachable from the iOS UI: guests, chat comments, phone pairing from the Studio tab (engine features exist in `crates/studio-host`, iOS views do not show them).
- Network hosts: no hard-coded hosts in the iOS Swift code except `stun:stun.l.google.com:19302` (`WebRTCCameraLink.swift:47`, only when the computer's offer contains a `srflx` address). Remote uses TLS 1.3 to the computer, accepting only the key named in its `snapeye://pair` code, after the computer allows the phone (`Remote.swift`). MillerKit: `mailto:` feedback, `wemiller.com` pages, App Store review link (the ElevenLabs client in MillerKit is a separate product the app does not link).
- Streaming: RTMP/RTMPS/SRT/WHIP, address typed by the user, service presets in `crates/studio-io/src/presets.rs` (Mux, Twitch, Cloudflare have addresses; the rest ask the user). NDI is hidden on iOS (`StudioNDI.swift`, b16b752).
- No download of code or models: the only downloader (`studio-video/src/neural.rs`, curl) has no caller in `studio-host` or `studio-host-ffi`.
- Permissions: `Info.plist` strings: camera, microphone, local network, Photos add-only, speech recognition (`requiresOnDeviceRecognition = true`). Background mode `audio`.
- Fonts: eight OFL families with licence files (`crates/studio-video/assets/fonts`), Noto Sans OFL (`crates/studio-slides/assets`). Sample studio graphics and sound are original (AGPL); the four camera pictures are Pexels photos by cottonbro studio, not AGPL, and Pexels shows no model release (`design/demo-studio/SOURCES.md`).
- App licence AGPL-3.0 (`LICENSE`); WebRTC from stasel/WebRTC 158.0.0 (BSD-3-Clause, check before sending); MillerKit 1.5.0 (MIT per `Package.swift` comment).

## Landed since the first draft (checked in code)
- Try without a computer on Camera and Remote (0c87d6f4); Remote opens the paired computer's Studio (4114288a).
- Sample studio on iOS (`DemoStudioLoader.swift`, `design/demo-studio` bundled), with Clear samples.
- Capture: system broadcast, recordings list, player with marked stills and trim to a copy (6d0f0302). The in-app recorder and camera bubble are gone.
- Files visibility (`UIFileSharingEnabled`), no background mode, stream keys in the app's Keychain (`studio-io/src/secrets.rs`).
- Sample camera pictures are Pexels photographs the owner approved, without model releases, under generic Host / Guest straps.

## Still to fix or confirm
1. **Camera usage string is stale.** `NSCameraUsageDescription` still says the camera shows "your face over a screen recording"; no iOS feature does that now. `NSMicrophoneUsageDescription` mentions voice over a screen recording (still true through the broadcast sheet). The camera string also does not mention the Studio. Apple rejects inaccurate purpose strings: fix in `apple/iOS/project.yml` before the next build.
2. Nothing here was tried on a physical device, including the Local Network prompt and whether the system screen recorder keeps running while the SnapEye broadcast starts (shot list 1:15).
3. Regions: the notes say it works the same everywhere it is offered; the listing excludes mainland China and the notes do not mention it.
4. WebRTC (BSD-3-Clause) and MillerKit (MIT) licences taken from package metadata, not the licence files.
