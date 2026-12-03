# SnapEye icon and brand

**The mark**: a viewfinder (the "snap") around an eye (the "eye") whose pupil is a teal glass camera
lens. One picture says screenshots, watching, and a camera, and it stays readable down to 16 pixels.
The first version had a red record-light pupil; the owner did not like a red eye, so the pupil is now
the teal of the icon gradient. Also rejected: an aperture-blade eye (too fussy small), a ring-and-dot
(looks like every camera app) and a concentric-ring lens (too busy).

Files (master in `docs/assets/`; everything else is generated from it):
- `icon.svg`: the colour app icon (rounded square, indigo to teal gradient, white viewfinder and eye,
  navy iris, teal glass-lens pupil with a highlight). Use this for app icons on every platform and the website favicon.
- `icon-mono.svg`: a single-colour version (viewfinder and eye with a hole-and-dot pupil) for places
  that tint the icon: macOS menu bar template image, Android themed/monochrome icon, tray icons on
  dark and light bars, notification glyphs. Draw it in black on transparent and let the system tint it.

Regenerating: render `docs/assets/icon.svg` at each size with `rsvg-convert -w N -h N`. Built files:
`docs/favicon.*`, `docs/apple-touch-icon.png`, `docs/assets/icon-512.png`, `docs/app/icon-*.png`,
`crates/snapeye-app/icons/*` (including a multi-size `icon.ico`), `packaging/windows/assets/*`. The
Android, iOS and macOS apps keep their own asset catalogues, regenerated from the same master.

Rules: do not recolour or stretch the mark; no red eye; keep the teal lens pupil; never use yellow, gold or amber anywhere in the brand; keep clear space of about a
quarter of the icon width around it when it is shown alone.
