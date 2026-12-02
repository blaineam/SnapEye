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

SnapEye is pre-release. Fixes go to `main` and the latest release only.

## Design commitments

- No network access, accounts or telemetry.
- Captures are written or copied only when the user triggers a capture.
- Releases are built from tagged source by CI.
