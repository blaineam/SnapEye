# Resolution Center reply (draft, not sent)

Paste everything below the line into the reply to "Guideline 2.1 - Information Needed" and attach the screen
recording (shot-list.md). It is the same text as the Notes field of App Review Information
(`../apple-review-notes.txt`), which the release pipeline sends, with a greeting.

For the Mac app's automated message about com.apple.security.network.server, reply to that message separately with
`mac-network-server-reply.md`.

---

Hello,

Thank you for the review. The screen recording is attached, and here are the answers to your seven questions in the same order. The same text is in the Notes field of App Review Information. Capture, camera, remote and the whole Studio are free; recording in Studio and going live are an optional in-app purchase (answer 7). No demo account is needed: the app has no sign-in.

1. SCREEN RECORDING
Attached to the Resolution Center reply: a physical iPhone, from launch, through every tab. No accounts (so no registration, login or deletion); no user-generated content shared between people. The only paid item is the optional plan in answer 7.

2. PURPOSE, AUDIENCE, PROBLEM, VALUE
SnapEye Studio is a pocket production studio for people who present, teach, record or live-stream. Problem: this normally takes several apps and hardware. Value: one app does it on the device, with no account or ads, and can also be a wireless camera and remote for the person's computer.

3. SET-UP AND MAIN FEATURES (no login; samples are built in)
On this device alone:
- Studio tab > Studio: a sample studio. Tap a scene, then Take or Cut to put it on air. Scenes: switch on a camera. Titles and Audio. Outputs: add a streaming destination. Record makes a recording (SnapEye folder in Files); it needs the optional plan (answer 7).
- Slides: the Slides button in Studio's side rail opens the Slides panel: a sample deck; Next steps through it, Present shows it on a second screen, Open slides... opens a deck; AirPlay and presenter view are there.
- Capture tab: Record screen, choose SnapEye Broadcast, Start; use any app; stop and return. Open the recording to trim a copy, save stills, or save to Photos.
- Camera and Remote tabs > Try without a computer: this device's camera on screen, sent nowhere; a sample remote.
With the free SnapEye companion app on a computer, same Wi-Fi (https://wemiller.com/tools/snapeye/):
- Camera: on the computer choose Phone camera, on the phone tap Scan code; give the computer the answer code shown.
- Remote: in the computer's Settings turn on Phone remote and choose Pair a phone; on the phone tap Scan code, allow Local Network, and Allow on the computer.

4. EXTERNAL SERVICES
None for core functionality: no authentication service, no AI service, no data provider, no analytics, no server of ours. The optional plan is handled by Apple's App Store (StoreKit). Network use is only:
- The person's own computer on the local network.
- Mac app only: it listens for connections (com.apple.security.network.server) for the person's phone (Phone remote, a TLS 1.3 server, and the Phone camera link), only after the person turns it on and allows that phone.
- stun.l.google.com:19302, a public STUN server, only while pairing the phone camera with a computer that asks for it. No video, sound or personal data is sent to it.
- A streaming service the person chooses and types in (RTMP, RTMPS, SRT or WHIP address and key), only after they press Go Live (needs the optional plan).
Speech recognition is on-device only. Nothing is downloaded as code or models.

5. REGIONS
The same in every region where it is available.

6. REGULATED INDUSTRY, THIRD-PARTY MATERIAL
Not a regulated industry. Third-party material:
- Fonts (Inter, Montserrat, Oswald, Bebas Neue, Playfair Display, Lora, JetBrains Mono, Pacifico, Noto Sans): SIL OFL 1.1.
- Four sample camera photos: Pexels (cottonbro studio), Pexels licence.
- Code: WebRTC (BSD-3-Clause), MillerKit (MIT).
Sample graphics, sound and slides are ours. Open source: https://github.com/blaineam/SnapEye (AGPL-3.0).

7. IN-APP PURCHASE
One optional SnapEye Studio plan unlocks, in Studio, recording the program (and each camera) and going live, which includes sending the picture out: the virtual camera and microphone, the program monitor window, and the program or slides on another screen (each is labelled "Part of the Studio plan" and shows a lock without it). Everything else works without it, including the rest of Studio. Products: com.blainemiller.snapeye.studio.monthly, com.blainemiller.snapeye.studio.yearly (7-day free trial), com.blainemiller.snapeye.studio.lifetime; group "Miller Suite" (also includes Studio): com.blainemiller.snapeye.suite.suite.monthly, com.blainemiller.snapeye.suite.suite.yearly, com.blainemiller.snapeye.suite.ultimate.monthly, com.blainemiller.snapeye.suite.ultimate.yearly.
Paywall: Studio tab, press Record or Go live. Restore Purchases is on the paywall and in settings. Review with a sandbox purchase; no demo account.

Thank you,
Blaine Miller
