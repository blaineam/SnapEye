# Releasing SnapEye for Android

Nothing here publishes anything. The owner decides when (see `RELEASE-GATE.md`); this is how a signed
build and a Play listing are made when that day comes.

## The app

- Kotlin and Jetpack Compose (Material 3, SnapEye's indigo and teal; dynamic colour is off on purpose),
  in `android/`. Application id `com.blainemiller.snapeye`, minSdk 30, targetSdk 36.
- Phone camera: Google's libwebrtc (`io.github.webrtc-sdk:android`, a maintained build of the BSD-3-Clause
  WebRTC code) with its own Camera2 capturer, so frames go from the camera to the encoder without a
  copy through CameraX. CameraX is used for scanning QR codes (with ZXing, Apache-2.0).
- Remote: plain Kotlin against `crates/snapeye-remote`, over TLS 1.3 that accepts only the key pinned
  from the computer's pairing code (`snapeye://pair?v=2…`). The person at the computer allows each phone;
  the phone then sends its own credential, kept sealed by the Android Keystore. No cleartext anywhere
  (`network_security_config.xml`).
- Screen capture: MediaProjection, a MediaCodec H.264 + AAC pipeline into MediaMuxer (no MediaRecorder),
  screenshots from an ImageReader; everything is saved to the gallery (Pictures/SnapEye, Movies/SnapEye).
- The Rust core is not linked: nothing in this app needs it yet (naming and the code format are small
  and tested against shared fixtures instead). Revisit when Studio logic is wanted on the phone.

## Two editions

| | Google Play | Direct APK (GitHub releases) |
|---|---|---|
| Build | `./gradlew -PsnapeyeStore=play :app:bundleRelease` | `./gradlew :app:assembleRelease` |
| Its own code and words | `src/play`, `src/testPlay` | `src/direct`, `src/testDirect` |
| The computer's plan in the Remote | not shown; a press the computer refuses for want of it gives one plain line | shown, with the lock and the paywall text |
| Row to fund the work (About) | none | shown (hidden if Google Play installed the app) |

The Play edition is free and names no plan, price, trial or purchase, in the app or in its listing. The computer's own
gate is the same for both: the phone never decides. A word about the paid plan belongs in `src/direct/res` only.
`scripts/release/play_edition.py` scans the built bundle and `design/store-notes/play/` and fails on a paid word; it runs in
`android.yml` (job `play`) and in `build-android.yml` before the bundle is kept for the release.

## Tests (all in CI, `.github/workflows/android.yml`)

| Test | Where |
|---|---|
| Code format against `web-tests/fixtures/codes.json`, both directions with the browser client | JVM + Node |
| Remote client against a fake host, remote model, Compose UI of the remote | JVM (Robolectric) |
| Tabs, rationale screens before each permission, privacy text | JVM (Robolectric) |
| Google Play edition: a computer with, without or past its plan looks the same; the refused press; no funding row; the bundle and listing scan | JVM (Robolectric) + `play_edition.py` |
| QR code reading | JVM |
| WebRTC end to end: a host offer code made like `phone.js`, the app's answer code, frames arrive | emulator, API 30 and 35 |
| MediaCodec recorder: video, video + audio sync, playable file | emulator |
| Microphone + other apps' sound mixed (two tones measured in the decoded AAC); camera bubble pixels from a display screenshot | emulator |
| PCM mixer: sum, clipping, silent source, end of stream | JVM |
| Gallery save, file names, no overwrite; screen frame to picture | emulator |
| App launch | emulator |

Manual, because no free CI can do it: the system's screen-capture consent dialog (Android shows it
every time and it cannot be pressed from a test on every version), a real camera and microphone
(the tests use generated pictures and a tone), the foreground service surviving a locked screen on a
real phone, and the Play Console steps below.

## Signing

One key, made once, kept off the repository:

```bash
android/tools/setup-signing.sh
```

It creates `~/.android-keys/snapeye`, records the certificate fingerprint in
`android/signing-cert.sha256` (commit that file), and stores four Actions secrets:
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`.
Back the folder up; every update must be signed with the same key. (With Play App Signing the key
is the upload key.) The workflow's `release` job (manual dispatch only, never on pull requests)
builds a signed APK (direct edition) and AAB (Google Play edition), checks the signature against the recorded fingerprint, and keeps them
as workflow artifacts. It does not create a tag, a GitHub release or a Play upload.

## Play listing

- Data safety: we collect nothing and share nothing (nothing goes to us; picture and sound go only to the
  computer the person pairs, over their own network). The About screen (the `privacy` string in `res/values*/strings.xml`): it opens with the sentence of `design/store-notes/play/*/full.txt` ("Nothing goes to us: picture and sound go only to a computer you pair."). Keep them equal.
- Permissions the Play review will ask about: `CAMERA` and `RECORD_AUDIO` (phone camera, scanning,
  screen video with sound); `FOREGROUND_SERVICE_CAMERA`, `_MICROPHONE`, `_MEDIA_PROJECTION` (streaming
  and capture with the screen off, each with its notification); `POST_NOTIFICATIONS`; `WAKE_LOCK`
  (keep the network up while streaming). Every one has an explanation screen before the system prompt.
- Cleartext traffic is not permitted. The remote speaks HTTPS to a computer on the home network and
  checks that computer's own key.
- Icons come from `docs/assets/icon.svg` and `icon-mono.svg` (design/BRAND.md): the adaptive launcher icon and themed layer and the notification glyph are vector drawables in `android/app/src/main/res/drawable`; the Play Store icon is `android/store/play-icon-512.png` (the master without rounded corners, rendered with `rsvg-convert -w 512`). `IconTest` checks they exist at the right sizes.
- Screenshots come from the emulator tests' device frames; add the listing images by hand.
