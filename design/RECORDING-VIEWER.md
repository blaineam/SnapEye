# The recording viewer

The screen that opens when a person taps a recording in the Capture tab's list, on iPhone, iPad and Android
phones and tablets. This is the build spec for its redesign. It replaces the scrolling page of stacked cards
with a viewer shaped like the system's video viewer: the video fills the screen, a filmstrip scrubs and
trims, and one compact toolbar holds every action, including the new Delete.

Files in scope:

| Platform | Files |
|---|---|
| iPhone, iPad | `apple/iOS/App/RecordingPlayer.swift` (rewritten), new `apple/iOS/App/RecordingViewerParts.swift` (surface, filmstrip, toolbar, note), `apple/iOS/App/CaptureScreen.swift` (list row, delete, seeding) |
| Shared Swift | new `apple/SnapEyeKit/Sources/SnapEyeKit/RecordingViewer.swift` (all the maths, no UI), `RecordingTools.swift`, `RecordingWriter.swift`, `TestClip.swift`, `Capture.swift` |
| Android | `ui/PlayerScreen.kt` (rewritten), new `ui/ViewerParts.kt`, `ui/CaptureScreen.kt` (the Capture tab's), new `capture/Viewer.kt` (the maths), `capture/Library.kt`, `capture/Edits.kt`, `res/values*/strings.xml` |
| Strings | new `apple/Localization/fragments/ios-recording-viewer.json`; nine Android `strings.xml` |
| Tests | new `apple/iOS/UITests/RecordingViewerUITests.swift`, new `apple/SnapEyeKit/Tests/SnapEyeKitTests/RecordingViewerTests.swift`, new `android/app/src/test/.../capture/ViewerTest.kt`, new `android/app/src/androidTest/.../RecordingViewerTest.kt`; the existing recording tests follow (section 12) |
| CI | `.github/workflows/apple.yml` (one env line, one upload step). `android.yml`: one line, so the pictures are kept when a test fails too |

Not touched: the camera screen and its files on either platform, `RootView.swift`, `SnapEyeApp.kt`, store
pictures, release workflows.

## 0. Findings this design answers

1. **The black preview is the recording's own first frame, not a playback fault.** A screen recording starts
   while SnapEye's dark Capture screen is in front, so frame 0 is a near-black picture of SnapEye in which
   only the tab bar stands out. The old viewer then drew that tall picture inside a box capped at 420 pt
   high, under half the phone's width. The player, layer and writer are sound (the checked-in "stills" store
   picture shows the same viewer drawing a full picture). The remedy is in section 8.
2. The old video view was the system player view, which brings its own play button and scrubber on a tap: a
   doubled control. The new surface is a bare player layer.
3. The old list delete (long-press, "Delete") deleted at once with no question and hid failures.
4. Trimming the same recording twice silently replaced the first trimmed copy.
5. A recording made with the phone held sideways plays turned on its side, because the writer ignores the
   orientation attached to each buffer (section 8.4).
6. Android has the same stacked scrolling page, draws every recording in a fixed 16:9 box (a tall phone
   recording becomes a sliver between black bars), keeps the app's tab bar under the player, and closes the
   player when the device is rotated.

## 1. Design language

The viewer is always dark and uses the Studio tokens (`StudioTheme` in `Design.swift`, spec
`design/STUDIO-POLISH.md` 1.1): teal accent `#2dd4bf`, the one glass recipe (`studioGlass(radius:)`), the
button tiers (`StudioButtonStyle`, `StudioIconButtonStyle`), radii 6 / 10 / 14 / 20, spacing 4 / 8 / 12 / 16.
Nothing in the viewer uses `SE.accent` (indigo) or any yellow, gold or amber. The system's video viewer
colours its trim frame yellow; ours is the teal accent.

Android has no `StudioTheme`. A new `object Viewer` in `ui/ViewerParts.kt` holds the same values (`Accent =
0xFF2DD4BF`, `OnAccent = 0xFF04201D`, `AccentSoft` = accent at 16%, `Glass = 0xB80E1018` with a 1 dp
`0x14FFFFFF` edge, `Surface2 = 0xFF1B2030`, `Text = 0xFFEEF0F7`, `Muted = 0xFF9AA3B8`, `Live = Snap.Rec`),
so `ui/Theme.kt` is not edited.

Rules that shape every part:

- Overlays float over the video and reserve no layout space. The video's frame never changes when chrome
  shows or hides.
- No scroll view anywhere in the viewer, at any size or text size.
- No control appears twice. Share is in the toolbar only; Done is in the top bar only.
- At most one primary (filled teal) button on screen: "Save trimmed copy", and only in Trim mode. Every
  other control is quiet. Delete is the destructive tier and the only red thing on the screen.
- Touch targets are at least 44 x 44 pt (48 dp).

## 2. Structure

One full-screen stack, back to front:

1. **Black** to every edge of the window, ignoring safe areas.
2. **Video surface**: the recording at aspect FIT in the whole window (not the safe area), centred. Never
   cropped, never stretched. iOS: a `UIViewRepresentable` whose layer is an `AVPlayerLayer`, gravity
   `.resizeAspect` (no system transport controls). Android: the `VideoView` inside a black `Box`, sized with
   `aspectRatio(recording's own width / height, after rotation)` and centred.
3. **Chrome** (all floating, inside the safe area, inset 8 from it): the top bar, the bottom panel, and
   between them the note and the marked-frames chip when they have something to say.
4. **Dialogs**: the delete confirmation.

A single tap on the video shows or hides the whole chrome (a 0.2 s fade; see 10 for reduced motion). While
the chrome is hidden the status bar and the home indicator are hidden too (Android: the system bars, with
swipe to reveal). The chrome does not hide by itself. It cannot be hidden in Trim mode, while a save is
running, while the unplayable message shows, or while a screen reader or switch control is on. There is no
pinch or double-tap zoom in this version (decision D8).

iOS presentation is unchanged: `fullScreenCover` from `CaptureScreen`. Android: `CaptureScreen` shows
`PlayerScreen` inside a full-screen `Dialog` (`usePlatformDefaultWidth = false`, `decorFitsSystemWindows =
false`, black scrim), so the app's tab bar is covered and `SnapEyeApp.kt` is not edited. `PlayerScreen`
itself stays a plain composable that fills its parent, so tests can still host it directly.

Android as built (`ViewerDialog` in `ui/ViewerParts.kt`), found on the CI emulators:

- From Android 15 the dialog's window is the whole screen: the picture runs under the system's bars, the
  chrome keeps inside the safe area, and the bars are hidden with the chrome.
- Before Android 15 a Compose dialog's content can be no larger than the app's area between the system's
  bars. There the window is that area (`decorFitsSystemWindows = true`), everything behind it is black (dim
  amount 1, so the strips under the bars are black too), and the bars stay when the chrome is hidden:
  hiding them would enlarge the area and move the picture.
- The black around the picture is painted after the `VideoView`, and the `VideoView` is clipped to its own
  frame. On older systems the video view wipes what was painted before it, to let its picture through, and
  unclipped it wiped the whole window: the app behind the viewer showed through.
- A key frame's time is rounded up to a millisecond (`Edits.keyFrame`), so a copy asked to begin there
  begins on that key frame and not on the one before.
- Filmstrip tiles are exact frames when a tile stands for less than 5 s, and the nearest key frame otherwise.

The open
recording (its uri string) and the viewer's position, marks, mode and trim range are `rememberSaveable`, so
rotating keeps the viewer open where it was.

## 3. Top bar

Glass, radius 20, height 52, full width inside the inset (max width 720, centred, on wide screens).

| Slot | Content |
|---|---|
| Leading | **Done** (quiet text button, id `player-done`). Android: the same word, tag `player-back` kept. Closes the viewer. Hidden in Trim mode |
| Centre | Two lines, centred, one line each. Line 1 (15 semibold): the recording's short name. Line 2 (13 muted, digits monospaced): date and length, "5 Dec 2026 at 3:14 PM · 0:42". Id `player-title` on the pair, read as one element |
| Trailing | Empty, the same width as Done so the title is truly centred. No "more" menu: every action fits the toolbar |

The short name is never the file name when the file follows SnapEye's own pattern:

| File name (without extension) | Line 1 |
|---|---|
| Starts with "SnapEye Recording" and has no "(trimmed" suffix | "Screen recording" |
| The same with " (trimmed)" or " (trimmed N)" | "Trimmed copy" |
| Anything else (a file a person put in the folder) | The file name without its extension, middle-truncated |

The date is the file's modification date (as the list shows today), formatted by the system in the
person's locale, date abbreviated and time short. Android uses the gallery row's date. In Trim mode line 1
reads "Trim" and line 2 is unchanged.

`RecordingViewer.title(forName:)` returns `.screenRecording`, `.trimmedCopy` or `.other(String)`; the list
row uses the same function, so the list and the viewer agree.

## 4. Bottom panel

Glass, radius 20, inset 8 from the safe area's bottom and sides, max width 720 centred on wide screens,
padding 8, gap 8 between rows. Three rows in normal mode:

```
[ |< ]            0:03.4 / 0:06.0            [ >| ]      time row, 28 high (targets 44)
[ > ] [=============|=======================]            transport row, 48 high
[Share] [Mark] [Frame] [Trim] [Photos] [Delete]          toolbar, 52 high
```

### 4.1 Time row

- Frame back / frame forward: quiet icon buttons (`backward.frame.fill` / `forward.frame.fill`; Android
  `Icons.Outlined.SkipPrevious` / `SkipNext`), ids `player-frame-back`, `player-frame-forward`. One press
  pauses and moves exactly one frame of this recording (1 / the track's nominal frame rate; 1/30 s when
  unknown, clamped to 1/120 ... 1/10 s). Holding repeats at 10 a second after 0.4 s.
- Centre: position and length, "0:03.4 / 0:06.0", 13 pt monospaced digits, id `player-time`. Tenths are
  shown under an hour; "1:02:03" above.

### 4.2 Transport row

- **Play / pause**: quiet icon button 44 x 44, `play.fill` / `pause.fill`, id `player-play`, label "Play"
  or "Pause" by state. At the end of the recording Play starts again from the beginning. Playing to the end
  pauses there.
- **Filmstrip** (the rest of the width, 48 high; 44 when the window is under 500 pt high):
  - Tiles: `n = clamp(ceil(width / (height x aspect)), 4, 40)` thumbnails, each aspect-filled into an equal
    slot, the row clipped to radius 10. Tile `i` shows the frame at `(i + 0.5) / n x duration`.
  - Thumbnails are made off the main thread, nearest key frame allowed, at twice the tile's pixel size at
    most, delivered one by one from the left; slots show the `surface2` colour until their picture arrives.
    The video's first picture never waits for them. They are cached in memory and on disk (section 7.3), so
    a second opening paints them at once. A change of width that changes `n` regenerates.
  - **Playhead**: a white bar 3 wide with a 1 pt dark edge, 4 taller than the strip on each side, at
    `x = position / duration x width`.
  - **Scrubbing**: a touch anywhere on the strip pauses, moves the playhead to that x and the picture
    follows the finger with exact (zero tolerance) seeks; a new seek is only sent when the last one has
    landed, always ending on the finger's final place. A plain tap seeks the same way. Playback does not
    resume by itself.
  - **Mark ticks**: for each mark, a teal bar 3 wide over the strip's full height with an 8 pt round head
    above the strip's top edge. The head is a button (target 28 x 44, centred on the tick, lying above the
    strip so it never steals a scrub): tapping it jumps to the mark. Ids `player-mark-0`, `player-mark-1`
    ... in time order; label "Mark 1 at 0:02.0".
  - Id `player-scrub` on the strip as one adjustable element (section 10).

### 4.3 Toolbar

Six buttons, equal widths across the row, in this order. Each is an icon (18 pt) over a short label (11 pt),
quiet tier, 52 high. Labels show wherever each has 56 pt or more of width, which is every supported size;
below that (or when the larger text sizes do not fit, see 10) the row falls back to icons only, with the
same accessibility labels.

| # | Short label | Accessibility label | Icon (iOS / Android) | Id (iOS / Android tag) | Action |
|---|---|---|---|---|---|
| 1 | Share | Share recording | `square.and.arrow.up` / `Share` | `player-share` / `share-video` | Opens the system share sheet for the recording file. With one or more marks it first shows a two-item menu: "Share recording", "Share marked frames" (ids `player-share-recording`, `player-share-frames`); the frames are written as PNG files in the temporary folder when chosen, then shared |
| 2 | Mark | Mark this moment / Remove mark | `mappin.and.ellipse` / `PushPin` | `player-mark` / `mark` | Adds a mark at the playhead (a tick appears; note "Marked 0:03.4"). When the playhead is on a mark (within one frame; arriving by a tick tap always is) the button is in the selected state (accent-soft fill, accent edge), its label reads "Remove mark" and it removes that mark |
| 3 | Frame | Save this frame | `photo` / `Image` | `player-save-frame` / `save-frame` | Saves the frame under the playhead, full size, exact time, to Photos (Android: to the gallery, Pictures/SnapEye) |
| 4 | Trim | Trim | `scissors` / `ContentCut` | `player-trim` / `trim` | Enters Trim mode (section 5) |
| 5 | Photos (iOS only) | Save recording to Photos | `square.and.arrow.down` | `player-save-photos` | Saves a copy of the recording to Photos. Android has no fifth button: its recordings already live in the gallery, and a button that does nothing new would be noise |
| 6 | Delete | Delete recording | `trash` / `Delete` | `player-delete` / `delete-recording` | Destructive tier (live-text red, no fill). Opens the confirmation (section 6) |

While any save, share preparation or export runs, buttons 1, 3, 4, 5 and 6 are disabled (45% opacity) and
the running one shows a small spinner in place of its icon. Mark, play and scrub stay live.

### 4.4 Marked-frames chip

When there is at least one mark, a glass capsule floats 8 above the bottom panel, trailing-aligned:
"Save all marked frames" with the count as a plain number in a small accent-soft badge (secondary tier, 36
high; id `player-save-marked`, Android tag `save-stills` with its existing plural label). It saves every
marked frame, full size, in one go. It keeps its words in every window, a phone on its side too (it floats, so
it takes no room from anything). It is hidden in Trim mode and when the chrome is hidden. This is the
one place marks become stills in bulk; there is no "Marked moments" card any more.

### 4.5 The layout at each size

The same three parts on the bottom edge everywhere. The toolbar does not move to the trailing side in
phone landscape: the Studio's compact layout keeps its rail on the bottom edge in landscape, and the viewer
follows it.

| Size | Rule |
|---|---|
| iPhone portrait | As drawn above. Panel width = safe width - 16 |
| iPhone landscape (window under 500 pt high) | Two rows instead of three: the time row folds into the transport row as `[play] [frame back] [filmstrip] [frame forward] [time]`, strip 44 high; the toolbar below, 44 high, icon and label side by side where all six fit, icons only otherwise. Top bar 44 high. Panel within the safe area's sides, so it clears the sensor housing and the home indicator |
| iPad, both orientations; any window 700 pt wide or more | Three rows, panel and top bar max 720 wide, centred. Split-screen and slide-over windows use the phone rules by their own size |
| Android phone portrait / landscape | The iPhone rules, by the same height test (500 dp) |
| Android tablet (width 720 dp or more) | The iPad rule |

Layout is decided from the window's own size (`GeometryReader` / `BoxWithConstraints`), never from the
device type or the screen.

## 5. Trim mode

Trim is a mode of the same filmstrip, entered from the toolbar's Trim button. Nothing navigates.

On entering: playback pauses; the top bar's Done hides and its line 1 reads "Trim"; the chip and the mark
heads hide (ticks stay, dimmed, not tappable); the bottom panel becomes:

```
        Keeps 0:04.2 of 0:06.0                                 length row (replaces the time row)
        The original is kept.                                  its second line
[ > ] [###|======================|#######]                     transport row with handles
[ Cancel ]                         [ Save trimmed copy ]       replaces the toolbar, same height
```

- **Handles**: a teal frame on the filmstrip: a 3 pt bar along the top and bottom of the kept part, and at
  each end a teal handle 16 wide, radius 6 on its outer corners, with a 2 x 14 dark grip line. Touch target
  44 wide, centred on the handle's inner edge. Everything outside the frame is dimmed with 60% black. The
  handles start at the two ends of the recording.
- **Dragging a handle** moves that end; the picture follows the handle with exact seeks (the same chase as
  scrubbing), so the person sees the first or last frame they are keeping. The other handle never moves.
  The kept part is never shorter than 0.5 s; a handle stops there.
- **Between the handles** a touch scrubs as usual, clamped to the kept part. Play plays the kept part from
  the playhead (from the start handle when the playhead is at the end handle) and pauses at the end handle.
- **Length row**: "Keeps 0:04.2 of 0:06.0" (13 pt, text colour, id `player-trim-length`) with "The original is
  kept." under it (12 pt muted, id `player-trim-original`, Android `trim-original`). It is the place the
  screen says the original is never overwritten. In a short window (a phone on its side) the length row is
  folded into the strip's row, so the sentence sits in the row below, between Cancel and Save.
- **Save trimmed copy**: primary, id `player-trim-save` (Android tag `save-trim`, label "Save as a copy").
  Disabled until a handle has moved in from its end. While exporting it shows a spinner and "Saving…" and
  both buttons are disabled.
- **Cancel**: quiet, id `player-trim-cancel` (Android `trim-cancel`). Leaves the mode; the handles are
  forgotten; the playhead returns to where it was on entering.
- **The frame-step buttons stay in Trim mode and nudge the handle touched last** by one frame (on a long
  recording a point of the strip is many seconds, so a drag cannot be that exact). The grip of the handle they
  move is drawn bright. (Android's start handle moves to the next key frame instead, since a copy made without
  re-encoding can only begin on one.)

Saving: the copy is exported without re-encoding to a temporary file and moved into the library only when
it is complete, so a half-written copy is never listed. It is named `<name> (trimmed).mp4`, or `(trimmed
2)`, `(trimmed 3)` ... when that exists: an earlier copy is never replaced. The original file is not
opened for writing at any point. On success the mode ends, the list refreshes and the note reads "Saved a
trimmed copy. The original is kept." On failure the mode stays and the note reads "The trimmed copy could
not be saved. The original is unchanged."

A recording shorter than 1 s cannot be trimmed: the Trim button stays enabled and answers with the note
"This recording is too short to trim."

## 6. Delete

### 6.1 What Delete removes

There are no sidecar files on either platform. Exactly this is removed:

| Removed | Kept |
|---|---|
| The recording's one file (iOS: in `Documents/SnapEye Recordings/`; Android: its gallery row in Movies/SnapEye) | Copies of the recording saved to Photos |
| Its cached thumbnails (poster and filmstrip tiles, section 7.3) | Stills saved from it (Photos; Android: Pictures/SnapEye) |
| The PNG copies of its stills that were written to the temporary folder for sharing (`<name> still N.png`) | Its trimmed copies: they are recordings of their own, with their own rows |
| Its marks, which only ever lived in the open viewer | Every other recording |

The removal is permanent; nothing goes to a recently-deleted place.

### 6.2 The confirmation

A centred question. From the viewer it is drawn in the viewer's own look (iOS: a dark card on a scrim, ids
`player-delete-question`, `player-delete-confirm`, `player-delete-cancel`, because the system's alert is a
light panel that takes the app's other accent; Android: `AlertDialog` in the viewer's dark surface). From the
list, which is the app's own page, it is the system's alert in that page's look. Cancel is teal in the
viewer and the one red word is the delete itself:

- Title: **Delete this recording?**
- Message: **%@ will be removed from this device. Stills and copies you saved to Photos, and trimmed
  copies, are kept. This cannot be undone.** `%@` reads as a phrase: "The screen recording from 5 Dec 2026
  at 3:14 PM (0:42)" or "The trimmed copy from ..." (the length tells two made in one minute apart); for a
  file with its own name, that name in quotation marks.
  In the viewer, when there are marks, one more sentence follows: **Marks you have not saved as stills are
  lost too.**
  Android: **%1$s will be removed from your gallery. Stills you saved and trimmed copies are kept. This
  cannot be undone.** and the same marks sentence.
- Buttons: **Delete recording** (destructive role; Android: `colorScheme.error` text, tag `confirm-delete`
  in the viewer and `confirm-delete-row` in the list) and **Cancel** (the default).

### 6.3 What happens on confirm

From the viewer, in this order: pause; take the item out of the player (`replaceCurrentItem(with: nil)`;
Android `stopPlayback()`); remove the time observer; cancel thumbnail work; remove the file; clear its
cache and temporary stills; refresh the list; close the viewer. The list then shows one row fewer.

`CaptureModel.delete(_:)` becomes `@discardableResult func delete(_:) -> Bool` built on
`RecordingViewer.deletionPlan(for:library:caches:temporary:)`, which returns the list of URLs to remove (so
a unit test can state exactly what Delete touches). The file is removed through a file coordinator, since
the folder is open to the system's file browser. A file that is already gone counts as success. Any other
failure keeps everything, leaves the viewer open and shows the note "The recording could not be deleted."
(in the list: the same sentence in the Capture screen's message line). Android runs the delete on
`Dispatchers.IO` in both places and reports failure the same way instead of swallowing it.

### 6.4 Delete from the list

A viewer-only delete is slow for clearing many, so each row offers it too, behind the same confirmation:

- iOS: the row's trailing chevron becomes a quiet "…" button (`StudioMoreMenu`, id `recording-more-<file>`,
  label "More for this recording") whose menu holds **Delete recording**; the long-press menu holds the
  same single item. Both open the confirmation; nothing deletes without it. (The rows live in a card, not a
  system list, so there is no row swipe.)
- Android: the row has a quiet trash icon button (`delete-recording-N`, labelled "Delete") and its dialog,
  with the new text. (A word beside the title took the room it needs on a narrow screen.)

### 6.5 A recording that is still being written

**Cut (see 17).** No "Recording in progress" row is built: an unfinished file is never listed (`RecordingLibrary.isListed`, unit-tested), so there is nothing to explain or to delete by mistake. The text below is kept for the record only.

It cannot be opened or deleted, because its file is not finished: removing it mid-write would leave the
recorder writing into nothing. While one is being written the list shows, above the finished recordings,
one row that is not a button: a red dot, **Recording in progress**, and under it **It is still being
written. Stop the recording to open, trim or delete it.** (id `recording-writing`; no "…" button.)
iOS shows it when the hand-over folder holds an unfinished file (`BroadcastInbox.writing()`, new: the
`.part` files newer than a day) while the screen is being captured. Android shows it while `CaptureState`
is `Recording`.

## 7. Notes, errors and edge cases

### 7.1 The note

One floating glass capsule, centred, 8 under the top bar, at most two lines, max width 420: id
`player-note` (Android `player-message`). It is never an alert and reserves no space. It fades after 5 s
or when the next note replaces it; a tap dismisses it. It is announced to a screen reader when it appears.
It shows even when the chrome is hidden. Under UI test (`-SNAPEYE_UITEST`) it stays until replaced, so a
test never races the timer.

| Event | Note |
|---|---|
| Mark added | Marked 0:03.4 |
| Mark removed | Mark removed |
| Frame saved | Saved 1 frame to Photos. |
| Marked frames saved | Saved N frames to Photos. |
| Recording saved to Photos | Saved the recording to Photos. |
| Trim saved | Saved a trimmed copy. The original is kept. |
| Photos access refused (frames) | Photos access is off, so the frames couldn't be saved. With an **Open Settings** quiet button inside the capsule; stays until dismissed |
| Photos access refused (recording) | Photos access is off, so the recording couldn't be saved. With **Open Settings** |
| A frame could not be read | That frame could not be saved. |
| Trim failed | The trimmed copy could not be saved. The original is unchanged. |
| Too short to trim | This recording is too short to trim. |
| Delete failed | The recording could not be deleted. |

Raw system error text is never shown; it goes to the app's diary.

### 7.2 A recording that cannot be shown

The viewer still opens, with the top bar, and in place of the video a centred message (icon 28 pt muted,
title 17 semibold, helper 13 muted, max width 320; id `player-unplayable`). The filmstrip, play, frame
steps, Mark, Frame, Trim and Photos are not offered: the panel is one row holding only what still works (Share
and Delete; Delete alone for an empty recording's share).

| Case | How it is detected | Title | Helper | Still enabled |
|---|---|---|---|---|
| Cannot be played | The player item fails, or the file has no video track | This recording cannot be played. | The file may be damaged or unfinished. You can share it or delete it. | Share, Delete |
| Zero length | Length under 0.1 s | This recording is empty. | It stopped before any picture was saved. You can delete it. | Delete |
| File gone (removed in the system's file browser while listed) | The file does not exist on open | This recording is no longer on this device. | (none) | Done only; closing refreshes the list |

### 7.3 Thumbnail cache

`Caches/RecordingThumbs/<key>/` (Android: `cacheDir/recording-thumbs/<key>/`), where `<key>` is made from
the file name, byte size and modification time (Android: the row id and date modified), so a replaced file
never shows old pictures. It holds `poster.jpg` (longest side 256), `poster.txt` (the poster time) and
`strip-<n>-<i>.jpg`. Deleting a recording removes its folder; each list refresh removes folders whose
recording is gone. Losing the cache is harmless.

### 7.4 Other behaviour

- Sound plays through the playback audio session, so the recording is heard with the ring switch off; the
  session is released on close.
- Opening seeks once with zero tolerance when the item is ready, so a picture is always drawn before Play.
- The viewer pauses when the app leaves the foreground.
- Marks are kept for as long as the viewer is open (and across rotation); they are not stored (D4).

## 8. The black preview: remedy

The viewer was showing the recording's true first frame, which for a screen recording is SnapEye's own dark
screen. Nothing is wrong with playback, so the remedy is to stop presenting that frame as the recording:

### 8.1 Poster moment

`RecordingViewer.posterTime(duration:isDark:)` picks the first moment that is not dark: it tests the
frames at 0, 0.5, 1, 1.5, 2 and 3 s (those inside the recording) and returns the first whose mean luma is
0.10 or more on a 0...1 scale (computed on a 32 x 32 reduction); when all are dark it returns 0. The result
is cached with the poster.

### 8.2 Where it is used

- **The list**: each row shows the poster frame as a 48 x 48 thumbnail (radius 6, aspect fill) in place of
  the film icon; the icon is the placeholder until the picture is made (off the main thread). Android's
  row thumbnail uses the same moment instead of the first key frame.
- **The viewer opens on the poster moment and plays by itself from the start** (iPhone, iPad and Android; UI
  tests open it paused, as follows), the picture filling the screen. For
  a normal recording that is the first second or so, past SnapEye's own screen; the playhead's place on
  the filmstrip shows it is not at the very start, and dragging to the left edge shows the true beginning.
  Play runs from the playhead. A recording that is dark throughout opens at 0, honestly dark, and the
  filmstrip shows the same.
- Trim does not pre-set its start handle to the poster moment; cutting is always the person's own act.

### 8.3 Size

The other half of "mostly black" was size: the picture now fills the window at aspect fit, so a phone
screen recording is drawn at the full height of the phone.

### 8.4 Sideways recordings (found while checking)

`RecordingWriter` now reads the orientation attached to the first video buffer and sets the matching
transform on its video input, so a recording made with the phone held sideways plays upright in the viewer
and everywhere else. A turn of the phone during a recording is not followed (one orientation per file).
Unit test in `RecordingWriterTests`: buffers tagged left, right and upside-down give tracks whose
transformed size and angle are right.

## 9. Shared maths (pure, unit-tested)

Swift: `enum RecordingViewer` in `SnapEyeKit/RecordingViewer.swift`. Kotlin: `capture/Viewer.kt` with the
same functions in milliseconds. No UI types beyond numbers.

| Function | Rule |
|---|---|
| `tileCount(width, height, aspect)` | `clamp(ceil(width / (height x aspect)), 4, 40)`; 4 for a zero or negative input |
| `tileTimes(duration, count)` | `(i + 0.5) / count x duration` for each tile; empty for zero length |
| `x(for time, duration, width)` / `time(forX, duration, width)` | Linear, clamped to `0...width` and `0...duration`; zero length gives 0 |
| `frameDuration(nominalFrameRate)` | `1 / rate`, 1/30 for 0 or NaN, clamped to `1/120 ... 1/10` |
| `step(from, frames, frameDuration, duration)` | Moves whole frames, clamped |
| `Trim(start, end, duration)` with `movingStart(to:)`, `movingEnd(to:)`, `isCut`, `length` | Minimum kept length 0.5 s (the whole recording when it is shorter); the moved end stops against the minimum, the other end never moves. Android keeps `TrimRange` and gains the two movers |
| `canTrim(duration)` | `duration >= 1.0` |
| `markIndex(at time, marks, within tolerance)` | The mark under the playhead, for the Mark toggle; tolerance is one frame |
| `addMark` / `removeMark` | Sorted, no two within one frame (Android keeps its 200 ms rule in `Marks`) |
| `clock(seconds, tenths:)` | "0:03.4", "12:05.0", "1:02:03" |
| `title(forName:)` | Section 3 |
| `trimmedName(for name, existing:)` | Section 5's numbering; a copy of a copy does not stack the word ("A (trimmed)" gives "A (trimmed 2)", as on Android) |
| `posterTime(duration, isDark)` and `isDark(luma)` | Section 8.1 |
| `cacheKey(name, size, modified)` | Section 7.3; safe as a folder name |
| `deletionPlan(for:library:caches:temporary:)` | Section 6.1: the file, the cache folder, the temporary stills whose names start with `<name> still `; never a trimmed copy, never another recording |

## 10. Accessibility

- **Labels**: every icon button has the accessibility label in 4.3; labels name the action, states are
  values ("Play" / "Pause"; Mark reads "Mark this moment" or "Remove mark"). Disabled buttons stay in the
  tree as dimmed.
- **Scrubber**: `player-scrub` is one adjustable element, label "Position", value "0:03.4 of 0:06.0";
  one adjustment moves 1 s (one frame when the recording is under 10 s). iOS builds it with
  `accessibilityRepresentation` as a slider over `0...duration`; Android gives it `progressBarRangeInfo`
  and `setProgress` semantics (the existing test action keeps working). The ticks follow it as buttons.
- **Trim handles**: `player-trim-start` and `player-trim-end` (Android `trim-start`, `trim-end`) are
  adjustable elements, labels "Trim start" and "Trim end", value the handle's time, 0.1 s per adjustment.
  The length row is announced when a handle settles.
- **Video**: `player-video`, label "Recording", with the action "Show controls" / "Hide controls". With a
  screen reader or switch control on, the chrome never hides.
- **Order**: Done, title, note, video, frame back, time, frame forward, play, scrubber, ticks, chip,
  toolbar left to right.
- **Text size**: the top bar's lines (Done included: it is the same size as the title) and the toolbar's
  short labels scale up to the first accessibility size and stop there; the note, the length row and the
  unplayable message scale fully and wrap. At the biggest sizes the top bar's date and length take a line
  each rather than being cut short. When the six labels no longer fit their row at the person's size they
  are drawn at the standard size (a word is never cut); only when even those do not fit does the row show
  icons alone, and a long press on any toolbar button then shows its label large (the system's large
  content viewer). Android: a label that does not fit its slot breaks at its space ("Save" over "frame")
  before the row gives up its words. Nothing scrolls at any size.
- **Reduced motion**: chrome, note and mode changes switch without the fade; thumbnails appear without a
  cross-fade; nothing slides or scales in any setting.
- **Contrast**: text and icons on glass are `text` (#eef0f7) or `muted` (#9aa3b8) over a 72% dark glass;
  the destructive tint is the live-text red; the handles and ticks are teal with a dark edge so they read
  over light frames.
- Right-to-left layouts mirror the bars and the toolbar; the filmstrip always runs left to right in time,
  like the system's.

## 11. Strings

English, exact. "New" strings go in `apple/Localization/fragments/ios-recording-viewer.json` in all nine
languages (en, de, es, fr, it, ja, ko, pt-BR, zh-Hans; `"manual": true`), then `python3
apple/scripts/l10n.py merge` and `check`. No string names another company's product or another platform.

### 11.1 Apple

| String | Status | Where |
|---|---|---|
| Done | reused | Top bar |
| Screen recording | new | Title line 1; list row |
| Trimmed copy | new | Title line 1; list row |
| %1$@ · %2$@ | new (pattern: date, length) | Title line 2 |
| %1$@, %2$@ | new (pattern: short name, date) | The name inside the delete message |
| Play / Pause | reused | Play button label |
| Back one frame / Forward one frame | reused | Frame steps |
| Position | reused | Scrubber label |
| %1$@ of %2$@ | new | Scrubber value |
| %1$@ / %2$@ | new (pattern) | Time row |
| Share | reused | Toolbar short label |
| Share recording | reused | Toolbar label; menu item |
| Share marked frames | new | Share menu item |
| Mark | new | Toolbar short label |
| Mark this moment | reused | Mark label |
| Remove mark | reused | Mark label on a mark |
| Mark %1$lld at %2$@ | new | Tick label |
| Marked %@ | new | Note |
| Mark removed | new | Note |
| Frame | new | Toolbar short label |
| Save this frame | reused | Frame label |
| Save all marked frames | reused | Chip |
| Trim | reused | Toolbar label; title in Trim mode |
| Photos | new | Toolbar short label |
| Save recording to Photos | reused | Photos label |
| Delete | reused | Toolbar short label |
| Delete recording | new | Toolbar label; alert button; list menu item |
| Delete this recording? | new | Alert title |
| "%@" will be removed from this device. Stills and copies you saved to Photos, and trimmed copies, are kept. This cannot be undone. | new | Alert message |
| Marks you have not saved as stills are lost too. | new | Alert message, viewer with marks |
| Cancel | reused | Alert; Trim mode |
| Keeps %1$@ of %2$@. The original is kept. | new | Trim length row |
| Trim start / Trim end | reused | Handle labels |
| Save trimmed copy | reused | Trim primary |
| Saving… | new | Trim primary while exporting |
| Saved a trimmed copy. The original is kept. | reused | Note |
| The trimmed copy could not be saved. The original is unchanged. | new | Note |
| This recording is too short to trim. | new | Note |
| Saved 1 frame to Photos. / Saved %lld frames to Photos. / Saved the recording to Photos. | reused | Notes |
| Photos access is off, so the frames couldn't be saved. | reused | Note |
| Photos access is off, so the recording couldn't be saved. | reused (already in the catalog) | Note |
| Open Settings | new | Button in the two notes above |
| That frame could not be saved. | new | Note |
| The recording could not be deleted. | new | Note; Capture message |
| This recording cannot be played. | new | Unplayable title |
| The file may be damaged or unfinished. You can share it or delete it. | new | Unplayable helper |
| This recording is empty. | new | Zero length title |
| It stopped before any picture was saved. You can delete it. | new | Zero length helper |
| This recording is no longer on this device. | new | Missing file |
| Recording | reused | Video element label |
| Show controls / Hide controls | new | Video element action |
| More for this recording | new | List row "…" label |
| Recording in progress | new | List row |
| It is still being written. Stop the recording to open, trim or delete it. | new | List row |

No longer used by the app (left in their old fragment; removing strings is a merge-time clean-up): "Marked
moments", "Share the stills", "Play or pause".

### 11.2 Android

Reused keys: `player_play`, `player_pause`, `player_share`, `player_delete`, `player_delete_title`,
`stills_mark`, `stills_remove`, `stills_share` (the Share menu's frames item), `trim_title`, `trim_save`,
`trim_saved`, `player_failed`, `cancel`, plurals `stills_save`, `stills_saved`. `player_back` changes its
text to "Done". `player_delete_text` changes to the text in 6.2 and gains the `%1$s` placeholder in all
nine files. `player_title`, `stills_title`, `stills_text` and `trim_keep` are removed from all nine files
when nothing uses them (lint flags unused resources).

New keys, nine files each: `viewer_screen_recording` "Screen recording", `viewer_trimmed_copy` "Shorter
copy", `viewer_date_length` "%1$s · %2$s", `viewer_name_date` "%1$s, %2$s", `viewer_position` "Position",
`viewer_position_value` "%1$s of %2$s", `viewer_time` "%1$s / %2$s", `viewer_frame_back` "Back one frame",
`viewer_frame_forward` "Forward one frame", `viewer_share_short` "Share", `viewer_mark_short` "Mark",
`viewer_mark_at` "Mark %1$d at %2$s", `viewer_marked` "Marked %1$s", `viewer_mark_removed` "Mark removed",
`viewer_frame_short` "Frame", `viewer_save_frame` "Save this frame", `viewer_trim_length` "Keeps %1$s of
%2$s. The original is kept.", `viewer_trim_start` "Trim start", `viewer_trim_end` "Trim end",
`viewer_saving` "Saving…", `viewer_trim_failed` "The shorter copy could not be saved. The original is
unchanged.", `viewer_too_short` "This recording is too short to trim.", `viewer_delete_marks` "Marks you
have not saved as stills are lost too.", `viewer_delete_confirm` "Delete recording", `viewer_delete_failed`
"The recording could not be deleted.", `viewer_frame_failed` "That frame could not be saved.",
`viewer_unplayable` "This recording cannot be played.", `viewer_unplayable_help` "The file may be damaged
or unfinished. You can share it or delete it.", `viewer_empty` "This recording is empty.",
`viewer_empty_help` "It stopped before any picture was saved. You can delete it.", `viewer_gone` "This
recording is no longer on this device.", `viewer_video` "Recording", `viewer_show_controls` "Show
controls", `viewer_hide_controls` "Hide controls", `viewer_writing` "Recording in progress",
`viewer_writing_help` "It is still being written. Stop the recording to open, trim or delete it."

Android has no Photos permission case: it writes to its own gallery folders without asking.

## 12. Identifiers

### 12.1 iOS

| Id | Status | Now |
|---|---|---|
| `recording-<file>` | kept | List row (opens the viewer) |
| `player-done` | kept | Top bar |
| `player-video` | kept | The bare video surface; its frame equals the window's |
| `player-scrub` | kept, changed kind | The filmstrip. It is no longer a system slider on screen; tests reach it as `app.descendants(matching: .any)["player-scrub"]` and seek by tapping it at a normalised x (`coordinate(withNormalizedOffset: CGVector(dx: f, dy: 0.5)).tap()`), which is exact because the strip maps x to time linearly |
| `player-play`, `player-frame-back`, `player-frame-forward` | kept | Transport |
| `player-mark` | kept, now a toggle | Toolbar |
| `player-mark-N` | kept, moved | The tick on the filmstrip (was a row in a card) |
| `player-save-frame`, `player-save-photos` | kept | Toolbar |
| `player-save-marked` | kept, moved | The floating chip |
| `player-trim-start`, `player-trim-end` | kept, changed kind | The handles (were sliders); only present in Trim mode |
| `player-trim-save` | kept, moved | Only present in Trim mode: a test taps `player-trim` first |
| `player-note` | kept, moved | The floating note |
| `player-title`, `player-time`, `player-share`, `player-share-recording`, `player-share-frames`, `player-trim`, `player-trim-cancel`, `player-trim-length`, `player-delete`, `player-toolbar`, `player-top-bar`, `player-bottom-panel`, `player-unplayable`, `recording-more-<file>`, `recording-writing` | new | As named above. The alert's buttons are reached through `app.alerts` by their labels |
| `player-mark-remove-N` | removed | Mark toggles instead |
| `player-share-stills` | removed | The Share menu's "Share marked frames" |

### 12.2 Android tags

Kept: `recording-N`, `thumbnail`, `delete-recording-N`, `confirm-delete-row`, `player-back`, `play`,
`position`, `scrub` (still answers `SetProgress`), `mark`, `mark-N` (now the tick), `save-stills` (the
chip), `share-video`, `save-trim`, `delete-recording`, `confirm-delete`, `player-message`.
New: `player-video`, `player-title`, `frame-back`, `frame-forward`, `save-frame`, `trim`, `trim-start`,
`trim-end`, `trim-cancel`, `trim-length`, `share-recording`, `share-frames`, `player-toolbar`,
`player-unplayable`, `recording-writing`.
Removed: `unmark-N`, `share-stills`, `trim-text`, `trim-range`.

## 13. Test plan

Nothing here runs on a developer's machine beyond `swift build` / `swift test` of the kit's pure maths and
the l10n check; the rest runs in CI (`apple.yml`, `android.yml`).

### 13.1 Test recordings

`TestClip.make` gains an optional `colours:` list (one colour per second, the present four by default).
`CaptureModel.refresh()` seeds by launch argument, each only when its file is absent (no longer "only when
the library is empty", so one test's leftovers cannot starve another):

| Argument | File | Clip |
|---|---|---|
| `-SNAPEYE_SEED_RECORDING` | `SnapEye Recording sample.mp4` | As today: 320 x 180, 6 s, red, green, blue, white |
| `-SNAPEYE_SEED_TALL` | `SnapEye Recording tall.mp4` | 180 x 390 (a phone's shape), 6 s, the first 2 s near-black (#0b0d14), then green, blue, white, red |
| `-SNAPEYE_SEED_BROKEN` | `SnapEye Recording broken.mp4` | 64 bytes of zeros |

Every new UI test names the row it opens and never assumes how many rows exist.

### 13.2 Unit tests

`RecordingViewerTests.swift` (Swift) and `ViewerTest.kt` (Kotlin), the same cases:

1. Tile count: wide strip and tall recording give many tiles, capped at 40; wide recording floors at 4;
   zero inputs give 4. Tile times are centred in their slots and strictly rising.
2. x-to-time and back round-trip within half a point; out-of-range x clamps; zero length gives 0.
3. Frame duration from 30, 60, 0, NaN and 1000 fps; stepping clamps at both ends.
4. Trim: moving the start past the end stops 0.5 s short; moving the end before the start the same; the
   other end never moves; `isCut` is false for the full range; a 0.3 s recording keeps itself whole;
   `canTrim` is false under 1 s.
5. Marks: added in order, no two within a frame, `markIndex` finds the mark under the playhead and nothing
   a frame and a half away.
6. Clock text: 0, 3.44, 65, 3723 s.
7. Titles: SnapEye's own name, a trimmed copy, "(trimmed 3)", a foreign file name.
8. Trimmed names: first copy, second, third; never an existing name.
9. Poster time: bright at 0 gives 0; dark until 2 s gives 2; all dark gives 0; a 0.8 s recording only tests
   0 and 0.5. `isDark` at the 0.10 line.
10. **What Delete removes** (in a temporary folder holding a recording, its trimmed copy, another recording,
    a cache folder for each and temporary stills for two of them): the plan lists exactly the recording,
    its cache folder and its own stills; after carrying it out, the trimmed copy, the other recording and
    their caches and stills are still there; a second run on the now-missing file succeeds and removes
    nothing else. Android: `Library.discard` removes one row and the thumbnail folder, in `LibraryAndShotTest`.
11. `RecordingToolsTests`: trimming twice gives two files and the first is byte-identical afterwards; the
    original's bytes and modification date are unchanged; a failed export leaves no file in the library.
12. `RecordingWriterTests`: the orientation cases in 8.4.
13. `TestClipTests`: the `colours:` argument (a tall dark-lead clip's first frame is dark, its 2.5 s frame
    is not).
14. `StringsTest` (Android, existing) and `l10n.py check` (Apple) hold the nine-language rule.

### 13.3 iOS UI tests: `RecordingViewerUITests.swift`

A new class beside `SnapEyeUITests.swift` (XcodeGen takes the whole `UITests` folder; no project edit).
It launches with `-SNAPEYE_UITEST -SNAPEYE_SEED_RECORDING -SNAPEYE_SEED_TALL`, opens the Capture tab, and
sets the device back to portrait in teardown. Each test runs on the iPhone and the iPad lanes. No test
taps Frame, Photos, the chip or Share's items (they would raise the system's Photos question or sheet).

| Test | Asserts |
|---|---|
| `testTheViewerFillsTheScreenAndNeverScrolls` | Portrait, then landscape, for the wide clip and the tall clip: no scroll view exists inside the viewer; `player-video`'s frame equals the window's frame (within 1 pt); `player-done`, `player-play`, `player-scrub` and all six toolbar buttons exist, are hittable, lie inside the window and do not overlap each other; the top bar and the bottom panel do not overlap. Writes gallery pictures 1 to 4 |
| `testTheViewerOpensOnAPictureNotABlackFrame` | Opening the tall clip: the screen's centre pixel is not near-black (the poster moment is past the dark lead) and `player-time` does not start at 0:00.0; opening the wide clip: the centre pixel is red and the time is 0:00.0. This is the standing proof for the black-preview finding. Gallery picture 5 |
| `testTappingTheVideoHidesAndShowsTheControls` | Tap the video: `player-done` and the toolbar are gone and the video's frame has not changed; tap again: back. Gallery picture 6 |
| `testTheTitleIsShortAndReadable` | `player-title`'s label contains "Screen recording" and not ".mp4" or "SnapEye Recording sample" |
| `testAMarkShowsATickAndTheTickJumpsToIt` | Seek to 0.3 and mark: `player-mark-0` exists and lies within the scrubber's x range near 30%; `player-note` contains "Marked"; seek to 0.8, tap the tick: `player-time` reads the mark's time and `player-mark` now reads "Remove mark"; tap it: the tick is gone. Gallery picture 7 |
| `testFrameStepsMoveOneFrame` | From 0.5: forward changes `player-time` or the scrubber's value upward, back returns it |
| `testTrimWithTheHandlesSavesACopy` | Tap `player-trim`: the toolbar is replaced, `player-trim-save` is disabled, `player-done` is gone, `player-trim-length` contains "original"; drag `player-trim-start` to 25% and `player-trim-end` to 75% of the scrubber: the length row changes and Save enables (gallery picture 8); Cancel returns the toolbar with no new row in the list; trim again and Save: `player-note` contains "trimmed", and after Done the list holds `recording-SnapEye Recording sample (trimmed).mp4` (or the next number) and still holds the original |
| `testDeleteAsksFirstAndCancelKeepsTheRecording` | Open the tall clip, tap `player-delete`: an alert whose text contains "Screen recording" and "cannot be undone" (gallery picture 9); Cancel: the viewer is still open; Done: the row is still listed |
| `testDeleteRemovesTheRecordingFromTheListAndTheDisk` | Count rows; open the tall clip, Delete, confirm: the viewer closes, `recording-SnapEye Recording tall.mp4` is gone, the count is one lower, the wide clip and any trimmed copies are still listed. Then relaunch without the tall seed argument: the row is still absent, which proves the file left the disk and was not merely hidden (the list is read from the folder at launch) |
| `testDeleteFromTheListAsksFirst` | `recording-more-<file>` then "Delete recording": the same alert; Cancel keeps the row; again and confirm removes it. Gallery picture 10 |
| `testABrokenRecordingSaysSoAndCanBeDeleted` | With `-SNAPEYE_SEED_BROKEN`: opening it shows `player-unplayable`, `player-play` and `player-trim` are disabled, `player-delete` is enabled and works. Gallery picture 11 |

Sidecars on disk (the cache folder and temporary stills) are covered by unit test 10, where the file
system can be read; the UI test proves the list and the file.

Existing tests that follow the new screen (the only edits to `SnapEyeUITests.swift`, plus
`StoreCaptureTests.swift` lines 140-147): `testARecordingCanBeMarkedForStillsAndTrimmed` seeks by tapping
`player-scrub` at a normalised x instead of `adjust(toNormalizedSliderPosition:)`, expects ticks
`player-mark-0...2` on the filmstrip, removes a mark by tapping its tick then `player-mark` (was
`player-mark-remove-N`), checks `player-save-marked` and `player-save-frame` exist without tapping them,
taps `player-trim`, moves a handle, then `player-trim-save` and waits for the note containing "trimmed".
`testCaptureScreenStartsTheBroadcastAndListsRecordings` needs no change unless it reads the row's chevron.
The store capture drives the same new calls; its checked-in pictures are regenerated at the next release.

### 13.4 Android instrumented tests

`RecordingEditsTest` and `StoreShotsTest`: drop every `performScrollTo()` on the viewer's nodes (there is
no scroll container), tap `trim` before `save-trim`, set the range by swiping `trim-start` / `trim-end`
(or their `SetProgress`), keep `scrub`, `mark`, `save-stills`.

New `RecordingViewerTest.kt` (emulator lanes API 30 and 35), with a tall and a wide recording made by the
app's own recorder:

1. No node in the viewer has a scroll action; `player-video` is as tall as the root for the tall clip and
   as wide as the root for the wide clip (within 1 dp); every toolbar node is displayed and inside the
   root, in portrait and after `user_rotation 1`; the viewer is still open after rotating, with its marks.
2. A mark adds `mark-0`; tapping it moves `position`; `mark` then removes it.
3. Trim: `save-trim` is disabled until a handle moves; saving adds a second, shorter video to
   `Library.videos()` and the first is unchanged; Cancel adds nothing.
4. Delete in the viewer: the dialog names the recording and says it cannot be undone; Cancel keeps the row
   in `Library.videos()`; confirming removes exactly that row, keeps the trimmed copy, and closes the
   viewer.
5. A zero-byte gallery row opens to `player-unplayable` with Delete working.

Each test saves its picture with the existing `screencap` helper into `/sdcard/Download/snapeye-store/`
under names starting `viewer-`, which the emulator job already uploads on every run.

## 14. Screenshot gallery

Written by the UI tests on every CI run, for looking at the real result without a simulator at hand.

iOS: the UI-test step in `apple.yml` gains `TEST_RUNNER_SNAPEYE_SHOTS: ${{ runner.temp }}/viewer-shots`;
the tests write upright PNGs there (and attach the same picture to the result); one new step after it
uploads the folder with `if: always()` as `recording-viewer-shots-${{ matrix.device }}` (the pinned
upload action, `if-no-files-found: ignore`, 14 days). Names are `<device>-<orientation>-<state>.png`, with
device `iphone` or `ipad`.

| # | State | Orientations |
|---|---|---|
| 1 | `tall-open`: the tall recording as it opens (poster moment, chrome on) | portrait, landscape |
| 2 | `wide-open`: the wide recording as it opens | portrait, landscape |
| 3 | `tall-playing`: mid-playback, playhead mid-strip | portrait |
| 4 | `wide-end`: paused at the end | landscape |
| 5 | `tall-first-frame`: scrubbed to 0, the true dark first frame, for comparison with 1 | portrait |
| 6 | `chrome-hidden`: video only | portrait, landscape |
| 7 | `marks`: three ticks, the chip, Mark in its selected state, the "Marked" note | portrait, landscape |
| 8 | `trim`: Trim mode with both handles moved in | portrait, landscape |
| 9 | `delete-confirm`: the alert from the viewer | portrait |
| 10 | `list`: the recordings list with thumbnails and an open "…" menu; `list-delete-confirm` | portrait |
| 11 | `unplayable`: the broken recording | portrait |
| 12 | `large-text`: `tall-open` at the first accessibility text size | portrait (iPhone only) |

That is 17 pictures per device lane (16 on iPad).

Android (in the existing `SnapEye-android-emulator-api30` / `-api35` artifacts, `viewer-<state>-<w>x<h>.png`):
`viewer-tall-open`, `viewer-wide-open`, `viewer-tall-landscape`, `viewer-chrome-hidden`, `viewer-marks`,
`viewer-trim`, `viewer-delete-confirm`, `viewer-list`, `viewer-unplayable`. Tablet-sized pictures come
from the gated store-shots lane when it is next run.

## 15. Decisions made for the owner

| # | Decision | Why |
|---|---|---|
| D1 | The toolbar stays on the bottom edge in phone landscape | The Studio's compact layout keeps its rail on the bottom in landscape; one habit across the app. In landscape the time row folds into the transport row so the chrome is two short rows |
| D2 | The viewer uses the Studio's dark teal tokens, not the indigo of the other non-Studio screens | The standing rule is one dark, teal language; trim handles and ticks are teal with a dark edge |
| D3 | No "more" menu; Share moves from the top bar into the toolbar | Six actions fit one row on the narrowest phone; a menu would hide them and a second Share would double a control |
| D4 | Marks are not stored; they live while the viewer is open | No sidecar files exist today, the recordings folder is open to the system's file browser, and a hidden file per recording would make Delete and that folder harder to reason about. The delete message says unsaved marks are lost. Storing marks is a clean follow-up if wanted |
| D5 | Delete removes the one file plus its thumbnail cache and temporary share copies; trimmed copies, saved stills and Photos copies are kept | A trimmed copy is a recording in its own right with its own row; things already saved elsewhere are the person's |
| D6 | The confirmation is a centred alert, not a bottom sheet | The whole message is always shown, and it is the same on phone, tablet and Android |
| D7 | The list gets a "…" button per row (and the same item on long-press), both confirming | The long-press delete existed and was not found; a row of red bins would be loud. Android keeps its existing quiet "Delete" text button |
| D8 | No pinch or double-tap zoom | A double tap would delay every single tap that toggles the chrome, and stills and trimming want the whole frame. Not cheap enough for this pass |
| D9 | The viewer opens at the first non-dark moment (at most 3 s in), not at 0 | Every screen recording starts on SnapEye's own dark screen; opening there is what looked broken. The playhead shows where it is and the start is one drag away |
| D10 | Trim never pre-sets its handles | Cutting off the lead-in is the person's choice |
| D11 | Marked frames are saved from one floating chip; "Share the stills" becomes an item under Share | The old card is gone; the chip appears only when there are marks and reserves no space |
| D12 | Mark is a toggle (on a mark it removes it) | One button instead of a list of remove buttons; tapping a tick lands exactly on the mark |
| D13 | Minimum trimmed length 0.5 s on both platforms; under 1 s cannot be trimmed | Android's rule already; the old 0.2 s on iPhone could give a copy with no key frame |
| D14 | Trimmed copies are numbered, never replaced | The old silent replacement lost work |
| D15 | Android gets no "save to gallery" button | Its recordings already live in the gallery |
| D16 | Android's viewer is a full-screen dialog | Covers the tab bar without editing the app shell that the camera work may touch |
| D17 | The writer's orientation fault is fixed in the same work | Found while checking the black preview; sideways playback would be the next complaint |
| D18 | The store pictures of the old viewer are left as they are | Store art is a release matter; they are out of date and should be retaken at the next release |

## 16. Build order

1. The kit: `RecordingViewer.swift` with its tests, `TestClip` colours, numbered trim output via a
   temporary file, `BroadcastInbox.writing()`, the writer's orientation. `swift build`, unit tests in CI.
2. iPhone and iPad viewer, list row (thumbnail, title, "…", writing row), confirmed delete, seeds.
3. Strings fragment, merge, check.
4. iOS UI tests, the existing tests' follow-up, the gallery step in `apple.yml`.
5. Android: `Viewer.kt` with tests, the viewer, the dialog host, strings in nine files, instrumented tests.
6. `CHANGELOG.md`: one line at the top of [Unreleased].
7. `scripts/ci/try.sh apple.yml recviewer` and `scripts/ci/try.sh android.yml recviewer`; read the
   conclusion with `gh run view`; look at the gallery.

## 17. As built on iPhone and iPad: amendments

These replace the text above where they differ. They come from the design review and from building it.

**The black preview (section 8) is an inference, not a measurement.** No real screen recording was opened while this was built. What is proven in CI: the writer leaves no empty lead-in when sound arrives before the first picture (`testSoundBeforeTheFirstPictureLeavesNoEmptyLeadIn`); a recording that begins dark opens on its first moment that is not dark, large, and its own first frame is still dark when stepped to (`testTheViewerOpensOnAPictureNotABlackFrame`). What waits for a device: a real recording's first frame. Every open writes one diary line (`open: first frame luma …, poster …, video track starts …`), which settles it from the first real file.

**Playback.** `allowsExternalPlayback` is off (a second screen keeps showing the app). The first Play after opening, if nothing was touched, starts at 0:00, not at the poster moment. Frame steps use the player item's own stepping. Mark never pauses; the button reads "Remove mark" only while paused on a mark.

**Sound.** If the audio session is already play-and-record (the Studio holds it), the viewer leaves it alone; otherwise it sets playback and restores what was there when it closes. An interruption or a route change pauses.

**Layout** is one pure function, `RecordingViewer.layout(window:safeArea:labelWidths:timeWidth:)`, tested at 320x568, 568x320, 375x667, 667x375, 1024x1366 and a 320-wide slide-over. Compact means a window under 500 pt high: one row holds transport, time and the filmstrip, and the title is one line. The time row is 44 pt high. Toolbar words are all shown or none, decided from their measured widths. The toolbar words are "Share", "Mark", "Save frame", "Trim", "Save video", "Delete"; Save frame and Save video have different glyphs. Delete stands apart behind a hairline and a gap.

**Filmstrip.** Time runs between two 16 pt insets at every size. Ticks take no touches of their own: a tap within 14 pt of a mark lands exactly on it (`snap`), and each tick is an accessibility element `player-mark-N`. In Trim mode the playhead rides on the handle being moved, the frame-step buttons nudge the handle touched last, and the visible text is "Keeps 0:04 of 0:06". Tiles come from one generator off the main thread, at low priority, with a size cap; they are cancelled on close and on delete, made again 0.3 s after the width settles (the old ones stay meanwhile), and at most two tile sets are kept per recording. List posters are made one at a time, newest first.

**Delete.** Bound to the file, not to a row index, with its size and date taken when the question opens and checked again before anything is removed. The plan is `RecordingViewer.deletionPlan(forFile:caches:temporary:)`, keyed on the full file name with its extension: the file, its thumbnail folders (`Caches/RecordingThumbs/<file name>-<size>-<modified ms>/`), and its shared stills (`tmp/RecordingStills/<file name>/`). Trimmed copies and anything saved to Photos are kept. The delete is coordinated and off the main thread; the viewer closes after the alert is gone and before the list is read again, so it never draws a missing file. Delete is off while a save or trim runs. The one sentence of the question: "<what> will be removed from this device. Stills and copies you saved to Photos, and trimmed copies, are kept. This cannot be undone.", where <what> is "Screen recording, <date>, <length>" (no quotation marks; a file with its own name is quoted).

**Section 6.5 is cut.** No "Recording in progress" row, no `recording-writing`, no strings for it.

**Trimmed copies** are numbered ("(trimmed)", "(trimmed 2)"), show their own length and poster in the list, and the note reads "Saved a trimmed copy, 0:04 long. The original is kept."

**Share** is always a menu of two items ("Share recording", "Share marked frames"; the second waits until there is a mark), and the sheet is anchored to the button on a wide screen.

**Keyboard.** Space plays, Left and Right step a frame, Escape closes (or cancels Trim), Delete opens the question. Cancel is the question's default.

**Tests only.** `-SNAPEYE_RESET_LIBRARY`, `-SNAPEYE_SEED_TALL`, `-SNAPEYE_SEED_BROKEN` and `-SNAPEYE_PHOTOS allow|deny|slow` work only together with `-SNAPEYE_UITEST`. Under UI test the time text, the trim text and the play button carry exact numbers as their accessibility values. The gallery is the CI artifact `recording-gallery-<device>` (variable `SNAPEYE_VIEWER_SHOTS`).

**Capture tab, what changed in `CaptureScreen.swift`:** `ScreenRecording` (keeps its date), `CaptureModel.refresh`, `seedOnce`, `delete`, and the cache and temporary folder names; the `Photos` stand-in; in `CaptureScreen`, the list rows (`RecordingRow`), `askDelete`, `delete` and the alert. Nothing else on that screen moved.

**Sideways recordings (8.4)** are their own commit: the writer tags the track from the first buffer's orientation. Proven with generated buffers only.
