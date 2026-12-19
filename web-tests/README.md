# Browser client tests

Tests for `docs/app` (the installable browser client). Run from this folder after `npm ci --ignore-scripts`.

| Command | What it proves |
|---|---|
| `npm test` | Node unit tests: helpers and **shared phone-code vectors** (`../tests/fixtures/phone-codes.json`, also used by the Android and Apple tests). |
| `npm run e2e` | Screenshot with crop and save, recording with webcam overlay, microphone and a separate camera file, phone as camera over WebRTC, and the unsupported-browser state. |
| `npm run pwa` | Manifest fields and icons, Chromium's installability check, the service worker, offline after the first visit (`setOffline` plus a server that hangs up), and a clean update (old cache removed). |
| `npm run a11y` | axe-core (pinned) in light and dark on idle, review, recording, phone flow, unsupported, the About dialog, phone Settings and the phone camera page; keyboard-only flow, focus order and ring, focus kept in the stage, dialog focus, reduced motion. |
| `npm run mobile` | Tab bar, both panels, no sideways scroll, tap-target sizes at 390, 320 and 768 px; the phone camera page. Then `camera-layout.mjs`: the camera page at 375x667, 667x375, 390x844, 844x390, 820x1180 and 1180x820 in every state the engine can reach (no code, ready, scanning, the code to copy, streaming): the page never scrolls, the picture is the whole window, the controls sit on one edge (bottom when tall, right when wide), are at least 44 px and meet neither each other nor a panel; Microphone, Fit and Switch camera work. It photographs each state into `out/<browser>/gallery/camera-<state>-<W>x<H>.png` (in the `web-<browser>` artifact). |
| `npm run visual` | Screenshot comparison with tolerant diffing against `baselines/<browser>/`. |

Choose the engine with `BROWSER=chromium|firefox|webkit` (default chromium). CI runs all three.

## Baselines

Baselines are made on the CI runner (Linux), never on a developer's Mac. When one is missing, CI writes it and the
`web-<browser>` artifact carries `web-tests/baselines/<browser>/`; commit those files. A mismatch beyond the tolerance
(0.4% of pixels at colour distance 0.12) fails and uploads the actual and diff images.

## What each engine can and cannot test

The screen is always a canvas stream standing in for `getDisplayMedia` (a browser's own screen picker cannot be driven
headlessly), so these tests exercise SnapEye's code, not the picker. Recording needs `MediaRecorder` with a
supported type; the camera needs fake devices.

| | Chromium | Firefox | WebKit |
|---|---|---|---|
| Fake camera and microphone | yes (flags) | yes (prefs) | **no** (Playwright WebKit has none) |
| Screenshot, crop, save | yes | yes | yes where `canvas.captureStream` exists |
| Recording, webcam overlay, separate file | yes | where `MediaRecorder` exists | only where it exists, and never with a camera |
| Phone camera over WebRTC | yes | yes | offer and link only; the phone side needs a camera |
| Service worker, offline | yes | yes | yes |
| Chromium's installability audit | yes | n/a | n/a (manifest fields are checked instead) |
| Real screen picker, system audio, actual install prompt | **not testable** in any headless engine | | |

Where an engine lacks a piece, the page must hide that feature and say why (the footer lists what is not available
here, and the unsupported screen explains); the tests assert that instead of skipping silently.

## Running locally

Chromium and WebKit run on a Mac (`npx playwright-core install webkit`, then `BROWSER=webkit npm run e2e`). Firefox's
Playwright build does not launch on macOS 27 ("Could not find profile folder"), so Firefox is proven on CI only.
Local WebKit on macOS has `MediaRecorder`; Playwright WebKit on Linux does not, so the two behave differently on
purpose: the tests branch on the page's own capability detection. Test logs include `[state]` lines (the page's
phase and message) to explain a timeout.
