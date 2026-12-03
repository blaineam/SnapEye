# Studio titles: what an HTML/CSS title can do

Titles (lower thirds, names, scripture, countdowns) are HTML and CSS in a template, filled with
`{{field}}` values. SnapEye draws them itself, with no web view, so a title looks the same on
Windows, macOS, Linux, and in the re-render of a recording. This is a **subset** of the web: it
covers what titles realistically use, and anything outside it is reported, not silently dropped
(`studio_video::htmltitle::unsupported(html)` lists it; the editor shows that list).

Code: `crates/studio-video/src/htmltitle.rs`. Tests: `crates/studio-video/tests/htmltitle.rs`
(boxes, text, flex and grid, transforms, gradients, pictures, fonts, keyframes, shadows, calc) and
`title_live.rs` (animated titles in the live program and the re-render).

## The page

- Size: CSS pixels are canvas pixels (1920 px wide on a 1080p canvas). Plain text is 1/45 of the
  canvas height (24 px on 1080 lines) unless `font-size` says otherwise.
- Elements: `div p span b strong i em u h1 h2 h3 br img section header footer ul li body`. Other
  elements are plain boxes or text runs. Scripts are ignored.
- Selectors: tag, `.class`, `#id`, combinations of those (`div.lt`), comma lists, `*`. Inline
  `style` beats `#id` beats `.class` beats tag. `<style>` blocks and `style=""` attributes work.

## Boxes and text

`color background(-color/-image/-size) opacity width height max-width padding margin border(-width/
-color) border-radius position:absolute left right top bottom display:none|inline-block|flex|grid
font-size font-weight font-style font-family text-align text-decoration:underline line-height
letter-spacing`.

Lengths: `px % em rem vw vh` and `calc()` with `+ - * /` and parentheses. Colours: `#rgb #rgba
#rrggbb #rrggbbaa rgb() rgba()` and the common names.

Text is set in the bundled Noto Sans (regular, bold; italic is a slant) or in a font the title
brings (below). Opacity multiplies down to children (it is not a group effect).

## Layout

- Block flow (default), absolute positioning against the canvas, shrink-to-fit for absolute and
  `inline-block` boxes.
- **Flexbox** (`display:flex`): `flex-direction`, `flex-wrap`, `flex-flow`, `justify-content`,
  `align-items`, `align-self`, `gap`, `flex`, `flex-grow`, `flex-shrink`, `flex-basis`.
- **Grid** (`display:grid`): `grid-template-columns` and `-rows` with lengths, `%`, `fr`, `auto`
  and `repeat(n, ...)`, `gap`, `grid-column: span n`; items flow into rows.

## Looks

- `linear-gradient(angle | to side, stops with %)`, `radial-gradient(circle, stops)`.
- `background-image: url(...)` with `background-size: cover | contain | 100% 100%` (natural size
  otherwise, top left).
- `box-shadow` (offset, blur, spread, colour; several allowed) and `text-shadow`.
- `transform: translate rotate scale skew` (and the X/Y forms, in order) about `transform-origin`.
  Text and children go with their box.
- `<img>` and `url(...)`: PNG, JPEG, WebP and SVG, from a `data:` URL or a file. Relative file
  names are looked up in the recording's folder (the re-render) or the folder the host gives
  `RenderOptions::base_dir`. An SVG is drawn again at the size it is shown at, so it stays sharp.
- Fonts: `@font-face { font-family: X; src: url(file-or-data-URL); font-weight: bold }` with TTF,
  OTF, WOFF or WOFF2, then `font-family: X, sans-serif`.

## Animation

`@keyframes name { from { ... } 50% { ... } to { ... } }` over `opacity`, lengths (`left top
width height font-size ...`, px or %), colours and `transform`, used with
`animation: name 1s ease-in-out 0.5s infinite alternate` (duration, delay, timing function,
iteration count, direction in any order; `linear ease ease-in ease-out ease-in-out
cubic-bezier()`). The built-in names `fade`, `slide-up`, `slide-left` and `typewriter` need no
keyframes. A title with animation is drawn again every frame at its age (since it came on air),
in the live program and in the re-render alike; a still title is drawn once and kept.

## What is not drawn (and is reported)

Floats, `filter`, `@media`, `inset` shadows, descendant or child selectors (`.a .b`, `a > b`),
pseudo-classes and pseudo-elements, and fonts that are neither built in nor loaded with
`@font-face`. Unknown properties are ignored. The `steps()` timing function is not supported.
JavaScript and external URLs (`http://...`) are never run or fetched.
