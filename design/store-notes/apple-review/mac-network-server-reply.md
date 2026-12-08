# Reply to the automated message about com.apple.security.network.server (Mac app; draft, not sent)

Reply to that message in App Store Connect, and the same facts are in the Notes field of App Review Information
(`../apple-review-notes.txt`).

---

Hello,

The Mac app does need com.apple.security.network.server. It listens for incoming connections from the person's own
phone, in two features:

1. Phone remote. When the person turns on "Phone remote" in SnapEye's Settings and chooses "Pair a phone", the app
   starts a TLS 1.3 server on the local network (TcpListener in the app's Rust engine, started from
   PhoneRemote.swift). The SnapEye app on the person's iPhone or Android phone connects to it to start and stop a
   recording or to switch scenes in the Studio. A phone is accepted only after the person scans a one-time code that
   expires in two minutes, checks that a number matches, and chooses Allow on the Mac; each phone then has its own
   revocable credential. The server accepts nothing from unpaired devices, and it is off until the person turns it on.
2. Phone camera. When the person chooses "Phone camera", the app waits for the phone to send its camera picture
   over a peer-to-peer connection that the person starts by scanning a code.

The app also uses com.apple.security.network.client (streaming to a service the person types in, the phone-camera
helper and the links the person taps). No other listener exists.

Thank you,
Blaine Miller
