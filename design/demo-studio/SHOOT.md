# Shoot the four sample-studio pictures (about 20 minutes, one phone)

You need: one phone on something steady (tripod, or a stack of books), one room, two people (you and
one other), a table. Both people sign the release below before the first picture.

## Phone settings
- Back camera, **landscape** (turned sideways), 1x lens (not the wide or zoom lens).
- Format **16:9** if your camera offers it (3:2 and 4:3 also work; they are cropped top and bottom, so
  leave a little room above heads). At least 1920x1080; any recent phone is far larger, which is good.
- iPhone: Settings > Camera > Formats > **Most Compatible** (JPEG). HEIC also works on a Mac.
- Tap on the face and hold to **lock focus and exposure**. No flash, no portrait mode, no filters.
- Use the 3-second timer if you are in the picture.

## Set the room (5 minutes)
- Table in front of a wall or shelves **2 metres or more** behind the people, so the background goes soft.
- Light from the front and slightly to one side: a window, or two lamps with white or cool bulbs placed
  beside the phone. Turn off warm ceiling lights; they make everything orange.
- One or two lamps or a screen turned away in the background give depth. Blue, teal, purple or pink
  light behind looks like a studio.
- On the table: one or two microphones (any, even unplugged), a closed laptop, a plain mug, a notebook.

## Avoid
- Any brand, logo or product name (cover laptop logos with plain tape of the same colour or turn them away).
- Screens showing anything (switch them off, or show a plain dark picture).
- **Yellow, gold or amber** anywhere: clothes, lamps, walls, wood that reads orange if you can help it.
- Family photos, addresses, post, anything private. Anything religious or political.
- Busy patterns and thin stripes on clothes. Plain mid-tones look best (navy, teal, plum, grey).

## The four pictures
Take a few of each and keep the best. Person A is the host, person B the guest.

1. **wide** - Both people seated behind the table, A on the left third, B on the right third, angled
   slightly towards each other. Whole table in frame, a little room above their heads. Camera at seated
   eye height, 2 to 3 metres away, level.
2. **host** - A alone, head and shoulders to chest, a little left of centre, looking just past the camera
   as if talking to B (or straight into it). Microphone low in the corner. Eyes about a third from the top.
   Keep the lower left fairly plain: the name strap sits there.
3. **guest** - The same for B, a little right of centre, looking the opposite way. Keep the lower right
   fairly plain.
4. **desk** - Close on the table from above and slightly in front: hands, microphone, laptop, mug,
   notebook. No faces needed.

## After shooting
Copy the four photos to the computer, then from the repository folder:

```bash
python3 scripts/demo-studio/import.py --wide WIDE.jpg --host HOST.jpg --guest GUEST.jpg --desk DESK.jpg
```

It checks size and shape, crops to 16:9, evens out the colour, removes the photos' hidden data
(location, phone, time), writes `design/demo-studio/cameras/` and records them in `SOURCES.md`.
Keep the signed releases yourself; do not put them in the repository.

## Release (one line each, signed on paper or sent in a message you keep)

> I, __________, agree that photographs of me taken on __________ may be used, cropped and edited, in the
> SnapEye apps, their public source repository, websites and store listings, under an invented name and a
> label such as "Host" or "Guest", without payment, for as long as SnapEye is distributed.
> Signature: __________  (a parent or guardian signs for anyone under 18)
