# Camera screen

The phone and tablet camera screen, rebuilt as a camera: the picture fills the window the right way up, one fixed edge holds the round control, nothing scrolls. This is the build spec for iPhone, iPad, the iPhone app on a Mac, Android and the browser camera page. The look follows `design/STUDIO-POLISH.md` (dark, teal accent, StudioTheme tokens, Studio button styles).

Status: built on every platform (main 7dcc9400 and after) and reviewed twice; section 15 lists what the second review changed.

## 0. What the owner asked for, and the answer

| Asked | Answer |
|---|---|
| Full-screen preview | The picture is the whole window, under the status bar and home indicator. No title bar, no box, no bands (unless the person turns on "Fit"). |
| The right way up in every orientation | One preview view for every mode, turned by the system's rotation coordinator. Sent frames are stamped with the matching capture angle. |
| A fixed shutter and controls along one edge that never scroll | One control edge: bottom when the window is tall, a side when it is wide. No scroll view exists on the screen. |
| Mode switching the way a camera does it | The app's four destinations (Camera, Remote, Capture, Studio) are a word strip beside the round control. The system tab bar is not drawn on this screen. |
| No scrolling | Panels are sized to fit and drop their own lines before they would overflow. A test asserts there is no scroll view. |

### How the three proposals scored (0 to 5)

| | A: strip replaces the tab bar on every screen, live picture at idle | B: strip on Camera only, camera off until asked | C: one round control, scan in the viewfinder |
|---|---|---|---|
| Full-screen upright picture | 5 | 4 | 5 |
| Fixed control edge, never scrolls | 5 | 5 | 5 |
| Mode switching like a camera | 5 | 4 | 4 |
| No title bar, box or tab bar over the picture | 5 | 4 (depends on hiding the bar) | 4 (same) |
| Owner rules (parity, privacy, one language, obvious controls) | 3 (camera on at launch; rewrites every screen's navigation) | 5 | 4 (no Fit; icon-only controls) |
| Buildable in one pass | 2 | 5 | 3 |
| Total | 25 | 27 | 25 |

Base: **B**. Grafted from **C**: scanning inside the viewfinder (the round control turns the camera on), the control edge at the physical bottom end of an iPhone in landscape, the pure `CameraLayout.controlEdge` function, the capture-angle stamp for sent frames, the keyboard test, a German gallery picture, and the stand-in picture that shows which way is up. Grafted from **A**: the keyboard-focused panel, the sturdier fallback for hiding the tab bar (section 1.4), and the full error list.

## 1. Modes and navigation

### 1.1 The modes are the app's four destinations

Camera, Remote, Capture, Studio. Same words, same order as the tab bar, bound to the same `env.tab`. "Try without a computer" is not a mode: it is a button on the first screen (its label is unchanged; App Review relies on it).

### 1.2 Where the strip is

- **Camera screen, iPhone and iPad:** the strip sits in the control edge. The system tab bar is not shown.
- **Remote, Capture, Studio:** the system tab bar, exactly as today. No strip.
- **iPhone app on a Mac, or an iPad with the sidebar open:** the sidebar is beside the picture, so nothing is hidden and no strip is shown.

Only one of the two is ever on screen, and both read one list: `AppTab.visible` (drops Capture on a Mac), with `AppTab.title` and `AppTab.symbol`.

### 1.3 What the person does

| From | To | How |
|---|---|---|
| Camera | Remote, Capture, Studio | Tap the word in the strip, or drag along the strip (40 pt moves one word). |
| Remote, Capture, Studio | Camera | Tap Camera in the tab bar, as today. |

- The drag is recognised on the strip only, never on the picture. A phone that is streaming is not swiped away by accident, and the picture stays free for pinch and tap later.
- A stream keeps running when the person leaves the Camera screen, as today. Scanning and Try stop the local camera on leaving (`onChange(of: env.tab)`); Try restarts on return, scanning returns to the first screen.
- The strip is visible in every state, so Remote and Studio are one tap from a phone that is streaming.
- The keyboard shortcuts in `SnapEyeApp.swift` are unchanged.

### 1.4 How the tab bar is hidden

Plan 1: `CameraScreen` reads `@Environment(\.tabBarPlacement)`. When it is not `.sidebar`, the camera tab content applies `.toolbarVisibility(.hidden, for: .tabBar)` and draws the strip. `RootView` keeps `.sidebarAdaptable`.

Plan 2, used only if the layout test (10.2, check 5) fails in CI on either device: on iPhone and iPad `RootView` becomes a `ZStack`. `CameraScreen` is drawn above the `TabView` whenever `env.tab == .camera` and is removed (not hidden) when another tab is open. What ships is this unmounted form: the stream, the session and the settings live in `env.camera`, not in the view, so a stream survives the screen coming and going (`CameraScreen.onDisappear` only marks the screen not visible). The `TabView` underneath gets the same three modifiers while Camera is selected. Its Camera tab holds an empty view. The Mac path is unchanged. `openTab` keeps working because the strip buttons carry the same labels.

The builder tries plan 1 first, reads the gallery, and switches to plan 2 without asking if the bar still shows or leaves a gap.

### 1.5 Strip look

- Words in sentence case, `StudioTheme.helperStrong` (13 semibold).
- Selected: `StudioTheme.accent` text on an `accentSoft` capsule. Others: `StudioTheme.text` at 85% with a 1 px black 40% shadow.
- Each word is a `Button`, at least 44 x 44. Its accessibility label is the plain word; the selected one has `.isSelected`. The existing tests find tabs by label and selected state, so this matters.
- Container: id `mode-strip`, label "Screens", trait tab bar, `children: .contain`. Buttons: `mode-camera`, `mode-remote`, `mode-capture`, `mode-studio`.
- Bottom edge: one centred row, 44 high. Side edge: the same words stacked, each upright and 44 high, column as wide as the widest word (maximum 120).
- Fit: `ViewThatFits` tries all words, then the selected word with tab icons for the others (labels unchanged). Never a scrolling row. Dynamic Type on the strip stops at `.xxxLarge`; each item has `.accessibilityShowsLargeContentViewer`.

## 2. Layout

`CameraScreen` no longer uses `Screen`, `NavigationStack` or `ScrollView`. Root is a `ZStack` filling the window, id `camera-root` (`children: .contain`), always dark, StudioTheme tokens only (no `SE.*` left in the file), with `.ignoresSafeArea(.keyboard)` so the keyboard never moves the controls.

### 2.1 Layers, back to front

1. **Picture** (`camera-preview`): `.ignoresSafeArea()` on every edge, so its frame equals the window frame. Background `StudioTheme.picture`.
   - First screen: the dark backdrop with a faint 1 px `glassLine` thirds grid, so it reads as a viewfinder at rest.
   - Scanning, Try, session: the live picture, aspect fill; aspect fit when Fit is on.
   - No camera, or a fake link (UI tests, `-SNAPEYE_DEMO`): `DemoPicture`, filling, id `demo-picture`. It is shown for any link that is not the real one, not only with `-SNAPEYE_DEMO`.
2. **Scrims**: black gradients, 0 to 55%, 160 pt deep under the control edge and 96 pt under the top row. Decorative; no hit testing; hidden from accessibility.
3. **Controls**, all inside the safe area with 8 pt margins: top row, control edge, at most one panel.
4. **Dim overlay**, drawn by `RootView` above everything.

Status bar stays visible (light content). `.persistentSystemOverlays(.hidden)` while the camera is on. `UIApplication.shared.isIdleTimerDisabled` is true while scanning, in Try or in a session with the scene active, and false otherwise.

### 2.2 Which edge

A pure function in SnapEyeKit, `CameraLayout.controlEdge(size:phone:interface:) -> Edge`:

| Case | Edge |
|---|---|
| width <= height (portrait, Slide Over, narrow split) | bottom |
| iPhone, width > height | the end with the home indicator: right when it is on the right, left when it is on the left |
| iPad or Mac, width > height | right (also in right-to-left languages) |

On an iPhone the round control therefore stays under the same thumb when the phone is turned either way, and the sensor housing is always at the far end. Rotation follows the system animation; controls cross-fade in 0.2 s (not with Reduce Motion).

### 2.3 Control edge on the bottom

Two rows above the bottom inset: the control row (100 high), then the strip (44 high).

Control row, leading to trailing: Dim · Microphone · **round control** · Fit · Flip. The round control is always in the centre. Side slots are 64 wide with 8 gaps. A hidden control leaves its slot empty, so nothing moves between states. On wide windows the row stays clustered (maximum 420), not spread.

### 2.4 Control edge on a side

Two columns, from the picture outward: the control column (88 wide), then the stacked strip.

Control column, top to bottom: Flip · Fit · **round control** · Microphone · Dim, centred vertically. Smallest case, 667 x 375: 4 x 58 + 92 = 324 of 354 available.

### 2.5 Top row

44 high, 8 pt under the top safe edge, across the area not taken by the control edge:
- About (`open-settings`, `info.circle`, the existing `SettingsButton` as a glass circle) at the corner away from the control edge.
- The status pill, centred.

Nothing else is in the top row.

### 2.6 Free area and panels

The free area is the window minus the safe area, the top row and the control edge. Every panel is laid out inside it, top-aligned 8 pt under the top row, so a panel can never cover a control. Panels cap at 420 wide stacked, 560 side by side.

### 2.7 Devices

| Device | Edge | Strip | Notes |
|---|---|---|---|
| iPhone portrait | bottom | row under the control row | |
| iPhone landscape | home-indicator end | column outside the control column | |
| iPad portrait, Slide Over, narrow split | bottom | row | same metrics as iPhone |
| iPad landscape | right | column | |
| iPhone app on a Mac | by window shape | none (sidebar) | no Dim; Flip becomes a camera menu; titles use the Mac wording |

Set `isMultitaskingCameraAccessEnabled = true` where supported, on every capture session.

## 3. Controls

### 3.1 The round control

A 72 pt white ring (4 pt stroke) with a 58 pt inner shape, hit area 88 pt, and a 12 semibold white caption under it (one line, minimum scale 0.8). The caption is the accessibility label. It is one `Button` whose id changes with state.

| State | Inner shape | Caption | Id | Action |
|---|---|---|---|---|
| First screen | accent disc, `qrcode.viewfinder` in `onAccent` | Scan code | `scan-camera` | starts scanning in the viewfinder |
| Scanning | `surface2` disc, `xmark` | Cancel | `scan-cancel` | back to the first screen |
| Try | `surface2` disc, `arrow.uturn.backward` | Back to pairing | `try-camera-back` | stops the local camera, back to the first screen |
| Session (starting, waiting, streaming, reconnecting) | `StudioTheme.live` rounded square, 30 pt, radius 8 | Stop | `stop-camera` | stops at once, back to the first screen, clears the field |

While "Starting…" the ring shows a turning accent arc (a still arc with Reduce Motion). It is the only filled, loud control on the screen: teal starts something, red stops it. The first-screen panel has no Scan button of its own.

### 3.2 Side controls

Each is a 44 pt glass circle (`studioGlassCapsule`, glyph 18 pt, `StudioTheme.text`) with a one-line caption in `StudioTheme.tiny`. On: `accentSoft` fill, accent stroke, accent glyph. A control that cannot work in a state is absent, never shown disabled.

| Control | Glyph | Caption | Accessibility label | Id | Shown in |
|---|---|---|---|---|---|
| Flip | `camera.rotate` | Flip | Flip camera | `flip` (scanning, session), `try-camera-flip` (Try) | scanning, Try, session, when both a front and a back camera exist |
| Fit | `arrow.down.right.and.arrow.up.left` / `arrow.up.left.and.arrow.down.right` | Fit / Fill | Show the whole picture / Fill the screen | `camera-fit` | Try, session |
| Microphone | `mic.fill` / `mic.slash.fill` | Microphone | Microphone (a switch) | `camera-mic` | session only |
| Dim | `moon` | Dim | Dim screen while streaming | `camera-dim` | session only, never on a Mac |

- Microphone is a `Toggle` with a circle style and `.accessibilityRepresentation { Toggle("Microphone", isOn:) }`, so it is a switch to VoiceOver and to tests.
- Try has no microphone control. Today's switch there changes nothing; `try-camera-mic` is removed.
- Microphone denied by the system: the switch shows off, and a one-line hint chip appears in the free area for 6 s (string N8).
- Flip where cameras have no front or back (a Mac, external cameras): the same slot is a `Menu` (glyph `web.camera`, caption "Camera", id `camera-choice`, label "Choose camera") listing cameras by name. Hidden with one camera.
- Fit is remembered in `@AppStorage("camera.fit")`. Default is fill.

### 3.3 Status pill

New `CameraPill(text:tone:id:)`: glass capsule, 12 semibold, 8 pt dot. The id is passed in, which ends the old collision where the Try badge also carried `status`. `StatusPill` stays for the other screens.

| State | Text | Tone | Id |
|---|---|---|---|
| First screen | no pill | | |
| Scanning | Scan SnapEye's code | accent dot | `status` |
| Starting | Starting… | muted dot | `status` |
| Waiting | Waiting for the computer | info dot | `status` |
| Streaming | Streaming 0:42 (elapsed, monospaced digits) | `liveSoft` capsule, `liveText` | `status` |
| Reconnecting | Reconnecting… | muted dot | `status` |
| Try | Sample: not sent anywhere | info dot | `try-camera-badge` |

The Try badge is on screen for the whole of Try, in both orientations, and nothing may cover it.

### 3.4 Dim

The overlay moves to `RootView`, above everything, `.ignoresSafeArea()`, driven by `env.cameraDim`. Black, with "Streaming. Tap to wake." at 40% white; it is one button, id `dim-overlay`, label "Wake the screen". Brightness handling is unchanged. It clears itself when the state leaves streaming or reconnecting, so a lost connection is never hidden.

## 4. States and panels

All panels are one component, `CameraPanel`: `StudioTheme.surface` at 92%, 1 px `line`, radius `rLg`, panel shadow, padding 16, gap 12, id `camera-panel`. No panel scrolls. Dynamic Type inside panels stops at `.accessibility1`; `ViewThatFits` drops the title first, then the helper sentence. The field, the buttons and the Try button are never dropped.

### 4.1 First screen

The camera is off. It does not turn on until the person taps Scan code, Start camera or Try without a computer.

Stacked panel:
1. Title, `panelTitle`: "Use this phone as a camera" (Mac: "Use this Mac as a camera").
2. Helper, muted: N1 (Mac: N2). It carries the privacy promise.
3. One row: the field `camera-input` (single line, placeholder "Paste the link or code", height 44, no autocapitalisation or autocorrection, Go submits) and "Start camera" (`start-camera`, secondary style, disabled while the field is empty).
4. Error line when set: `camera-error`, static text, `liveText`, at most 3 lines.
5. "Try without a computer" (`try-camera`, quiet style, `play.rectangle`, full width, 44 high). Exact label; one tap from the first screen.

Keyboard: while the field has focus, rows 1, 2 and 5 hide and the field row stays at the top of the free area, clear of the keyboard in both orientations. The picture and the control edge do not move.

Size check: 375 x 667 portrait gives a free area 443 high for a panel of about 240. 667 x 375 landscape gives about 307 x 395 for a panel of about 224.

**Starting from a code.** `begin(text)` first asks for camera access if it has never been asked.
- Denied: stay on the first screen with the permission panel (4.6).
- Otherwise run `CameraSession.start`. If it ends failed, or with an error and no answer code, drop the session and link and stay on the first screen with the text in `camera-error`. A bad code, a pasted answer and "no camera" all land here; the half-built session layout never shows. The field keeps its text.

### 4.2 Scanning

In the viewfinder, not in a sheet. The panel hides. The existing `QRScanner` is drawn full window inside `camera-preview` (it gains the rotation fix from section 5 and a `front` parameter for Flip). A 240 pt rounded accent reticle sits in the centre of the free area (decorative). Pill "Scan SnapEye's code". Round control = Cancel.

- A read code gives the existing success haptic, removes the scanner (its session stops) and calls `begin`.
- Camera denied: the permission panel (4.6) with N5. No camera: back to the first screen with N6 in `camera-error`.
- Under a fake link the stand-in picture shows behind the reticle.
- Remote keeps `ScanSheet`; it gets the same rotation fix and a denied message instead of plain black.

### 4.3 Session

- **Starting:** live picture, pill "Starting…", no panel.
- **Waiting** (answer code present, not connected): the answer panel.
  - Stacked (portrait): title "Send this code back to your computer"; the existing helper sentence; the QR on a white rounded square (180 pt, id `answer-qr`, label N9); the code (`answer-code`, static text, monospaced caption, one line, middle-truncated); a row with Copy / Copied (`copy-code`) and Share (`share-code`, `ShareLink`), both secondary.
  - Side by side (landscape): QR at 150 on the left; the rest on the right.
  - Size check: stacked about 354 of 443 high; side by side about 182 x 363 of 307 x 395.
- **Streaming:** the answer panel goes (fade; none with Reduce Motion). Pill "Streaming 0:00". Only the picture and the controls remain.
- **Reconnecting:** pill only.
- **Connection lost:** the session closes itself and the first screen returns with N3 in `camera-error`. The old code cannot be reused, so there is no retry button.

### 4.4 Try without a computer

- `try-camera` asks for the camera if needed (the prompt App Review expects), hides the panel and shows the full-window picture (`try-camera-picture`, inside `camera-preview`).
- It opens what it opens today: the local camera only. No link, no data or metadata output, no microphone.
- On screen: the badge pill "Sample: not sent anywhere" (`try-camera-badge`); Flip (`try-camera-flip`, label "Flip camera"); Fit; the round control "Back to pairing" (`try-camera-back`); the strip; About.
- A one-line glass hint chip at the bottom of the free area carries "Pair a computer and it receives this picture and your sound, and can put it on the program." (reworded in the review round: the old sentence said a computer receives the picture while the pill said it is sent nowhere)
- Denied or no camera: the stand-in picture fills the window and the chip carries "Allow the camera in Settings to see yourself here." or "This device has no camera, so a sample picture is shown." (existing strings).
- Review path, unchanged in words: Camera, Try without a computer, allow Camera, Flip camera, Back to pairing.

### 4.5 Stand-in picture

`DemoPicture` is redrawn so a sideways layout is plain to see: a horizon line, ground darker than sky, and a small white up arrow in the upper third. Id `demo-picture` stays. No yellow, gold or amber in it.

### 4.6 Permission denied

On the first-screen panel, rows 3 and 4 are replaced by N4 (N5 when it came from Scan code) and a primary "Open Settings" button (`camera-open-settings`). "Try without a computer" stays.

### 4.7 Test and demo plumbing

- `FakeCameraLink.init(connectAfter: Duration? = .zero)`: `.zero` keeps today's behaviour for the kit's tests; `nil` never connects; a value connects after that delay.
- `AppEnvironment.makeCameraLink()` passes `nil` under `-SNAPEYE_UITEST`, unless `-SNAPEYE_CAMERA_CONNECT_AFTER <seconds>` is given.
- Reason: today the fake connects at once and the answer card stays on screen. The answer panel now leaves on connect, and `testCameraAnswersAnOfferLink` needs `answer-code` and `copy-code` to stay.

## 5. Upright picture

### 5.1 One preview view

`ViewfinderView(session:device:fit:)`, a `UIView` backed by `AVCaptureVideoPreviewLayer` (`.resizeAspectFill`, or `.resizeAspect` with Fit).

- Try: `LocalCameraPreview.session`. Session: `RTCCameraVideoCapturer.captureSession`, which `WebRTCCameraLink` exposes with the active device. `RTCPreview` and its Metal view are removed from this screen.
- It owns an `AVCaptureDevice.RotationCoordinator(device:previewLayer:)`, observes `videoRotationAngleForHorizonLevelPreview` and sets the layer connection's `videoRotationAngle`. It is rebuilt whenever the device changes (flip, interruption).
- `QRScanner` gets the same coordinator on its own layer.
- The front camera is mirrored on screen in every mode, by the preview layer. Sent frames are never mirrored.

### 5.2 Sent frames

`WebRTCCameraLink` puts a forwarding `RTCVideoCapturerDelegate` (`UprightStamp`) between the capturer and the video source. Each frame is re-made with rotation `CameraUpright.quarterTurns(videoRotationAngleForHorizonLevelCapture)`. The angle is a lock-protected cached value updated by observation and read on the capture queue.

Until the coordinator first reports, the stamp uses `CameraUpright.angle(interface:position:mount:)` from the window's interface orientation, so a phone that starts lying flat is sent the way its screen is laid out. Picture size still switches between 1080 x 1920 and 1920 x 1080 when the phone turns. Receivers are unchanged.

The turn is put on the capture connection (`videoRotationAngle`, the system's capture angle for that camera as the device is held; never mirrored, a front camera included), and a frame is stamped with only what the connection did not turn (`CameraUpright.remainingTurn`). A front camera's sensor is mounted differently from a back one's, and the system's own turn does not depend on knowing how.

### 5.2a Lens choice

A device with more than front and back (ultra wide, telephoto) replaces Flip by a menu of its lenses (`CameraLenses`, from the system's list of cameras, never a list of models): the same side control, same identifier, floating, nothing reserved. Choosing one changes the capture only; the connection stays. With two lenses Flip stays a toggle. Android and the browser page do the same from what their systems report.

### 5.3 Pure functions

New `apple/SnapEyeKit/Sources/SnapEyeKit/CameraUpright.swift` and `CameraLayout.swift`, with no AVFoundation or UIKit types.

```swift
public enum CameraUpright {
    public enum Interface: Sendable, CaseIterable { case portrait, upsideDown, landscapeRight, landscapeLeft }   // landscapeRight: home indicator on the right
    public enum Position: Sendable, CaseIterable { case back, front }
    public enum Mount: Sendable { case phone, level }   // level: a Mac's or an external camera, already upright
    public static func angle(interface: Interface, position: Position, mount: Mount) -> Int
    public static func quarterTurns(_ degrees: Double) -> Int   // snaps to 0, 90, 180, 270; same rule as CameraSources.quarterTurns
}
public enum CameraLayout {
    public enum Edge: Sendable { case bottom, left, right }
    public static func controlEdge(size: CGSize, phone: Bool, interface: CameraUpright.Interface) -> Edge
}
```

| Interface | Back | Front |
|---|---|---|
| portrait | 90 | 90 |
| upsideDown | 270 | 270 |
| landscapeRight | 0 | 180 |
| landscapeLeft | 180 | 0 |

`mount == .level` always gives 0. `CameraSources.quarterTurns` may call the shared one; its behaviour must not change.

## 6. Accessibility

- **Labels:** every icon control has the label in 3.2. The round control's label is its caption. About keeps "About and support". The picture is one element, "Camera picture". The pill is a static text.
- **Order** (`accessibilitySortPriority`): pill, panel contents, round control, Microphone, Flip, Fit, Dim, strip, About. Entering scanning, Try or a session moves focus to the pill. State changes announce the pill text.
- **Strip:** tab-bar trait, selected trait, position in the value ("2 of 4"). The drag has an adjustable equivalent on the container.
- **Escape gesture:** cancels scanning, leaves Try.
- **Targets:** at least 44 x 44; round control 88.
- **Dynamic Type:** captions stop at `.xxxLarge` with the large-content viewer; strip as 1.5; panels as section 4.
- **Reduce Motion:** no cross-fades, no turning arc, no panel fade. **Reduce Transparency:** glass and scrims become solid `StudioTheme.surface`.
- **Contrast:** text over the picture always sits on glass or the scrim; captions use `text`, never `muted`. No hue between 30 and 70 degrees anywhere.

## 7. Strings (English)

New strings go in `apple/Localization/fragments/ios-camera-redesign.json`, all nine languages, then `python3 apple/scripts/l10n.py merge` and `check`. Reuse an existing key wherever the catalogue already has the words ("Cancel" and "Off" exist). No names of other products or platforms. Translations are drafted by the builder; no review by native speakers is claimed.

**Reused unchanged:** Camera · Remote · Capture · Studio · Use this phone as a camera · Use this Mac as a camera · Scan code · Scan SnapEye's code · Cancel · Paste the link or code · Start camera · Try without a computer · Sample: not sent anywhere · Flip camera · Microphone · Back to pairing · Stop · Starting… · Waiting for the computer · Streaming · Reconnecting… · Send this code back to your computer · In SnapEye, paste it into the answer box, or let the computer scan this QR code. · Copy · Copied · Share · Dim screen while streaming · Streaming. Tap to wake. · About and support · A paired computer receives this picture and your sound, and can put it on the program. · Allow the camera in Settings to see yourself here. · This device has no camera, so a sample picture is shown. · No camera is available. · the error texts from `CameraSession`.

**New:**
- N1 "Scan the code SnapEye shows on your computer, or paste its link. The picture and sound go only to that computer, which may record or stream them."
- N2 "Scan the code SnapEye shows on the other computer, or paste its link. The picture and sound go only to that computer, which may record or stream them."
- N3 "Connection lost. Make a new code on your computer, then scan it."
- N4 "SnapEye cannot use the camera. Allow the camera in Settings to send a picture."
- N5 "Allow the camera in Settings to scan a code, or paste the link instead."
- N6 "This device has no camera. Paste the link instead."
- N7 "Open Settings"
- N8 "The microphone is off in Settings, so the computer gets no sound."
- N9 "QR code of your answer"
- N10 "Flip" · N11 "Dim" · N12 "Fit" · N13 "Fill" · N14 "Show the whole picture" · N15 "Fill the screen"
- N16 "Screens" · N17 "Camera picture" · N18 "Choose camera" · N19 "Wake the screen"

**No longer shown here** (leave the keys in the catalogue): Phone camera · This Mac as a camera · the two long start-card paragraphs · Ready · Connection lost (as a pill).

## 8. Identifiers

- **Kept, same element type:** `camera-input` (text field) · `start-camera` · `scan-camera` · `try-camera` · `stop-camera` · `copy-code` · `try-camera-flip` · `try-camera-back` · `flip` (buttons) · `answer-code` · `camera-error` (static texts) · `try-camera-picture` · `try-camera-badge` · `demo-picture` · `dim-overlay` · `status` · `open-settings`.
- **Changed:** `scan-camera`, `stop-camera` and `try-camera-back` are the round control in its states · `scan-camera` no longer opens a sheet · `try-camera-badge` no longer also carries `status` · `status` does not exist on the first screen · `demo-picture` shows for any link that is not the real one · `try-camera-mic` is removed.
- **New:** `camera-root` · `camera-preview` · `camera-controls` · `camera-safe-area` (invisible marker) · `mode-strip` · `mode-camera|remote|capture|studio` · `camera-panel` · `scan-cancel` · `camera-mic` (switch) · `camera-fit` · `camera-dim` · `camera-choice` · `answer-qr` · `share-code` · `camera-open-settings`.

## 9. Android and the browser page

The same screen, with each platform's own start flow kept.

### 9.1 Android (`ui/CameraScreen.kt`, `SnapEyeApp.kt`, `camera/PhoneCameraService.kt`, theme)

- **Shell:** the Camera tab is always dark with the teal accent. The video renderer (`camera-preview`) fills the window under the system bars, aspect fill; Fit switches to aspect fit. Front preview mirrored on screen only. Remove the sink before release.
- **Control edge:** bottom when height >= width, otherwise the end side. Same order and metrics as section 2, inside the safe-drawing insets. No vertical scroll anywhere on the tab. No control over the exact centre of the preview (`CameraPreviewTest` samples that pixel).
- **Navigation:** on the Camera tab the navigation bar is not composed. The control edge carries the word strip (Camera · Remote · Capture · About, Android's four) bound to the same tab state, with the `tab-*` tags kept on the strip items. Other tabs keep the bar.
- **Round control:** idle "Start the camera" (`start-camera`, teal), through the existing rationale dialog, texts unchanged. Live: "Stop" (`stop-camera`, red square), reachable without scrolling.
- **First panel:** the intro text, then "Try it on this phone" (`try-camera`) with its "Nothing is sent anywhere." line. The Back and Front buttons go; Flip (`flip`) exists while live.
- **Live panels,** floating in the free area: connect (`offer-field`, `make-code`, scan, `error`), then the answer (`answer-code`, `copy`, share), hidden once streaming. `show-connect` opens the connect panel from Try.
- **Pill:** `phase`; `sending` when streaming. In Try, `sample-note` stays visible the whole time.
- **Side controls:** Flip · Fit · Microphone · Dim, with captions. Microphone opens the existing input picker as a popup (`input-picker`); the level shows as a ring around it (`camera-level`). The second picker on the idle card goes.
- **State:** try or real, facing, pasted link, answer code and error move into the service's state flows, so rotation and tab changes lose nothing. No orientation lock.
- **Notification:** in Try, "Preview on this phone only. Nothing is being sent."; before a computer connects, "Camera on. Waiting for a computer."
- **Unchanged:** `Upright.kt` maths, the foreground service, the wake lock, pairing.
- **Known difference:** no live picture before Start, and scanning stays in the connect panel (the service and rationale rules require it).
- **Strings:** `values/` and all eight `values-*` folders.
- **Tests:** drop `performScrollTo()` on `stop-camera` and `input-picker` in `StoreShotsTest.kt` and `AudioInputTest.kt`. New `CameraGalleryTest` (still-camera override; rotation frozen at 0 and 90 and unfrozen afterwards): preview bounds equal the root bounds; `stop-camera` and `flip` are displayed inside the root and do not meet the strip; no node has a scroll action; the answer code and the Try label survive a rotation.
- **Workflow:** in `android.yml`, move the screenshot pull before the failing exit.

### 9.2 Browser page (`docs/app/camera/index.html`, `camera.js`, `docs/app/sw.js`)

- **Shell:** always dark and teal. `body` is 100dvh with no overflow. `#preview` is fixed to the viewport, `object-fit: cover` (`contain` with Fit), mirrored by CSS only when facing the person. No rotation code.
- **Top row:** floating glass row with the brand link and `#pill`.
- **Control edge:** bottom in portrait, right in `@media (orientation: landscape)`, padded by the safe-area insets.
  - Round control: `#start` ("Start the camera", teal, at least 72 px, disabled without a valid code) before the stream; `#stop` after (red square; its accessible name and visible caption both stay "Disconnect", so the language tests still match).
  - Side controls with captions: `#flip`, new `#mic` (`role="switch"`, toggles the audio track's `enabled`), new `#fit`.
- **Panels,** floating in the free area on a 55% scrim:
  - Pairing: the `h1` "Use this phone as a camera" (unchanged), the privacy line, `#note`, `#pair` (`#pair-code`, `#pair-use`, `#scan`), the "Open SnapEye" link. `#scan-view` fills the viewport while scanning.
  - Answer `#answer`: `#code`, `#answer-qr` (beside the text in landscape; module size at least 3 px, quiet zone kept), `#copy`, `#share`. Hidden on connect, as today.
  - A panel may scroll inside itself on a very small viewport; the page never does.
- **Not added:** no strip (the page has no destinations) and no Try mode. Start stays impossible without a code; pairing is unchanged.
- **Strings:** `docs/app/i18n/fragments/web-app.json` and the eight language files. Bump the cache name to `snapeye-app-v3`.
- **Tests:** `mobile.mjs` at 390 x 844, 844 x 390, 820 x 1180 and 1180 x 820: the page's scroll height is no more than the viewport; `#preview` equals the viewport; `#start` (then `#stop`, `#flip`, `#mic`, `#copy` after Start, on the two engines that can start) are inside the viewport and do not overlap.

## 10. Tests

Everything runs in GitHub CI only: `scripts/ci/try.sh apple.yml|android.yml|ci.yml <name>`, one lane at a time, waiting in the background and reading the conclusion with `gh run view`. Local checks: `swift build` in `apple/SnapEyeKit`, the l10n check, `node --check docs/app/camera/camera.js`.

### 10.1 Unit (SnapEyeKit)

- `CameraUprightTests`: the full table (4 interfaces x 2 positions) for `.phone`; all eight give 0 for `.level`; `quarterTurns` over `[0, 90, 180, 270, 360, -90, 89.9, 271]` gives `[0, 90, 180, 270, 0, 270, 90, 270]`.
- `CameraLayoutTests`: iPhone portrait; iPhone landscape both ways (right, left); iPad portrait and landscape; a 320 x 700 Slide Over; a wide Mac window; width equal to height (bottom).
- `FakeCameraLink(connectAfter: nil)` never yields connected; the default still does.

### 10.2 UI (`SnapEyeUITests.swift`, iPhone and iPad jobs)

Helper `assertCameraLayout(state:)`, run in portrait and landscape (both landscapes on iPhone), restoring portrait in `defer`. In each of first screen, scanning, Try, waiting and streaming:

1. `app.scrollViews.count == 0`, and no table or collection view.
2. `camera-preview` frame equals `app.windows.firstMatch.frame` within 1 pt.
3. The round control for the state and every visible side control exist, are hittable, are at least 44 x 44, and lie inside the `camera-safe-area` marker's frame.
4. The four `mode-*` buttons are hittable and meet neither the round control, nor a side control, nor `camera-panel`. `camera-panel` does not meet `camera-controls`.
5. No tab bar element is hittable on the Camera screen; one is hittable again after `openTab("Remote")`.
6. In Try, `try-camera-badge` is hittable.
7. A swipe up on the picture changes no frame.
8. Round control centre: bottom quarter in portrait; within 140 pt of the side edge in landscape.

New tests:
- `testCameraLayoutPortrait`, `testCameraLayoutLandscape`.
- `testStripSwitchesScreensAndBack`: strip to Remote, tab bar to Camera, strip to Studio, tab bar to Camera, one drag on the strip.
- `testAnswerPanelLeavesWhenStreaming` (`-SNAPEYE_CAMERA_CONNECT_AFTER 4`): `answer-code` exists, then is gone; `status` reads Streaming; `camera-mic`, `flip`, `camera-dim` hittable; the dim overlay covers the window and one tap clears it.
- `testBadCodeStaysOnTheFirstScreen`: `camera-error` and `camera-input` exist, `stop-camera` does not.
- `testKeyboardKeepsTheFieldVisible` (landscape): `camera-input` and `start-camera` hittable with the keyboard up.
- `testScanIsInTheViewfinder`: tap `scan-camera`; no sheet; `scan-cancel` and `status` exist; cancel returns `scan-camera`.

Existing tests:
- `testCameraAnswersAnOfferLink`, `testCameraRejectsGarbage`, `testEveryTabIsReachableWithoutPaging`, `testSettingsShowsSupportFeedbackVersionAndPrivacy` and `openTab` should pass unchanged.
- `testCameraCanBeTriedWithoutAComputer`: the microphone assertion becomes `XCTAssertFalse(app.switches["try-camera-mic"].exists)`.
- `StoreCaptureTests.testPhoneCameraPairingAndRunning`: launch with `-SNAPEYE_CAMERA_CONNECT_AFTER 6`; shoot pairing when `answer-code` appears and running when `status` reads Streaming; remove the swipe loop.

### 10.3 Screenshot gallery (uploaded on every run)

- **iOS:** `testGalleryOfTheCameraScreen`, skipped unless `SNAPEYE_GALLERY` names a folder. Launch: `-SNAPEYE_UITEST -SNAPEYE_DEMO -SNAPEYE_TAB camera -SNAPEYE_CAMERA_CONNECT_AFTER 6`. Files `<device>-<name>-<portrait|landscape>.png`, written upright, also attached with keep-always.

| Name | Shows |
|---|---|
| `camera-start` | first screen |
| `camera-start-keyboard` | field focused |
| `camera-start-error` | bad code |
| `camera-start-de` | first screen in German (longest strings) |
| `camera-scan` | scanning with the reticle |
| `camera-try` | Try with its badge |
| `camera-pairing` | answer panel |
| `camera-live` | streaming |
| `camera-live-fit` | streaming with Fit on |
| `camera-dim` | dim overlay |
| `camera-about` | About sheet open |
| `remote-after-camera` | Remote with the tab bar back |

  Each in portrait and landscape on the iPhone and iPad jobs: 48 pictures.
- **`apple.yml`:** add `TEST_RUNNER_SNAPEYE_GALLERY: ${{ runner.temp }}/gallery` to the UI-test step, and an `if: always()` upload step `gallery-ios-${{ matrix.device }}` with the same pinned upload action, 14 days, warn when empty.
- **Android:** `gallery-camera-{start,try,pairing,live}-{portrait,landscape}-WxH.png` in the existing pulled folder (8 pictures).
- **Web:** `visual.mjs` writes `out/<browser>/gallery/camera-{start,answer,live}-{390x844,844x390,820x1180,1180x820}.png` (12 per browser; the started states only on the engines that can start).

The gallery proves layout only. The stand-in picture is drawn in view space, so it cannot show a sideways camera.

### 10.4 Owner check on hardware

CI cannot prove picture orientation. On an iPhone and an iPad, in Try and paired, front and back camera, in portrait, both landscapes, lying flat and with rotation lock on: the preview and the computer's picture are upright. The same on a Mac running the iPhone app.

## 11. Build order

Each step is one or more commits on main by explicit path, never pushed, each verified in CI before the next.

1. **Kit:** `CameraUpright.swift`, `CameraLayout.swift`, their tests, `FakeCameraLink(connectAfter:)`.
2. **iOS screen:** `CameraScreen.swift` (states and layout); new `CameraChrome.swift` (round control, side controls, strip, pill, panel); new `Viewfinder.swift`; `QRScanner.swift` (rotation, front, denied message); `WebRTCCameraLink.swift` (session and device exposure, `UprightStamp`, access request, multitasking access); `RootView.swift` (`AppTab.visible`, dim overlay); `SnapEyeApp.swift` (`cameraDim`, connect-after argument); the strings fragment and merged catalogues.
3. **iOS tests:** UI tests, gallery, `apple.yml` steps, `StoreCaptureTests`. Read the gallery; apply plan 2 of 1.4 if needed.
4. **Android** (9.1) with its tests and the workflow pull order.
5. **Browser page** (9.2) with its tests and the cache bump.
6. **Docs:** a pointer to this file in `STUDIO-POLISH.md`, a CHANGELOG entry.

Not touched: the Remote, Capture and Studio screens, `Screen`, `StatusPill`, pairing (`PhoneCode`, `CameraSession.start`), tags, release and store workflows, store metadata.

## 12. Not in this pass

Lens chips, pinch zoom, torch and tap to focus. The picture takes no gestures, and the inner side of the control edge is left clear, so they can be added later without moving anything. Re-shooting the store pictures of this screen is a release decision.

## 13. Known risks

1. Hiding the tab bar on one tab is unproven on iPad; plan 2 in 1.4 is the answer, and the layout test is the guard.
2. Real picture orientation is hardware-only (10.4). If the front camera in landscape arrives upside down, the capture-angle stamp is the place to look.
3. Moving the preview onto the capturer's session: the capturer reconfigures on flip and interruptions, so the view must rebuild its coordinator each time. Going from scanning to a session may show a brief dark frame.
4. Fill hides part of what is sent (about 18% on a tall iPhone, 25% on an iPad in landscape). Fit is the remedy and is off by default.
5. The strip on Camera and the tab bar elsewhere are two drawings of one navigation. On an iPad the position changes when leaving Camera. `remote-after-camera` is in the gallery so this can be judged.
6. The smallest iPhone in landscape is tight for long translations; `camera-start-de` and the keyboard picture are the check.
7. Android carries the most change (state into the service, no navigation bar on one tab).

## 14. Decisions made on the owner's behalf

Each can be reversed in one place; the reason is why it was chosen.

1. **The modes are Camera, Remote, Capture, Studio** (not "To computer / Try here"). They are what the device is being used as, which is what a camera's word strip means; Try is a demo of the same camera, not a peer mode, and making it one would bury the exact label App Review relies on.
2. **The strip replaces the tab bar on the Camera screen only.** Remote, Capture and Studio keep today's bar, and the iPad sidebar option survives. Rewriting navigation for every screen (proposal A) was the riskiest part of any plan and the owner complained only about the bar over the picture.
3. **The camera is off until the person asks** (Scan code, Start camera, Try). Privacy, the system camera indicator, and Android, whose rules forbid a live picture before Start.
4. **Scanning happens in the viewfinder,** started by the round control. That is how a camera reads a code; a sheet over a camera screen is a second camera screen. Remote keeps its sheet.
5. **In iPhone landscape the control edge is the home-indicator end** (left or right). The round control stays under the same thumb either way round, as in the system camera. iPad and Mac use the right edge. One function (`CameraLayout.controlEdge`) to change if the owner wants always-right.
6. **Fill by default, with a captioned Fit control.** The owner asked for full screen; Fit shows exactly what the computer receives, since fill hides up to a quarter of it on an iPad.
7. **Side controls carry short captions** (Flip, Fit, Microphone, Dim). Every control must be obvious; icon-only circles are not.
8. **The Try microphone switch is removed.** It changed nothing, which broke the "obvious" rule. Try still opens no microphone.
9. **Stop is immediate, no confirmation,** as today and as a camera's stop works. A stream is restarted by scanning a new code.
10. **Connection lost returns to the first screen with a message,** no retry button: the old code cannot be reused, so a retry would mislead.
11. **Lens chips, zoom, torch and tap to focus are left out of this pass,** with room kept for them, so the redesign lands in one pass.
12. **The first-screen sentence is shortened** to one that still says the picture and sound go only to the paired computer.
13. **The browser page gets the layout and controls but no Try mode and no strip:** it has no other screens, and pairing must stay impossible without a code.
14. **The UI-test fake link stops connecting by itself** unless told to, so the answer panel (which now leaves on connect) can be tested and photographed.

## 15. Review round (second review of the built screen)

What the review found and what was done, by platform. Everything here is checked only in CI and its galleries; nothing was run on a device.

**Browser page.** (a) Panels no longer clip: `camera.js` drops the least important lines of a panel one at a time until it fits (open link, keep-open line, title, privacy line; QR code, then step 2's detail), and a test asserts a panel's content is as tall as its box at every size. (b) The code box is exactly two whole lines, with the whole code in Copy, Share and the QR code, like the apps. (c) One status: the pill says where things stand (Not started, Ready, Scanning, Waiting, Connected); the line that repeated the panel, and the second "connected" line, are gone. (d) "Use this code" is the loud button only once the field holds a code, so Start is not a second primary. (e) Scanning has no panel: the round control becomes "Stop scanning" where Start was, and the pill says Scanning. (f) The control edge is five equal places with every circle on one line and every caption under its circle; landscape rows are 68 px (62 px in a window under 430 px high) so no caption touches the circle below. (g) The Connected chip is dark glass so it reads on a bright picture. New states photographed: German, light colour scheme (the page stays dark), refused camera, browser without the link feature, mic muted, Fit in landscape.

**iPhone and iPad.** (a) The sent frames' flat-device test now reads face up or face down only (an unknown reading is not flat) and the device-orientation notifications are switched on first; the stamp's `trusted` flag is under its lock. (b) In Try and scan the side controls sit either side of the round control, so the row is balanced; a line of air sits between the hint and the row. (c) The privacy line and Try stay on the first screen while typing unless the window is under 330 pt high (a phone on its side with the keyboard up). (d) While the keyboard is up the control edge fades out and cannot be tapped, so no glow shows through the keyboard. (e) The shade behind the edge is eased and wider, so no band is visible. (f) Leaving the app wakes a dimmed screen. (g) Remote and Capture are dark like the rest of the app (one dark app; the accent gradient of those two screens is still the older indigo-to-teal and is the open design question). (h) The Try hint says "Pair a computer and it receives this picture and your sound..." since Try sends nothing. (i) A UI test lays the app out in a 375x667 and a 667x375 window (`-SNAPEYE_WINDOW`, tests only) for the smallest phones, on the simulators there are.

**Android.** Try's round control is neutral (not the red of a recording) and its "Connect to a computer" chip sits where a panel would, not on the row of controls; the status pill has side margins. The emulator turns its screen but not its motion sensor, so a gallery picture taken with the screen on its side looked sideways: the test now says the phone is turned with its screen (`UprightObserver.physicalOverride`, tests only), as a real phone is. Fit and Dim are photographed.

**Judged not defects.** The info button is at the leading top in landscape and the trailing top in portrait so it never sits above the control column. An Android panel in a 320 dp high landscape window drops its title, as designed (the privacy line stays). The Android and iPhone answer code is shown cut in the middle or at the end; Copy, Share and the QR code carry it whole.
