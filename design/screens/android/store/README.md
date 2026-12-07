Real captures of the Android app from CI emulators, made by the `store-shots` job of
`.github/workflows/android.yml` (`scripts/ci/try.sh android.yml se-androidshots`). Demo data only, in the dark studio look. Raw
captures: the listing art is made from them elsewhere.

Sizes: 1080x2400 (phone, Pixel 6 profile), 1200x1920 (7 inch tablet, Nexus 7 2013), 2560x1600 (10 inch
tablet, Nexus 10). This set: CI run 47728874775, commit 639939f9.

Screens, best first for a listing: remote, remote-mixer (paired with the real Studio engine running the demo
studio, `android/tools/start-studio-host.sh`), camera (a staged angle from the demo studio in place of the
emulator's lens), player and recordings (a recording made by the app's own recorder from the demo studio's
pictures), capture, pairing, about-support. Android's screen-capture consent dialog cannot be pressed in CI,
so nothing shows a capture in progress.
