// Neutral wording (owner decision 2026-12-17, design/STUDIO-POLISH.md 7.5): other companies' product,
// service and maker names are not shown in Studio. The page's own strings carry none. The engine still
// says some sentences with such names (crates studio-vcam, studio-host, studio-video, studio-io,
// studio-slides, studio-slides-out); until those are reworded there, each known sentence is swapped here
// for a neutral one before the page shows it.
// Only what a person reads changes: ids, kinds and everything sent to the engine stay as they are.
// The neutral sentences are the keys of the string tables (i18n/fragments/studio-neutral-names.json).
// Delete an entry here once the engine says it neutrally itself.
// Every entry is a whole engine sentence, or a long part of one, so text a person typed is not touched
// (esc() runs on that too). Short phrases a person could type belong in outputNote/outputProblem below,
// which run only on the engine's own fields. An entry is [text, neutral] or [pattern, neutral with $1].
const SWAPS = [
  ["Virtual camera works on this Windows 11 (no driver is installed). Apps that only list DirectShow cameras may not see it.", "The virtual camera works on this computer (no driver is installed). Apps that only list older kinds of camera may not see it."],
  ["Needs a virtual audio cable you install yourself (for example VB-CABLE or Virtual Audio Driver). SnapEye sends the program audio to its input; pick its output as the microphone in your meeting app.", "Needs a virtual audio cable you install yourself. SnapEye sends the program audio to its input; pick its output as the microphone in your meeting app."],
  ["The virtual camera needs Windows 11 22H2 or newer. On older Windows use OBS Virtual Camera next to SnapEye (SnapEye will not install an unsigned driver).", "The virtual camera needs a newer version of this computer's system. Until then, use a separate virtual camera program next to SnapEye (SnapEye will not install an unsigned driver)."],
  ["Virtual camera uses a macOS camera extension; macOS asks you to approve it once in System Settings.", "The virtual camera uses a camera extension; your computer asks you to approve it once in its settings."],
  ["Needs a virtual audio device you install yourself (for example BlackHole). SnapEye sends the program audio to it; pick it as the microphone in your meeting app.", "Needs a virtual audio device you install yourself. SnapEye sends the program audio to it; pick it as the microphone in your meeting app."],
  ["Windows needs a virtual audio cable for a virtual microphone, and SnapEye does not install a driver. Install one you trust (VB-CABLE, or the open-source Virtual Audio Driver), then pick it here.", "This computer needs a virtual audio cable for a virtual microphone, and SnapEye does not install a driver. Install one you trust, then pick it here."],
  ["macOS needs a virtual audio device for a virtual microphone. Install one you trust (BlackHole is free and open source), then pick it here.", "This computer needs a virtual audio device for a virtual microphone. Install one you trust, then pick it here."],
  ["Waiting for you to approve SnapEye Camera in System Settings.", "Waiting for you to approve SnapEye Camera in your computer's settings."],
  ["The virtual camera from Studio needs Windows or Linux for now; on a Mac it comes with the signed app", "The virtual camera from Studio is not available on this computer yet"],
  ["Studio imports PowerPoint (.pptx) and PDF files. Keynote and Google Slides: export to PowerPoint or PDF first", "Studio imports slide decks (.pptx) and PDF files. From other slide apps, export to .pptx or PDF first"],
  ["or export the deck to PDF from PowerPoint, Keynote or Google Slides and import the PDF instead.", "or export the deck to PDF from your slide app and import the PDF instead."],
  // a clip, a recording or a phone picture this computer cannot decode or encode
  ["Windows has no decoder for the video in this file. H.264 is part of Windows (on an N edition, add the Media Feature Pack in Settings, Apps, Optional features); HEVC, AV1 and VP9 need their video extensions from the Microsoft Store.", "This computer has no decoder for the video in this file. H.264 comes with the system (some editions need the system's optional media features, added in its settings); HEVC, AV1 and VP9 need their video extensions from the system's app store."],
  ["Windows N editions need the Media Feature Pack. Open Settings > System > Optional features (or Apps > Optional features on Windows 10) > View features, search for \"Media Feature Pack\", install it and restart SnapEye.", "This edition of the system lacks its optional media features. Open the system's settings, find the optional features, install the media features and restart SnapEye."],
  ["it needs the system's H.264 decoder (Media Foundation on Windows, GStreamer on Linux and Mac).", "it needs the system's H.264 decoder."],
  ["No H.264 encoder found (install GStreamer with x264 or VideoToolbox)", "No H.264 encoder found (install GStreamer with x264)"],
  ["Media Foundation did not start", "The system's media service did not start"],
  // the virtual camera's errors
  [/the virtual camera needs Windows 11 22H2 or newer \(this is build \d+\)/g, "the virtual camera needs a newer version of this computer's system"],
  ["Windows reported: ", "The system reported: "],
  // slide import: the refusal and the rows of the import report
  ["not a PowerPoint file: ", "not a slide deck (.pptx) file: "],
  ["SmartArt is drawn from the picture of it PowerPoint saved (shapes and text, not editable as a diagram)", "a diagram is drawn from the picture of it saved in the deck (shapes and text, not editable as a diagram)"],
  [/SmartArt \(([^)]*) layout\) is redrawn from its text and structure; PowerPoint's exact spacing, shapes and colours are not carried/g, "a diagram ($1 layout) is redrawn from its text and structure; the original's exact spacing, shapes and colours are not carried"],
  [/SmartArt layout ("[^"]*") is not drawn by the editable import \(use the flattened import for this slide\)/g, "the diagram layout $1 is not drawn by the editable import (use the flattened import for this slide)"],
  ["SmartArt diagram is not drawn by the editable import", "a diagram is not drawn by the editable import"],
  ["the table uses a built-in PowerPoint style that is rebuilt from its known recipe", "the table uses a built-in style that is rebuilt from its known recipe"],
  ["Imported from PowerPoint (editable)", "Imported from a slide deck (editable)"],
  // the network video output (same wording as the Apple app): the protocol's name stays only in the
  // sentences that say which runtime to install
  ["NDI is not available on this platform.", "Network video is not available on this device."],
  ["NDI could not start", "Network video could not start"],
];
// One cheap test first: nearly all text has none of these, and esc() runs for every piece of it.
const HINT = /Windows|macOS|System Settings|on a Mac|BlackHole|VB-CABLE|PowerPoint|Microsoft|Media Foundation|VideoToolbox|SmartArt|NDI (?:is not available on this platform|could not start)/;

/** The same text with every known name-carrying engine sentence said neutrally. */
export function neutral(text) {
  const s = String(text ?? "");
  if (!HINT.test(s)) return s;
  let out = s;
  for (const [from, to] of SWAPS) {
    if (typeof from === "string") { if (out.includes(from)) out = out.split(from).join(to); }
    else out = out.replace(from, to);
  }
  return out;
}

/** A slide output's name as shown: the engine prefixes a found cast device with a product name, and the
    network video output with its protocol's name. */
export const outputName = (o) => (o?.kind === "cast" ? String(o.name ?? "").replace(/^Chromecast: ?/, "Cast device: ") : o?.kind === "ndi" ? String(o.name ?? "").replace(/^NDI: ?/, "Network video: ") : String(o?.name ?? ""));

// What the engine says about a found cast device, each sent alone as the output's note. Matched as the
// whole note and only there, so the same words typed by a person anywhere else stay as typed.
const CAST_NOTES = {
  "Verified Chromecast": "Verified cast device",
  "Answered like a Chromecast (maker not checked)": "Answered like a cast device (maker not checked)",
  "Did not prove it is a Chromecast": "Did not prove it is a cast device",
};
/** A slide output's note as shown. */
export const outputNote = (o) => { const n = String(o?.note ?? ""); return CAST_NOTES[n] ?? n; };
/** A slide output's problem as shown: for a cast device the engine starts or labels it with a product name. */
export const outputProblem = (o) => { const p = String(o?.problem ?? ""); return o?.kind === "cast" ? p.replace(/(^|[^A-Za-z])Chromecast(?![A-Za-z])/g, (_, b) => `${b}${b === "" || /[.:!?]\s*$/.test(b) ? "Cast device" : "cast device"}`) : p; };

/** Slide outputs the page lists. The engine also sends a placeholder for a wireless-display kind that
    only another maker's devices can send to (kind "airplay", always unavailable here): it is left out,
    so "only outputs this computer can do are listed" holds and no product name is needed. */
export const listedOutputs = (outputs) => (outputs ?? []).filter((o) => o.kind !== "airplay");
