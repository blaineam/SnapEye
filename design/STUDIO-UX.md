# SnapEye Studio: the experience we are building

Owner direction (2026-12-03): the Studio interface grew feature by feature and it shows. It must become one
designed product: program-first, calm, fast to operate live, and obviously organised. Modern live-production
apps (the leading Mac live-streaming studios) are the bar for structure and polish; we build our own design,
our own look, and our own words. We take ideas, not their artwork or branding.

## Words

- No religious or venue-specific words anywhere in the product UI, fake data, tests' visible strings, store copy
  or docs: no pulpit, choir, sanctuary, sermon, pastor, scripture, hymn, congregation, CCLI. Use neutral
  words: Camera 1, Wide shot, Close-up, Guest, Lyrics -> "Lyrics" is fine, "Songs" is fine, "Slides", "Talk",
  "Reading", "Verse" only inside lyrics sections ("Verse 1", "Chorus" are song-structure words, allowed).
- Scripture/Bible import features stay as generic "Reference text" (a user-supplied text file with book/chapter/
  verse style references); the label is "Reference text". Autopilot modes: "Lyrics", "Reference quotes",
  "Talking points".
- Sample projects use neutral shows: "Weekly show", "Interview", "Product demo", "Class", "Event".

## Layout (every platform; web, Mac, iPad, iPhone adapt it)

1. The picture is the window. The program (or preview) fills the centre. Chrome is thin, translucent and quiet;
   nothing sits in the picture area except what the operator chose to overlay (safe-area guides, a tally).
2. Top bar (one row): the source picker for the main camera/input, the output mode (Stream / Record /
   Stream + Record), quick toggles for camera / screen / media, the profile or layout menu. State pills:
   LIVE with elapsed time, REC, viewers if available, a Preview Mode toggle.
3. Right-edge icon rail (vertical, always visible, labelled on hover and in a wide mode): Scenes and layouts,
   Titles and overlays, Audio mixer, Effects (colour, key, background), Media (clips, music), Comments, Guests,
   Rundown, Destinations, Settings. Each opens a panel that slides over the right third, never a new page;
   Esc closes; panels remember their scroll and open state.
4. Floating source strip along the bottom of the picture: thumbnails of cameras and scenes with live previews,
   tally borders (red = on air, green = preview), one click or key to switch, drag to reorder, an All / A-B
   switch for the two-camera case, a "+" to add a source. Hover shows the key.
5. Bottom controls: a large Go Live / End button in the centre (confirm before ending, "Starting…" and
   "Reconnecting…" states, pre-flight checks before going live), Record on the left, Preview Mode at the left,
   "Upcoming" shows and "New" at the right.
6. Everything else is progressive disclosure: advanced options live one level down in the panel
   ("More options"), never on the main surface. The first run shows a short guided setup, then a clean surface.

## What a good operator session feels like

- Switch cameras, take a clip, show a title, mute a mic, go live: each is one click or one key, with immediate
  feedback and no modal.
- Nothing blocks: a slow GPU, a slow disk or a bad network shows a status, never a frozen window.
- Everything has a keyboard shortcut and a Stream Deck / MIDI binding; shortcuts are shown where the control is.
- Undo for any scene, layout or title edit; a "revert to last saved layout".
- The design adapts: wide desktop (rail + strip), narrow (rail collapses to a bottom bar), iPad (full), iPhone
  (picture, strip, Go Live, a sheet for panels).
- Visual language: our own: dark neutral surfaces, one accent colour from design/BRAND.md (teal, never
  yellow/gold/amber), generous spacing, large touch targets, motion that explains (150-250 ms eases), and
  accessible: full keyboard operation, visible focus, screen-reader labels, contrast >= 4.5:1, reduced motion.

## Features to add (idea list from the best apps in this space; build all that fit)

Already built (re-home into the new layout): multiple cameras and a live switcher, scenes and layouts
(picture-in-picture, side by side, grid, speaker + strip), screen and window capture, video clips on a cue,
brand mark / watermark, titles and lower thirds, green screen and background removal, virtual camera and
microphone, NDI in/out, local recording with isolated (ISO) tracks, custom RTMP/SRT, Stream Deck / MIDI,
audio mixer with self-tuning clean-up, camera control and colour matching, IP cameras, phone as a camera,
slides and lyrics, captions, auto-director, autopilot.

To add:
- **Multistream** to several destinations at once with per-destination state (YouTube, Twitch, Facebook, LinkedIn,
  X, Instagram, custom RTMP, SRT, WHIP), key storage in the OS secret store, per-destination on/off while live.
- **Live scheduling**: an "Upcoming" list (title, description, destinations, time, thumbnail), one click to open a
  show with its settings; local only (no accounts), optional calendar (.ics) export.
- **Comments**: read the live chat from the destinations into a panel; click a comment to put it on screen as a
  lower-third style overlay; hide/ban helpers where the platform's open interface allows (public chat
  interfaces first; anything needing the owner's API credentials is a documented owner item).
- **Guests**: invite a remote guest by link (browser, no app; the phone-as-camera WebRTC path generalised), a
  green-room preview before they go live, mute / remove, show them in layouts with a name label.
- **Web widgets / browser overlays**: a web page or HTML/CSS overlay as a source (alerts, scoreboards, countdowns).
- **Overlay library**: lower-thirds, banners, tickers, countdown timers, social handles, images/animations with
  presets and a simple editor; transitions and animations on appear/disappear.
- **Real-time monitoring**: headphone/monitor output of the mix, per-source audio meters, a stream health panel
  (bitrate, dropped frames, network), pre-flight check before Go Live.
- **Pause**: pause the stream/recording to a holding screen without ending the show.
- **iPhone/iPad as a wired or wireless camera**; DSLR / mirrorless over USB (UVC / vendor drivers where
  possible), HDMI capture cards (UVC), Blackmagic DeckLink (SDK permitting).
- **Screen and app audio capture** per application; stereo audio mix with music players.
- **Presets**: a show preset saves scenes, overlays, audio, destinations; quick switch between presets.
- **Zoom/Meet/Teams companion**: virtual camera and microphone with a one-click "use in a call" helper.
- **Teleprompter** and notes for the host (built for autopilot; expose as a panel).
- **Templates and a first-run tour**; contextual help links.

## Process

1. se-studio-ui leads: write a click-through design (wireframes in HTML/CSS inside the real page, fake engine)
   of the layout above, review it with the owner via screenshots, then migrate every existing card/tab
   into the rail panels. Remove the tab strip.
2. Apple apps (se-macos, se-ios) build the same structure natively in SwiftUI (SnapEyeKit shared views):
   same rail, strip, Go Live. Windows/Linux keep the web UI in Tauri, sharing the exact same design.
3. Screens are the deliverable: every release candidate ships with a screenshot gallery of every panel on every
   platform; the owner reviews it before approval (design/RELEASE-GATE.md row "Studio experience review").
4. Automated guards: Chromium visual-diff goldens for each panel at 3 widths, accessibility checks, a "no
   forbidden words" lint over UI strings and fake data.
