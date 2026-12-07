# What each answer rests on (internal, not sent to Apple)

Checked against origin/main bc6cdd7 on 2026-12-06 unless noted.

## Verified in code
- No accounts or sign-in: no auth code in `apple/iOS/App`; only credential is the remote pairing token in the Keychain (`Keychain.swift`).
- No purchases: no StoreKit use in `apple/iOS` or `SnapEyeKit`. MillerKit hides its donation row in App Store builds (`Distribution.allowsExternalFundingLinks`).
- No user-generated content shared between users: nothing in the iOS app sends content to other users. Not reachable from the iOS UI: guests, chat comments, phone pairing from the Studio tab (engine features exist in `crates/studio-host`, iOS views do not show them).
- Network hosts: no hard-coded hosts in the iOS Swift code except `stun:stun.l.google.com:19302` (`WebRTCCameraLink.swift:47`, only when the computer's offer contains a `srflx` address). Remote uses `http(s)://<computer>/?t=token` from the pairing link (`Remote.swift`). MillerKit: `mailto:` feedback, `wemiller.com` pages, App Store review link (the ElevenLabs client in MillerKit is a separate product the app does not link).
- Streaming: RTMP/RTMPS/SRT/WHIP, address typed by the user, service presets in `crates/studio-io/src/presets.rs` (Mux, Twitch, Cloudflare have addresses; the rest ask the user). NDI is hidden on iOS (`StudioNDI.swift`, b16b752).
- No download of code or models: the only downloader (`studio-video/src/neural.rs`, curl) has no caller in `studio-host` or `studio-host-ffi`.
- Permissions: `Info.plist` strings: camera, microphone, local network, Photos add-only, speech recognition (`requiresOnDeviceRecognition = true`). Background mode `audio`.
- Fonts: eight OFL families with licence files (`crates/studio-video/assets/fonts`), Noto Sans OFL (`crates/studio-slides/assets`). Sample studio graphics and sound are original (AGPL); the four camera pictures are Pexels photos by cottonbro studio, not AGPL, and Pexels shows no model release (`design/demo-studio/SOURCES.md`).
- App licence AGPL-3.0 (`LICENSE`); WebRTC from stasel/WebRTC 158.0.0 (BSD-3-Clause, check before sending); MillerKit 1.5.0 (MIT per `Package.swift` comment).

## Depends on work not on main (the notes assume it lands)
- Sample production on iOS ("Open Desk"): the loader is macOS only (`apple/macOS/App/DemoStudioLoader.swift`); the iOS project does not bundle `design/demo-studio`.
- Capture tab rebuilt around screen recording with trim: main still has the old Capture tab (record this app, system broadcast, screenshot of SnapEye's own window), no trim.
- Real sample pictures landed (stock photos of identifiable people). Pexels forbids implying they endorse a product; they now appear in the Play screenshots too.
- Notes line "Recordings are kept inside the app": true today (`Documents/SnapEye Studio`); `UIFileSharingEnabled` is not set, so they are not visible in Files. Add the key if they should be.

## Could not verify / needs an owner or coordinator answer
1. **Camera and Remote are empty without a computer.** There is no in-app demo: the "demo picture" in `CameraScreen.swift` is store-capture-only (`-SNAPEYE_DEMO` with `-SNAPEYE_UITEST`). A reviewer with only an iPhone sees a pairing card on both. This is a rejection risk. Cheapest fix: a "Try without a computer" button on Camera (local preview of the phone camera, no pairing) and on Remote (a demo remote with sample buttons).
2. **Stream key storage on iOS.** The Destinations panel says the key stays in the system's keychain, but the engine's secret store has Keychain only on macOS (`studio-io/src/secrets.rs`), and the iOS app passes a `studio-keys.json` path. Not verified whether a key can be saved on iPhone. The notes say nothing about it.
3. **Regions.** The notes say "works the same everywhere it is offered". The listing excludes mainland China (`appstore-metadata.md`), I did not mention it, per the quiet-legal-notes rule. App UI languages: not checked beyond MillerKit's nine.
4. **Background audio mode.** `UIBackgroundModes audio` is declared; I did not verify what keeps it justified (phone camera sound with the screen dimmed or locked is the likely use). Apple may ask.
5. **Local Network prompt** appears on first connection to the computer; I did not run it on a device. `NSBonjourServices` is empty, so nothing is discovered by Bonjour: pairing is link-only.
6. WebRTC licence (BSD-3-Clause) and MillerKit's MIT licence taken from package metadata, not from the licence files.
7. Feature claims for title designer, audio inputs, streaming presets: engine code is on main; the iOS panel wording and flow were not tried on a device.
