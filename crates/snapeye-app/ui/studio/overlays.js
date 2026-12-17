// Overlays other than designed titles: a banner, a news ticker, a countdown, a picture, a lower third,
// a social handle, a comment (design/STUDIO-PROTOCOL.md "Overlays"). What each kind and each field is
// called, in words; the list, the editor and the edit canvas are in titles.js.
import { esc } from "./ui-lib.js";

export const KIND_LABEL = { design: "Title", lower_third: "Lower third", banner: "Banner", ticker: "News ticker", countdown: "Countdown", image: "Picture", social: "Social handle", comment: "Comment" };
const FIELD_LABEL = { title: "Title", subtitle: "Subtitle", text: "Text", label: "Label", name: "Name", role: "Role", handle: "Handle", comment: "Comment", author: "Author", platform: "Platform" };
const FIELD_ORDER = { lower_third: ["title", "subtitle"], banner: ["text"], countdown: ["label"], social: ["handle", "platform"], comment: ["author", "text", "platform"] };
/** The label of a field as HTML: a real word when the key is known, else the key with a capital (left as it is). */
export const fieldLabel = (key, kind) => {
  const k = String(key);
  if (kind === "comment" && k === "text") return "Comment";
  if (FIELD_LABEL[k]) return FIELD_LABEL[k];
  return `<span data-no-i18n>${esc(k ? k[0].toUpperCase() + k.slice(1).replace(/_/g, " ") : "")}</span>`;
};
/** The fields of an overlay in the order a person reads them. */
export const fieldKeys = (o) => { const first = (FIELD_ORDER[o.kind] ?? []).filter((k) => k in (o.fields ?? {}) || o.kind !== "comment"); return [...first, ...Object.keys(o.fields ?? {}).filter((k) => !first.includes(k))]; };
export const STYLED = ["banner", "ticker", "countdown", "lower_third", "social", "comment"];
export const MOVES = [["none", "No movement"], ["fade", "Fade"], ["slide_left", "Slide from the left"], ["slide_right", "Slide from the right"], ["slide_up", "Slide up"], ["slide_down", "Slide down"], ["zoom", "Zoom"]];
export const OUTPUTS = [["stream", "Stream"], ["recording", "Recording"], ["virtual_camera", "Virtual camera"], ["ndi", "Network video"], ["srt", "SRT"], ["preview", "Preview"]];
export const clockText = (c) => { const t = Math.max(0, Math.ceil((c?.left_ms ?? 0) / 1000)); return `${String(Math.floor(t / 60)).padStart(2, "0")}:${String(t % 60).padStart(2, "0")}`; };
/** "2:30", "90" (seconds) or "1:02:03" are all understood. */
export const seconds = (t) => String(t).trim().split(":").reduce((a, p) => a * 60 + (+p || 0), 0);
export const timeText = (ms) => `${Math.floor(ms / 60000)}:${String(Math.round((ms % 60000) / 1000)).padStart(2, "0")}`;
