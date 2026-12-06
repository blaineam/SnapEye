# Google Play images

Rendered by `scripts/store-art/render.py` (Pillow; it needs macOS fonts, so it runs on a Mac, not in CI) and committed so the
release job can upload them: `<locale>/phone`, `tablet7`, `tablet10` (screenshots, at most 8 each) and `<locale>/feature-graphic.png`.
The icon is `android/store/play-icon-512.png`. `play.py beta --listings` uploads all of it with the nine-language text from
`design/store-notes/play/`. Regenerate with `render.py --out DIR`, then copy the `play-*` folders here.
