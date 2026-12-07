# Store art

`scripts/store-art/render.py` builds device-framed marketing images with localized captions (nine languages) at the stores' exact
sizes: Apple iPhone 1320x2868, iPad 2064x2752 (portrait) or 2752x2064 (`apple-ipad-landscape`; 13-inch sizes
from Apple's screenshot specifications, read 2026-12-06), Mac 2880x1800, and the Google Play feature graphic 1024x500. Run it with
`--preview design/screens/store-art` for the review gallery (`index.html`, 25% size) and `--out DIR` for full-size PNGs (keep those
out of git). An iPad target takes only captures of its own orientation from `design/screens/store-capture/<lang>/ipad-<scene>.jpg`,
so landscape captures under the same names go to `--targets apple-ipad-landscape` and the portrait target skips them.

The captions are in `scripts/store-art/captions.json`. The app interface inside the images stays English until the apps
themselves are localized.

## What is real and what is provisional

Real: the Mac captures (`design/screens/store-capture`, the macOS app's `--store-art` mode: real views drawn offscreen over a drawn desktop, not OS screen captures) and the iPhone and iPad simulator captures (`design/screens/store-raw`, `apple/scripts/store-captures.sh`; the phone camera picture is a drawn scene and the Studio picture a test pattern, because the simulator has no camera). The Google Play phone and tablet images use the Android emulator captures in `design/screens/android/store` (the screen-capture shot is the screen before Android's own consent dialog; the camera shot is the emulator's built-in virtual scene, which looks blocky; the tablets are the phone layout stretched wide because the app has no tablet layout). The remaining Studio panel images are the older renders in `design/screens`.

## Still needed

The Mac art leads with the real Mac captures in `design/screens/store-capture` (from the macOS app's `--store-art` mode: real views drawn offscreen over a drawn desktop, not OS screen captures). The other images use `design/screens/studio-*-dark.png`, the current Studio renders. Those show Studio panels only. Before the
store upload these real captures (demo data only, never the owner's accounts or files, and a throwaway bundle id on the Mac
as in the owner's capture rules) are needed:

| Store | Captures needed |
|---|---|
| Mac App Store | menu bar quick capture with the region size readout; screen recording with the camera overlay; Studio main window |
| iPhone App Store (full-screen simulator shots, 6.9 inch) | pairing screen with code and QR; phone camera running; remote control; Studio light setup |
| iPad App Store (13 inch) | Studio; phone camera |
| Google Play (phone, 7 and 10 inch tablet) | pairing; phone camera; remote control; screen capture |
| Microsoft Store (1920x1080) | toolbar and region capture; recording with the webcam overlay; settings; Studio |
| Flathub (16:9) | region capture on Linux; recording with the webcam overlay; tray and toolbar |

Drop real captures into `design/screens/` as `studio-<device>-<scene>-dark.png`, or extend `TARGETS` and `SCENES` in `render.py`
for the new scenes and add their captions to `captions.json`.
