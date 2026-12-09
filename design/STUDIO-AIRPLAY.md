# AirPlay for presentation mode: what is possible, per platform

Status: research done 2026-12-02. Claims marked (verify) rest on Apple documentation read from
memory or on forum reports and must be checked on a real device before release. Nothing here
has been tried against an Apple TV yet; that is on the manual list in `RELEASE-GATE.md`.

## The short version

| Platform | AirPlay from SnapEye | How |
|---|---|---|
| iPhone, iPad (native app) | Yes | System route picker (`AVRoutePickerView`). Slides go to the TV as an **external display scene** (a second screen, not mirroring) so the audience sees slides while the operator keeps controls. |
| Mac (native app) | Yes, as a monitor | An AirPlay display chosen in System Settings > Displays appears to macOS as an ordinary monitor, so the normal "window on a selected monitor" output works with no AirPlay code in SnapEye. Mirroring also works but shows the operator screen. |
| Windows | **No** | No legitimate sender path (below). Use: Chromecast, NDI to a PC that drives the screen, Miracast (shows up as a monitor), or HDMI. |
| Linux | **No** | Same as Windows. Miracast is not reliable on Linux; use HDMI or Chromecast. |
| Android | No AirPlay. Cast and the OS's own "Smart View/Cast screen" (shows up as a display). |
| Browser (SnapEye web app) | No from the page itself. Safari has a native AirPlay button on `<video>` elements, so a user can AirPlay a Safari tab to an Apple TV from Safari's own menu. |

The browser slides output is for the computer that runs Studio only: over the network it could not be
made safe. To reach a TV use a cable, Chromecast, AirPlay (Apple) or NDI.

## Why not Windows and Linux

* AirPlay screen mirroring and AirPlay video are authenticated with **FairPlay**, a proprietary
  scheme. A receiver (an Apple TV, a Mac, a smart TV with AirPlay) accepts a mirroring sender only
  after that handshake. Apple documents receivers through its licensed AirPlay SDK (MFi programme);
  it publishes no sender specification and no licence for senders outside its own operating systems.
* Open-source projects implement the **receiver** side (UxPlay, RPiPlay, Shairport Sync) and the
  audio-only RAOP/AirPlay 2 audio sender side. A few experimental sender libraries exist for
  audio. We found no maintained open-source implementation of the **video/mirroring sender** that
  authenticates to an unmodified Apple receiver without reproducing FairPlay (verify: search
  again before the release; the landscape changes).
* Reproducing FairPlay by reverse engineering to ship a sender in an AGPL app would carry legal
  risk (anti-circumvention law) and breaks whenever Apple changes the handshake. We do not do it.
  This is a product and risk decision for the owner; it is stated here so it is not silently
  skipped.

So on Windows and Linux the UI hides the AirPlay output and the "Cast and wireless" help text says
what to use instead (list above). Wireless displays that the OS exposes as monitors (Miracast on
Windows) need nothing from SnapEye.

## Several AirPlay outputs at once on a Mac (answer for the owner, 2026-12-08)

* **Wired and other displays: any number.** The Mac's Displays list in SnapEye shows every connected display and any of them can
  show the audience picture, the presenter picture, or be off, several at once (changed 2026-12-08: choosing the audience picture
  on a second display no longer takes it off the first).
* **AirPlay displays: believed to be one at a time, not proven.** macOS lets a Mac use one AirPlay display as an extended or
  mirrored screen at a time through System Settings > Displays or Screen Mirroring; I know of no supported way to attach two
  AirPlay screens to one Mac at once. Treat "two Apple TVs from one Mac at the same time" as not possible until it is tried on real
  hardware. What does work: one AirPlay display (it appears as an ordinary monitor in the list) plus any wired displays, and the
  Program monitor window on top. Several rooms for sound only is a different thing (AirPlay 2 multi-room audio through the system
  route picker), and does not carry this picture.
* **Which build:** this is the native Mac app. The iPhone/iPad app running on a Mac is an iOS app: it sees the Mac's displays as
  external screens through UIKit, AirPlay and the route picker are the system's, and it has no per-display window placement or
  full-screen program monitor. Use the native Mac app for displays.

## What the Apple apps do (owned by the iOS and macOS workers)

* **iOS and iPadOS**: add an `AVRoutePickerView` for choosing the receiver. Audio and video
  routes use AirPlay media routing; for slides we want the **external display** role: when
  a `UIWindowScene` with role `externalDisplayNonInteractive` connects (iOS 16+; verify), put the
  `Feed::Main` picture in it. When the route is mirroring instead, the same picture is shown
  full screen in the app's own presentation view. The picture is a stream of PNG/JPEG frames from
  `studio-slides` or a Metal-drawn copy of the slide model; the engine already renders both.
* **macOS**: nothing AirPlay-specific. Monitors from AirPlay appear in `NSScreen.screens`; the
  per-monitor output list and the identify button handle them like any display. Stage display on a
  second AirPlay screen works the same way.
* Both apps expose AirPlay as an `OutputKind::AirPlay` entry that is only listed when the system
  reports a route; its availability string comes from `studio_slides_out::airplay::availability()`.

## What the code does today

* `studio-slides-out::airplay::availability()` returns `Available` (Apple platforms, native
  shell required) or `Unavailable(reason)` with the text above. The reason is shown in the output
  picker's help, never hidden.
* Nothing opens a network connection to an AirPlay device. A test asserts the Windows and Linux
  answers carry the alternatives list so the UI cannot drift from this document.

## Manual checks for the owner

1. iPhone/iPad app to an Apple TV: external display scene shows the slide while the phone shows controls.
2. Mac with an AirPlay display added in System Settings: output picker lists it, identify flashes there.
3. Safari on the Mac itself showing the browser output, sent to an Apple TV through Safari's AirPlay menu.

## Sources

* Apple, AVRoutePickerView: https://developer.apple.com/documentation/avkit/avroutepickerview
* Apple, AVRouting: https://developer.apple.com/documentation/avrouting
* Apple developer forums on AirPlay as a second screen versus mirroring: https://developer.apple.com/forums/thread/108068
* Open-source receivers: UxPlay (github.com/FDH2/UxPlay), RPiPlay (github.com/FD-/RPiPlay), Shairport Sync (github.com/mikebrady/shairport-sync). RPiPlay's README discusses the legal position of receivers; it is the author's view, not a ruling.
* Overview with the protocol history: https://en.wikipedia.org/wiki/AirPlay
