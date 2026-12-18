# The Studio guide (in-app help)

Status: content written 2026-12-18. The content file is complete in English; the native and web renderers and the
translations are built from it.

The guide replaces the four-paragraph "How Studio works" sheet. The owner's report: "This help is no where near
comprehensive enough to be the final form. It needs to cover everything included best use case examples like really
dive in deep to why it is so useful". So the guide is a manual, but a navigable one: nobody reads it top to bottom.

## Files

| File | What it is |
| --- | --- |
| `design/help/studio-guide.en.json` | The whole guide, in English. The one source both renderers read. |
| `design/help/check_guide.py` | Lint for the content file (`python3 design/help/check_guide.py --words`). Standard library only. |
| `design/STUDIO-HELP.md` | This file: the structure and the rules. |

A translation is a sibling file, `studio-guide.<lang>.json`, with the same ids, the same `only`, `paid` and `insert`
fields, and translated text. The checker reads every `studio-guide.*.json` beside it.

## Structure of the content file

```
{
  "schema": 1,
  "language": "en",
  "title": "…",
  "tags":   { "iphone": "…", "ipad": "…", "mac": "…", "web": "…", "apple": [...], "touch": [...] },
  "labels": { "paid": "Needs a Studio plan", "why": "Why it is useful", … },   // headings the renderers draw
  "start":  { "id": "start", "title", "summary", "panels": [...],
              "sections": [ { "title", "body": [Item] } | { "title", "steps": [Item] } ],
              "related": [topicId] },
  "topics": [ Topic ],
  "examples": [ Example ],
  "glossary": [ { "term", "text", "topic": topicId } ],
  "troubleshooting": [ { "id", "question", "cause", "fix": [Item], "topic": topicId, "only"? } ]
}

Topic   = { "id", "title", "summary", "panels": [panelId], "paid"?, "only"?,
            "why": [Item],                       // paragraphs
            "how": [ Task ],                     // each task is a titled, numbered list
            "goodToKnow": [Item],                // bullets
            "tryThis": [Item],                   // a small exercise, as steps
            "related": [topicId] }
Task    = { "title", "steps": [Item], "only"?, "paid"?, "insert"? }
Example = { "id", "title", "situation", "uses": [topicId], "paid"?, "only"?,
            "setup": [Item], "show": [Item],
            "why": [ { "feature", "topic": topicId, "text" } ] }
Item    = "plain text"
        | { "text": "…", "only"?: [tag], "paid"?: true }
        | { "insert": "supportNote" | "keys" }
```

### Topic ids and the panels they answer for

A panel's help button opens the first topic that lists that panel. Ids are stable: once shipped, never rename one
(translations, deep links and tests point at them).

| Topic id | Title | Panels / screens |
| --- | --- | --- |
| `start` | Start here | welcome, stage |
| `stage` | The stage: on air, next, Take and Cut | stage, scenes |
| `sources` | Cameras and other sources | scenes, effects |
| `phone-camera` | A phone as a camera | camera, scenes, effects |
| `scenes` | Scenes and layouts | scenes |
| `titles` | Titles and overlays | titles |
| `slides` | Slides and the presenter | slides, rundown |
| `audio` | Audio: the mixer and clean-up | audio |
| `effects` | Effects: turn, mirror and crop | effects |
| `media` | Media clips | media |
| `rundown` | The rundown and cues | rundown |
| `recording` | Recording | stage, outputs |
| `live` | Going live | stage, outputs |
| `outputs` | Sending the picture elsewhere | outputs |
| `remote` | Remote control | remote |
| `projects` | Projects and the samples | settings, welcome, scenes |
| `keys` | Keyboard shortcuts | stage, settings |
| `plans` | Plans and what is free | plan, settings |
| `privacy` | Privacy | settings, camera, remote |

Panel ids are the nine rail panels (`scenes`, `titles`, `audio`, `effects`, `media`, `slides`, `rundown`, `outputs`,
`settings`) plus the screens `stage`, `welcome`, `plan`, `camera`, `remote`. Where several topics list one panel, the
panel's own topic is the one whose id matches it (`scenes` for Scenes, `outputs` for Outputs, `projects` for Settings,
`stage` for the top-bar Help button).

Worked examples: `interview`, `product-demo`, `lecture`, `podcast`, `conference-talk`, `game-stream` (Apple only),
`sideline`, `music`, `town-hall`, `solo-rundown`.

### Variants: `only`

Four device tags: `iphone`, `ipad`, `mac`, `web` (the shared web Studio). Two shorthands: `apple` = iphone, ipad, mac;
`touch` = iphone, ipad. `only` lists the tags a node is shown on; a node without `only` is shown everywhere. `only`
works on a topic, a task, an example, a troubleshooting entry and a single item, and a child can only narrow its parent.

A renderer knows which one device it is, drops every node that does not list it, and numbers the steps that remain.
That is how an Apple build never shows a line written for another platform and the web build never shows an
Apple-only step. Nothing else distinguishes the builds: do not add layout tags (phone panel presentation is changing;
the guide says "open the Scenes panel", never how a panel is presented or closed).

### Paid: `paid`

`"paid": true` on a topic, task, example or item means it needs a Studio plan. Renderers draw the small label
`labels.paid` beside that heading or line. `"paid": false` on a task inside a paid topic means that task is free
(setting up a destination is free; going live is not). Wherever a paid topic or example is shown, and wherever
`{ "insert": "supportNote" }` appears, the renderer draws the app's existing optional-support note: `StudioSupportNote`
on Apple, `optionalSupport` in `plan.js` on the web. The guide never carries its own copy of that note and never a price.

### Inserts

- `supportNote`: the existing optional-support note (above).
- `keys`: the live key list from the engine's key map, drawn as the old help drew it. The guide never names a key for
  an engine action, because the map is saved per set-up and the defaults differ from some on-screen hints.

### Control names

A control's name is written exactly as the app shows it, inside curly quotes: “Take”. Nothing else goes in curly
quotes. Renderers may style these; a future lint can check each against the string catalogues of the platforms the
line is shown on. Straight quotes are not allowed in text.

## Rules for the text (binding)

1. Plain words a first-time person understands. Say why a thing is useful before how to press it.
2. Real worked examples, from neutral settings only: an interview, a podcast, a product demo, a class, a conference
   talk, a town-hall meeting, a game stream, a sports sideline, a music performance. `design/forbidden-words.txt`
   applies to every string.
3. No other company's product or site name: "a streaming service", "your video-call app", "another app on your network".
4. Apple lines never name another platform; web lines never name an Apple device or an Apple-only feature.
5. Paid things carry `paid`. No prices. No bundle is named: the app has no sentence for it to reuse today.
6. Privacy claims stay at what the code does: nothing is sent to us; picture and sound leave the device only through
   an output the person turns on.
7. Never claim a translation was reviewed by a native speaker.
8. Only what a person can do in the app today goes in. Left out on purpose because no screen offers them or the engine
   refuses them: browser guests, a live screen or window as a source, a still picture as a source, a browser remote,
   new scenes and the layer editor on the web, auto-ducking, standby by voice, titles set from a cue, the stinger
   transition, moment marks in Studio recordings, reloading the samples after first run.
9. Where another team's work is not merged yet (phone panels, the Effects rebuild, the shared multi-camera session, the
   camera screen, the recording viewer), describe the purpose and the gesture with labels that survive both designs.

## Keeping it current

- A change to a Studio control's name, place or behaviour changes the guide in the same commit. Search the content
  file for the old name in curly quotes.
- A new feature gets: a task in its topic, a line in "Good to know" for its limits, a glossary entry if it brings a
  new word, and a troubleshooting entry if it can refuse.
- Run `python3 design/help/check_guide.py --words` before committing. It checks the shape, ids and links, that every
  topic has something to show on every device it is offered on, the forbidden words, platform names on the wrong
  side, straight quotes, prices and colour words. It belongs in CI beside the string checks once the renderers land.
- Translations follow the English file; a translated file must pass the same checker.
- Size: the English file is about 16,000 words in all, about 13,000 as any one device shows it. That is on purpose
  (the owner asked for depth); the navigation, not the length, is what keeps it usable.

## Claims to confirm with the owner or on a device

These are written cautiously in the guide and should be revisited when checked:

- The auto-director and Standby depend on scenes and channels that only the starter project has by name. The guide
  tells people to rehearse them and says Standby needs a holding scene.
- Follow speech on Apple works from pasted words; no code was found that moves an opened deck from it. The guide says
  to rehearse and does not promise it.
- The Mac's virtual camera and microphone carry no paid label (the web's do), because no plan check was found on the
  Mac's path.
- A camera that cannot run with the others "says so": that is the multi-camera team's behaviour, not yet on main.
- Which sources fill a picture-in-picture layout on Apple is the engine's choice; the product-demo example relies on it.
- The game-stream example is Apple only: how a plain capture card becomes a scene on the web Studio was not confirmed.
- The grace period after a subscription lapses is written as "a few days".
