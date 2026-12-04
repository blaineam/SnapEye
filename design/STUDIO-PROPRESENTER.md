# ProPresenter library import

Studio's presentation mode can read an existing ProPresenter libraries so it can move over.
The importer is the crate `studio-import-propresenter`. It reads only files the user has: no
ProPresenter install, no network, no ProPresenter software or assets involved.

## What it reads

| Input | Format | Status |
|---|---|---|
| `.pro` | ProPresenter 7 document, protobuf `rv.data.Presentation` | read |
| `.pro6` | ProPresenter 6 document, XML | read |
| `.probundle`, `.pro6x` | zip with the document and its media (flat names or absolute paths) | read |
| `.proplaylist` | zip with `data` (protobuf playlist) plus the songs and media | read |
| `.pro6plx` | ProPresenter 6 playlist, XML | read (structure only) |
| a folder | every file above, recursively; hidden files and symlinks skipped; media found in the folder or its `Media` subfolder | read |

API (`import_path`, `import_bytes`, both returning `ImportOutcome { presentations, playlists, report }`):
presentations hold groups of slides (verse, chorus), arrangements and the selected one, licence number
metadata, positioned text boxes (fonts, sizes, colours, alignment, bold/italic/underline,
outline, shadow, vertical alignment, fit behaviour), shapes, pictures, backgrounds (colour,
gradient, image, video), notes, transitions and a media table whose files can be written next
to the project (`write_media`) under rewritten names. `ImportReport` lists everything
**preserved, approximated, dropped, unknown or failed**, per source file, serialisable and with a
plain-text rendering for the import dialog.

`map` converts an imported presentation into a `studio-slides` `Deck` (every slide in file order, each tagged with its group), the deck in arrangement order, and a lyrics `Song` when the file is a song.

## What is dropped on purpose (always listed in the report)

Macros, stage layouts, timers, clocks and live data links, props, masks, audience looks, audio
cues, multi-screen and communication actions, slide build animations, timelines, chord charts,
Bible reference tags, rotation (drawn unrotated until the slide model has it), custom shape
paths (drawn as rectangles), gradient fills on shapes (first colour), unknown transitions.

## Where the format knowledge comes from (licences checked 2026-12-02)

| Source | What we used | Licence | Verified |
|---|---|---|---|
| greyshirtguy/ProPresenter7-Proto (https://github.com/greyshirtguy/ProPresenter7-Proto, "Proto7.16.2") | message and field numbers of the `.pro`, playlist and slide structures | MIT, Copyright (c) 2023 greyshirtguy; `LICENSE` file read on GitHub. The README states the files are unofficial, reverse-engineered and not from Renewed Vision | yes, the licence text was fetched |
| bussnet/propresenter7-php-lib docs (`doc/formats/pp_song_spec.md`, `pp_bundle_spec.md`, `pp_playlist_spec.md`, https://git.stadtmission-butzbach.de/public/propresenter7-php-lib) | container layouts: `.probundle` is a zip with flat or absolute media names, `.proplaylist` is a zip with a `data` entry, the ZIP64 end-record quirk | MIT, Copyright (c) 2026 Thorsten Buss; `LICENSE` read | yes. Only the written format description was used; no code was copied |
| Prost (https://github.com/tokio-rs/prost) | protobuf runtime | MIT OR Apache-2.0, passes `cargo deny` | yes |
| ProPresenter 6 XML | self-describing XML; element and attribute names are the ones visible in the files themselves | n/a, no third-party text or code used | **no real `.pro6` file has been read** |

Decisions:

- **We wrote our own minimal definitions** (`src/pb.rs`, hand-written for prost, about 40 messages
  and only the fields we use) instead of vendoring the community `.proto` files. Field numbers
  are facts about a file format; the MIT notice is kept in that file's header as attribution
  anyway. No `protoc` is needed to build.
- **Nothing from ProPresenter itself**: no decompiled code, no ProPresenter assets, themes,
  fonts, backgrounds or sample content are bundled. Fixtures are generated in test code.
- **Reads only inside the chosen file or folder**: media paths written in a document are never
  followed outside the bundle or library folder (an absolute path or `../` in a document gets
  nothing), symlinks are not followed in a folder scan.
- If a definition's licence were unclear we would write fields only from observed sample files
  the owner supplies. For the fields we use that was not needed.

## What is verified, and how

Everything below runs in CI (`studio-propresenter.yml`) on Linux, macOS and Windows against
**synthetic fixtures built in test code from the same field definitions** (`src/fixtures.rs`):

- field mapping of positions, sizes, fonts, colours, bold/italic/underline, alignment, outline,
  shadow (angle and offset to dx/dy), vertical alignment, shrink/fill fit, margins;
- groups, slide order, arrangements (selected, repeated groups, empty, naming a missing group),
  ungrouped slides, licence number, notes, transitions, background media from a bundle, missing media;
- `.probundle` (flat and absolute names, stored and deflated), `.proplaylist` (with the ZIP64
  end-record quirk simulated by destroying the end record), nested playlists, headers, entries
  naming songs that are not in the import, folder scan with progress and a broken file;
- report assertions for every kind of dropped item and unknown field;
- an edge corpus (unicode lyrics in several scripts, empty files, huge presentations of 6000
  slides, deeply nested XML and protobuf, DTD entity bombs, path escape and symlink attempts);
- mutation fuzzing (bit flips, truncations, insertions) of every format, every truncation
  length, and property tests on arbitrary bytes, RTF and XML: no panics, no hangs.

## What is NOT verified, and what we need from the owner

No real ProPresenter file was available. These assumptions are unproven until compared against
real exports:

1. **Coordinates**: bounds are read as points with a top-left origin on a 1920x1080 slide (or the
   slide's stated size). If real files use another origin, text will sit in the wrong place.
2. **RTF sizes**: `\fs` is read as half-points and treated as points of slide height. ProPresenter
   may scale differently; text could be a different size than in ProPresenter.
3. **Stroke and shadow units** (points on the slide height assumed) and the shadow angle direction.
4. **ProPresenter 6**: the XML structure is written from memory of the format's visible element
   names (`RVSlideGrouping`, `RVDisplaySlide`, `RVTextElement`, base64 `RTFData`, `{x y z w h}`
   positions, `RVSongArrangement`); no real file was read, and `.pro6plx` playlists are the least
   certain.
5. **Media actions** versus background actions: which cue action types ProPresenter uses for
   backgrounds was inferred from the definitions.
6. Newer ProPresenter versions than 7.16 may add fields; they are reported as unknown, not lost
   silently, but not interpreted.

**Please supply, for a manual comparison**: one song with several groups and arrangements, a
talk deck with pictures and text styling, one `.probundle`, one `.proplaylist`, and if any
organisation still has them one `.pro6` song and playlist. Import them, then compare each against
ProPresenter itself.

## Status

- Built: everything above, parsing into the importer's own intermediate model and mapping it into
  `studio-slides` (`map::deck`, `map::arranged_deck`, `map::song`), with render tests through the
  slide engine (position, colour and outline of drawn text, backgrounds, media).
- Not built: the import dialog, library browser and progress UI (`se-studio-ui`); saving imported
  decks into a Studio project is the project layer's job (`ImportOutcome::write_media` copies the
  media next to it).
