# Resolution Center reply (draft, not sent)

Paste everything below the line into the reply to "Guideline 2.1 - Information Needed" and attach the screen
recording (shot-list.md). It is the same text as the Notes field of App Review Information
(`../apple-review-notes.txt`), which the release pipeline sends, with a greeting.

For the Mac app's automated message about com.apple.security.network.server, reply to that message separately with
`mac-network-server-reply.md`.

---

Hello,

Thank you for the review. The screen recording is attached, and here are the answers to your seven questions in the
same order. The same text is in the Notes field of App Review Information. No demo account is needed: the app has no
sign-in.

1. SCREEN RECORDING
Attached to the Resolution Center reply: a physical iPhone on the latest iOS, from launch, through every tab. The app has no account registration, login or account deletion (there are no accounts); no user-generated content shared between people, so nothing to report or block; and no paid content.

2. PURPOSE, AUDIENCE, PROBLEM, VALUE
SnapEye Studio is a pocket production studio for people who present, teach, record or live-stream (teachers, trainers, speakers, creators). Problem: this normally takes several apps and extra hardware. Value: one free app does it all on the device, with no account or ads, and can also be a wireless camera and remote for the person's own computer.

3. SET-UP AND MAIN FEATURES (no login, no sample files: samples are built in)
On this device alone:
- Studio tab > Studio: opens with a sample studio. Tap a scene, then Take or Cut to put it on air. Scenes: switch on a camera under "Cameras on this device". Titles: design and show a title. Audio: mixer and inputs. Outputs: add a streaming destination. Record makes a recording (SnapEye folder in Files).
- Studio tab > Slides: a sample deck. Present, Next, Previous.
- Capture tab: Record screen, choose SnapEye Broadcast, Start Broadcast; use any app; stop from the status bar and return. Open the recording to trim a copy, mark moments and save them as still pictures, or save to Photos.
- Camera tab > Try without a computer: this device's camera on screen, sent nowhere.
- Remote tab > Try without a computer: a sample remote whose buttons respond.
With the free SnapEye companion app on a computer, same Wi-Fi (https://wemiller.com/tools/snapeye/):
- Camera (phone as a wireless camera): on the computer choose Phone camera; on the phone tap Scan code and scan it; the phone shows an answer code for the computer. Status becomes Streaming.
- Remote (control the computer's recording and Studio): in the computer's Settings turn on Phone remote and choose Pair a phone (a code good once, for 2 minutes); on the phone tap Scan code and allow Local Network; the phone shows a number; on the computer check it and choose Allow.

4. EXTERNAL SERVICES
None for core functionality: no authentication service, no payment processor, no AI service, no data provider, no analytics, no server of ours. Network use is only:
- The person's own computer on the local network (Camera and Remote tabs). Remote is encrypted (TLS 1.3, pinned to that computer).
- Mac app only: it listens for incoming connections (entitlement com.apple.security.network.server) because the person's phone connects to it: the Phone remote, a TLS 1.3 server that works only after the person turns on Phone remote in Settings and allows that phone, and the Phone camera link. Nothing is accepted from unpaired devices.
- stun.l.google.com:19302, a public STUN server, only while pairing the phone camera with a computer that asks for it. No video, sound or personal data is sent to it.
- A streaming service the person chooses and types in (RTMP, RTMPS, SRT or WHIP address and key), only after they press Go Live.
Speech recognition is on-device only. The app downloads no code or models.

5. REGIONS
The app functions consistently in every region where it is available. No regional features or content.

6. REGULATED INDUSTRY, THIRD-PARTY MATERIAL
Not a regulated industry. Third-party material, under licence:
- Fonts (Inter, Montserrat, Oswald, Bebas Neue, Playfair Display, Lora, JetBrains Mono, Pacifico, Noto Sans): SIL Open Font License 1.1.
- Four sample camera photos: Pexels (cottonbro studio), Pexels licence, free for commercial use.
- Code: WebRTC (BSD-3-Clause), MillerKit (MIT).
Sample graphics, sound and slides are our own. The app is open source: https://github.com/blaineam/SnapEye (AGPL-3.0).

7. IN-APP PURCHASE
Not implemented. Nothing can be purchased; the app is free.

Thank you,
Blaine Miller
