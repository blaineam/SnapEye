# Setting up a layout on a phone

Status: built 2026-12-24 (branch `layouts`). Follows design/STUDIO-PHONE-PANELS.md (panels float, scroll, keep controls in reach).

The owner's report (iPhone, Scenes and layouts): "I can pick Side by side but can't set it up. I want to choose which
source goes in each pane, swap panes, change the split, and crop or reposition the picture in a pane. Same for Picture in
picture (source, corner, size) and Four across. Also fix the cut-off labels 'Picture in pict…' and 'Dip to bl…'."

## 1. What was there

- The engine (`studio-core/src/layout.rs`, `studio.rs`) already holds all of it: a layout is a template over slots
  (`content`, `cam1` ..) of tiles with a rectangle and a style (crop, zoom, zoom_at, border, mirror, ..); a scene keeps which
  source fills each slot (`scene_layouts`); presses `layout:<id>` (with `{scene, slots}` it changes layout and sources in one
  glide), `layout_assign`, `layout_save`, `layout_delete`, `layout_clear`. Protocol: design/STUDIO-PROTOCOL.md "Layouts".
- The web Studio (`crates/snapeye-app/ui/studio/layouts.js`) already has the full editor: "Who goes where", a drag editor for
  tile rectangles, crop, zoom, border, shadow, label, mirror.
- The iPhone, iPad and Mac Swift Studio had only the four diagrams in the card "Layout" (a press of `layout:<id>`): nothing
  could be set up. Android has no Studio layouts at all.

## 2. What is built (Swift Studio: iPhone, iPad, Mac)

`StudioLayoutSetup.swift` reads the engine's `layout` items (with their tiles, through the slim-state catalog) and
`scene_layout` items for the scene on air, and the sources from the `source_orient` items. `StudioLayoutSetupView.swift` draws
the card "Set up <layout>" under the card "Layout" when the layout on air is Side by side, Picture in picture or Four across.
The card is in the Scenes panel, so it scrolls with it (`scrollingPanelBody`) and keeps the end room.

| Control | Layout | Engine press |
|---|---|---|
| A source for each picture (menu, "Nothing" empties it) | all three | `layout:<id>` with the whole `slots` list on the scene on air (one glide, recorded in the edit list) |
| Swap pictures | Side by side, Picture in picture | the same press with the two slots exchanged |
| Left picture width, 20 to 80 % | Side by side | `layout_save` of the project's own copy with the two tiles' rectangles changed |
| Corner (four), Small picture size (15 to 50 % of the width, 30 % by default) and Shape (Wide 16:9, Standard 4:3, Square) | Picture in picture | `layout_save`, the small tile placed by the engine's own `Rect::pip_on` formula: height = width x canvas aspect / shape, so a 16:9 picture is 30 % x 30 % of a 16:9 canvas, 2 % margin |
| Picture to adjust, Zoom 1 to 3 x, Side to side, Up and down, Trim edges (four sides, 0 to 45 %, opposite sides leave 10 %) , Reset this picture | all three, for each picture | `layout_save`: the tile's style `zoom`, `zoom_at` and `crop` |
| Back to the standard layout | all three | `layout:<built-in id>` |

Changes that move or frame a tile are saved as **one project layout per kind**, named "Side by side (set up)", "Picture in
picture (set up)" and "Four across (set up)" (the same `layout_save` the web editor uses, no new model). It is made from the
tiles the layout has now, so what the card shows is what is changed; the next change updates the same copy. Choosing the
layout card again brings the person's copy back; "Back to the standard layout" goes to the built-in. A slider saves once, when
the finger lifts. A refused save shows the engine's message and changes nothing else. `layout_save` is in the free preview (it is
not a paid feature).

The crop here is the tile's own (`style.crop`, `zoom`, `zoom_at`), not the source's picture crop of Effects (`source_orient`),
which follows the source into every scene: the owner asked for the picture *in a pane*.

Not offered: a split for Four across (the engine's grid has no split; the tiles' rectangles are fixed unless a layout is drawn
with the web editor), swapping any two of the four, a border, shadow, name label or mirror per tile, motion and easing, auto
layout, a layout of the person's own name. The web Studio has these.

## 3. The cut-off labels

The layout names were `lineLimit(1)` with a 0.8 scale and the transition was a segmented control, which cuts a long name on a
narrow phone, at large text and in German. Both are now wrapping choices (`StudioChoiceChip`, 44 pt minimum, up to three lines,
`fixedSize` vertically) in an adaptive grid; ids `studio-layout-<id>`, `studio-transition-<value>` (the container keeps
`studio-transition`).

## 4. Tests

- Unit (`StudioLayoutSetupTests`): swap, assignment, split clamp, PiP corner and size mapping against the engine's formula,
  crop and zoom clamps, reading the engine's items, the project's copy found by name, the presses sent (a fake engine), a refused
  save, a no-op change.
- UI (`StudioPhonePanelTests`, CI only): names whole upright, at large text and in German; Side by side upright, landscape, German
  at large text; Picture in picture; Four across.

## Corner picture shape (fixed 2026-12)

The corner picture was 3.2:1 on screen (25 % x 14 % of a 16:9 canvas, 285x90 px in a 1141x643 picture). Cause: `Rect::pip` and
`StudioLayoutMaths.pipRect` divided the width by the 16:9 aspect in canvas units (0 to 1 each way), which are not square on a 16:9 canvas.
The height is `w * canvas_aspect / aspect`. The default is now 30 % wide and 30 % high (16:9 on screen). A cover crop that must trim the
top and bottom (a portrait phone camera in a wide box) now takes a quarter of the trim from the top (`FACE_ANCHOR_Y`), keeping headroom.
Project version 3 moves a saved layout whose `cam1` tile is exactly the old default (25 % x 14.0625 %, in a corner, 2 % margin) to the new
picture in the same corner; any other geometry is the person's and stays. Other split layouts were checked: side by side, gallery grids and
content with sidebar divide the canvas in whole fractions and are the shape they look; speaker and strip (strip tiles 8:1 with two cameras,
4:1 with three) is by design a strip and is listed for the owner, not changed.
