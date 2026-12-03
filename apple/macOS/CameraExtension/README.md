# SnapEye Camera (macOS camera extension)

A CoreMediaIO camera extension: "SnapEye Camera" appears in Zoom, Teams, Meet, OBS, FaceTime,
QuickTime and browsers. It shows what SnapEye writes into the shared frame ring and the no-signal
card when SnapEye is not feeding it. Pixel work and the ring are the same Rust code every platform
uses (`crates/studio-vcam`), reached through `crates/studio-vcam-ffi` (a static library with a small
C header).

## Files
- `main.swift`, `Provider.swift`: the extension (provider, device, one source stream, 720p30 default,
  up to 1080p60).
- `project.yml`: builds the extension alone (CI builds it unsigned). The ring reader is built by a
  pre-build step (`cargo build -p studio-vcam-ffi`).
- `Info.plist`, `SnapEyeCamera.entitlements`: sandbox, app group, Mach service name.

## What is and is not allowed (researched, to be confirmed at the first signed build)
- A camera extension is a *system extension*: it lives in the host app at
  `Contents/Library/SystemExtensions/*.systemextension` and the app asks macOS to activate it with
  `OSSystemExtensionRequest.activationRequest`. The user approves once in System Settings
  (Privacy and Security, then Login Items and Extensions, then Camera Extensions on recent macOS).
- The host app needs the `com.apple.developer.system-extension.install` entitlement (a restricted
  entitlement: it has to be in the provisioning profile) and the extension must be sandboxed with the
  same app group as the app. The app group id must start with the Team ID on macOS
  (`$(TeamIdentifierPrefix)com.blainemiller.snapeye`); the extension's Mach service name must start with
  that group id. Both are already in `Info.plist` and the entitlements here.
- Developer ID (notarised DMG): fine; this is the normal route for camera extensions.
- Mac App Store: camera extensions are supported for sandboxed apps with the above entitlements, but
  Apple's review rules for system extensions are not something this repo can verify; treat it as
  "to confirm at the first App Store submission" and keep the DMG build as the fallback. The
  extension is not required for any other SnapEye feature, so the App Store build can ship without it.
- The ring file sits in the shared app group container (`<group>/vcam/snapeye-vcam-camera.ring`).
  The app creates it with `studio_vcam::ring::Ring::create_file` and feeds it.
- Audio: SnapEye does not ship an Audio Server plug-in (that needs an unsandboxed install into
  `/Library/Audio/Plug-Ins/HAL` plus admin rights, which cannot be done from the App Store build).
  It sends program audio to a virtual device the user installs (BlackHole is free and open source).

## Manual checklist (the owner; CI cannot approve a system extension or run meeting apps)
1. Build the app with the extension embedded, signed with Developer ID, and install it in /Applications
   (system extensions only activate from /Applications).
2. Turn on "Virtual camera" in Studio. macOS shows "System Extension Blocked"; open System Settings,
   approve SnapEye Camera. The status line should go from "waiting for approval" to "on".
3. QuickTime Player, then File, then New Movie Recording, then pick "SnapEye Camera": the program picture shows.
4. Stop feeding (switch the virtual camera source off or quit Studio): the no-signal card shows.
5. Zoom, Teams, Google Meet (Chrome and Safari), OBS (Video Capture Device), FaceTime, Slack huddle:
   pick SnapEye Camera, check picture, no mirror surprises (use the mirror switch if the app flips it),
   and that 1080p30 and 720p60 are offered.
6. Quit SnapEye: the camera still lists but shows the no-signal card; remove it from the app's
   settings: it disappears from every app (`systemextensionsctl list` shows it gone).
7. Uninstall the app: `systemextensionsctl list` must not list SnapEye Camera afterwards.
