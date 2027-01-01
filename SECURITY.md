# Security policy

SnapEye captures your screen, system audio, microphone and webcam, so
security and privacy reports are taken seriously.

## Reporting a vulnerability

Please **do not open a public issue**. Report it privately through GitHub:
[Report a vulnerability](https://github.com/blaineam/SnapEye/security/advisories/new).

Include what you found, the affected OS and version, and steps to reproduce.
You'll get an acknowledgement as soon as I can, and a fix or a plain
explanation of why it isn't one. Reporters are credited unless they ask not to be.

## Scope

In scope: anything that lets another program or person capture, read or
redirect a user's captures without their action; writing outside the chosen
output folder; unsafe handling of files, the clipboard or settings; privilege
issues in installers and packages.

Out of scope: needing an already-compromised account or administrator rights,
and behaviour of the operating system's own capture permissions.

## Supported versions

Only the latest release gets security fixes. Fixes land on `main` first.

## Design commitments

- No accounts or telemetry, and captures are never sent to us. Picture and sound are sent only to a computer
  or phone the user pairs, a guest they invite or a streaming destination they add.
- The optional phone remote is off by default and speaks only TLS 1.3, with a key made on the computer. A phone learns
  that key's fingerprint from the pairing code and talks to no other computer.
- Pairing takes a code shown on the computer (once, within two minutes) and a press of Allow there. Each phone has its
  own secret; the computer keeps only its hash, lists the phones and removes any one of them at once. Without a
  secret nothing is answered, and wrong tries are slowed.
- A paired phone can run the show but not set up the computer (see `crates/studio-core/src/remote_policy.rs`).
- The remote is for your own network: do not forward its port to the internet.
- One exception to encryption on the local network: when you cast slides to a Chromecast, it fetches the slide
  pictures over plain HTTP (from an address with a random token). Do not cast confidential slides on a network you
  do not trust.
- Captures are written or copied only when the user triggers a capture.
- Releases are built from tagged source by CI.
