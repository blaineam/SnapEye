# Store art

`scripts/store-art/render.py` builds device-framed marketing images with localized captions (nine languages) at the stores' exact
sizes: Apple iPhone 1320x2868, iPad 2064x2752 (portrait) or 2752x2064 (`apple-ipad-landscape`; 13-inch sizes
from Apple's screenshot specifications, read 2026-12-06), Mac 2880x1800, and the Google Play feature graphic 1024x500. Run it with
`--preview design/screens/store-art` for the review gallery (`index.html`, 25% size) and `--out DIR` for full-size PNGs (keep those
out of git). An iPad target takes only captures of its own orientation from `design/screens/store-capture/<lang>/ipad-<scene>.jpg`,
so landscape captures under the same names go to `--targets apple-ipad-landscape` and the portrait target skips them.

The captions are in `scripts/store-art/captions.json`.

## Where the pictures inside come from

- iPhone and iPad: `design/screens/store-capture/<lang>/{iphone,ipad}-<scene>.jpg`, the app in each language with the sample studio.
- Mac: `design/screens/store-capture/<lang>/mac-<n>-<scene>.jpg`, the macOS app's `--store-art` mode in a Debug build (a shipped
  build shows the plan the Mac really has; real views in real
  windows over a drawn backdrop, not OS screen captures). The renderer cuts the window out and puts the caption above it; the
  window rectangle (`MAC_WINDOW` in `render.py`) must follow `apple/macOS/App/StoreArt.swift`.
- Google Play: the Android emulator captures in `design/screens/android/store`.
- Microsoft Store: `design/store-art-windows`, made by `scripts/store-art/windows.py`.

Captures use demo data only, never the owner's accounts or files. A new scene needs its capture, a caption in all nine
languages and its name in the scene list in `render.py`.
