# The Mac as a camera hub (design and size estimate; not built)

Owner direction, 2026-12-08: the Mac client acts as a relay for USB and other connected cameras, a hub whose feeds go to a master
SnapEye Studio on another machine. Not for 1.0.0. This page is the design and the size.

## What it is
A small mode of the native Mac app (menu bar item "Share cameras"). Each camera the Mac can see (built-in, USB, capture card,
Continuity) can be switched on for sharing. The master Studio, on another computer, lists the hub's cameras as sources next to its
own and phone cameras. A hub never mixes or records; it captures, encodes and sends.

## Pieces that already exist
* Mac camera capture with upright orientation and the engine's rotated-frame API (`MacCameras`, `MacCameraCapture`).
* Phone-as-camera over WebRTC with pairing codes (a hub is a phone camera that has no phone; same offer/answer, same code scheme).
* The remote's encrypted, paired device list (pinned TLS 1.3 key, per-device secret, Allow prompt): the trust model for who may pull.
* The engine's external sources (`source_add` kind external) and `live_decode` for incoming H.264.

## Design
1. **Discovery and pairing.** The hub shows a pairing code (QR and link, like the phone remote). The master's "Add a camera hub"
   takes it, the hub's owner presses Allow on the hub, and the master stores the hub's pinned key. Same code and storage as the
   phone remote, in the `snapeye-remote` crate, with a new device role `hub`. No cloud, no relay server: LAN or the user's own VPN.
2. **Transport.** One WebRTC peer connection per paired master per camera (video H.264 hardware encoded by VideoToolbox, no audio
   in the first version), signalled over the paired TLS channel. The hub captures each camera once and fans out to masters.
3. **Orientation and controls.** The hub sends the camera's upright rotation with each picture (as the phone does); crop, mirror
   and turn are the master's per-source settings (`source_orient`) and persist in the master's project.
4. **Master side.** A hub camera is a source of kind external fed by the live-decode path; it appears in the Sources list under the
   hub's name, with a "hub offline" state when the link drops (the engine already holds the last picture and shows the badge).
5. **Security.** Per-device authorization and encryption are required (nothing plain over the network); a hub shares only the
   cameras switched on, shows a menu bar indicator while any is being pulled, and "Remove" on the hub revokes a master.

## Size estimate (one person, with the existing pieces)
| Part | Work |
|---|---|
| Hub mode in the Mac app: list, switches, indicator, pairing UI (reuse PhonePairing) | 3 days |
| Hub role in `snapeye-remote` (pairing, device list, signalling over the TLS channel) | 3 days |
| Capture fan-out and H.264 encode per camera (VideoToolbox, reuse `LiveEncoder`) | 3 days |
| Master: discovery list, source wiring through `live_decode`, offline state | 3 days |
| Tests: loopback hub-to-master on one machine, wrong key, revoked, camera unplugged; CI wave | 3 days |
| Windows/Linux hub (same role on the Rust side) | 5 days, later |
About **15 working days for Mac hub plus a Mac/Windows/Linux master that already runs the Rust engine**, 20 with Windows/Linux hubs.

## Risks and open questions
* Latency over Wi-Fi with several 1080p30 cameras: the first version caps at 720p30 per camera on Wi-Fi; wired is better.
* macOS permission prompts when the hub runs in the background (camera access shows the system's green light while pulled).
* Mac App Store sandbox needs the local-network entitlement and an incoming-connections entitlement; the Direct build is simpler.
* Not decided: whether the hub can also share its microphone (leaning yes, as a second version).
