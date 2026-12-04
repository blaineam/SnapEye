// SnapEye Studio page. Everything the page shows comes from engine.state(); every action is
// engine.press(id, arg). Rendering follows the state/press architecture of docs/app: render a view
// only when what it shows changes, patch fast-moving values (meters, countdowns) in place.
import { pickEngine } from "./transports.js";
import { TRANSITIONS } from "./fake-engine.js";
import { views, patchLive } from "./views.js";
import { esc } from "./ui-lib.js";
import { chordOf, bound, what } from "./keys.js";

const params = new URLSearchParams(location.search);
const remote = params.has("remote");
const engine = pickEngine(params);
document.body.classList.toggle("remote", remote);

const TABS = [
  ["setup", "Setup", false], ["switcher", "Switcher", true], ["scenes", "Scenes", false], ["titles", "Titles", false],
  ["rundown", "Rundown", true], ["mixer", "Mixer", true], ["layouts", "Layouts", true], ["cameras", "Cameras", true], ["director", "Auto-director", true], ["captions", "Captions", true], ["presentation", "Presentation", true], ["follow", "Autopilot", true], ["media", "Media", true], ["edit", "Edit", false], ["stream", "Record & stream", true],
];
const BASE = TABS.filter(([, , r]) => !remote || r);
let tabs = BASE;
let tab = params.get("tab") || (remote ? "switcher" : "switcher");
if (!tabs.some(([k]) => k === tab)) tab = tabs[0][0];
const ui = { dragging: false, selection: {}, notice: null };
let last = null, lastSig = "", lastBanner = "";
const $ = (s) => document.querySelector(s);

const volatile = (s) => {
  const c = JSON.parse(JSON.stringify(s));
  delete c.clock; if (c.layout) c.layout.progress = c.layout.progress != null; if (c.autoLayout) delete c.autoLayout.lastAt; if (c.presentation) { const A = c.presentation.autopilot; if (A) { A.hold = A.holdMs > 0; delete A.holdMs; delete A.lastAt; if (A.undo) A.undo = { why: A.undo.why }; } c.presentation.live = { ...c.presentation.live, until: 0 }; c.presentation.cd = c.presentation.countdownLeft != null; delete c.presentation.countdownLeft; delete c.presentation.countdown; } delete c.captions.hearing; delete c.captions.hearingFinal; c.captions.cues = c.captions.cues.length; delete c.captions.onAir; delete c.captions.onAirId; c.mixer.channels.forEach((x) => delete x.level); delete c.mixer.master.level;
  delete c.director.speaking; for (const x of Object.values(c.cleanup || {})) for (const f of Object.values(x.features)) delete f.working; delete c.director.holdMs;
  if (c.standby.pending) delete c.standby.pending.until; c.standby.undoUntil = !!c.standby.undoUntil;
  if (c.edit?.rerender) c.edit.rerender.fraction = Math.round((c.edit.rerender.fraction ?? 0) * 20);
  if (c.streamOut) for (const d of c.streamOut.destinations) { delete d.kbps; delete d.dropped; delete d.uptimeSecs; }
  delete c.backup.bytes; delete c.notices; delete c.stream.startedAt;
  if (c.transition.active) c.transition.active = { to: c.transition.active.to };
  return JSON.stringify([tab, c, ui.selection, ui.sig]);
};


// A redraw replaces the page's elements. Keyboard and screen-reader users must not lose their place
// when it does: remember what had focus (and the caret in a field) by what it is, and put focus back
// on its new twin.
const FOCUSABLE = "a[href], button, input, select, textarea, [tabindex], summary";
function sigOf(el) {
  const data = [...el.attributes].filter((a) => a.name.startsWith("data-") || a.name === "id" || a.name === "name" || a.name === "aria-label" || a.name === "role").map((a) => a.name + "=" + (a.name === "data-count" ? "" : a.value)).sort().join("|");
  return el.tagName + "#" + data;
}
function focusKey(main) {
  const a = document.activeElement;
  if (!a || a === document.body || !main.contains(a) || !a.matches(FOCUSABLE)) return null;
  const sig = sigOf(a), same = [...main.querySelectorAll(FOCUSABLE)].filter((e) => sigOf(e) === sig);
  const key = { sig, index: same.indexOf(a), start: null, end: null, dir: null };
  try { if (typeof a.selectionStart === "number") { key.start = a.selectionStart; key.end = a.selectionEnd; key.dir = a.selectionDirection; } } catch { /* some inputs have no caret */ }
  return key;
}
function restoreFocus(main, key) {
  if (!key) return;
  const same = [...main.querySelectorAll(FOCUSABLE)].filter((e) => sigOf(e) === key.sig);
  const el = same[key.index] ?? same[same.length - 1];
  if (!el || el === document.activeElement) return;
  el.focus({ preventScroll: true });
  try { if (key.start !== null && typeof el.setSelectionRange === "function") el.setSelectionRange(key.start, key.end, key.dir ?? "none"); } catch { /* not a text field */ }
}

// Choosing a scene or a transition leaves focus on that control, and the operator's next key is
// Enter to take it: those controls pick something, they don't act, so the shortcut still works there.
const picks = (el) => !!el.closest(".scenes button, [role=radio]") && tab === "switcher";

function send(id, arg) {
  return Promise.resolve(engine.press(id, arg)).catch((e) => { ui.error = e.message || String(e); showError(); });
}
function showError() {
  const el = $("#notices"); const d = document.createElement("div");
  d.className = "banner warn"; d.setAttribute("role", "alert"); d.innerHTML = `<span class="grow">${esc(ui.error)}</span><button class="btn small" type="button">OK</button>`;
  d.querySelector("button").onclick = () => d.remove(); el.prepend(d); setTimeout(() => d.remove(), 6000);
}
const ctx = { remote, local: {}, send, fail: (e) => { ui.error = (e && e.message) || String(e); showError(); }, ui, engine, rerender: () => render(true), tabTo };

function tabTo(k) { tab = k; render(true); const t = $(`#tabs [data-tab="${k}"]`); if (t) t.scrollIntoView({ block: "nearest", inline: "nearest" }); }

function renderChrome(s) {
  $("#tabs").innerHTML = tabs.map(([k, l]) => `<button class="tab" role="tab" data-tab="${k}" aria-selected="${k === tab}" tabindex="${k === tab ? 0 : -1}">${l}</button>`).join("");
  const rec = s.recording.on, live = s.stream.live;
  $("#status").innerHTML = [
    live ? `<span class="pill onair" data-testid="onair"><i></i>On air</span>` : "",
    rec ? `<span class="pill onair" data-testid="recording"><i></i>Rec <span data-rectime></span></span>` : `<span class="pill" data-testid="idle"><i></i>Off air</span>`,
    s.standby.active ? `<span class="pill info" data-testid="standby-pill"><i></i>Standby</span>` : "",
    s.director.on ? `<span class="pill info" data-testid="auto-pill"><i></i>Auto</span>` : "",
    s.captions.enabled ? `<span class="pill info" data-testid="cc-pill"><i></i>CC${s.captions.hidden ? " hidden" : ""}</span>` : "",
    s.offline ? `<span class="pill onair"><i></i>Offline</span>` : "",
  ].join("");
  $("#recctl").innerHTML = `<button class="btn ${rec ? "danger" : ""}" data-act="record" aria-pressed="${rec}" data-testid="rec-top">${rec ? "Stop recording" : s.recording.phase === "preparing" ? "Starting… (cancel)" : "Record"}</button>` +
    `<button class="btn ${live ? "danger" : "primary"}" data-act="stream">${live ? "End stream" : "Go live"}</button>`;
  $("#foot").innerHTML = `Keys: <kbd>Enter</kbd> take · <kbd>C</kbd> cut · <kbd>1</kbd>–<kbd>9</kbd> preview · <kbd>Space</kbd> next cue · <kbd>B</kbd> back · <kbd>Shift+S</kbd> standby · <kbd>?</kbd> all shortcuts`;
}

function renderBanners(s) {
  const sb = s.standby;
  const parts = [];
  if (sb.pending) parts.push(`<div class="banner warn" data-testid="standby-pending" role="alert"><div class="grow"><b>Heard “${esc(sb.pending.phrase)}” (${Math.round(sb.pending.confidence * 100)}% sure).</b> ${sb.pending.kind === "standby" ? "Going to the standby card" : "Returning to the show"} in <span data-count="pending"></span>.<div class="bar" aria-hidden="true"><i data-bar="pending"></i></div></div><button class="btn small" data-act="standby_confirm">Do it now</button><button class="btn small primary" data-act="standby_cancel">Cancel</button></div>`);
  if (sb.undoUntil) parts.push(`<div class="banner info" data-testid="standby-undo"><span class="grow">${sb.undoKind === "standby" ? "Standby is on air." : "Back on the show."} You can still undo this for <span data-count="undo"></span>.</span><button class="btn small primary" data-act="standby_undo">Undo</button></div>`);
  if (s.director.on && s.director.holdMs > 0) parts.push(`<div class="banner info" data-testid="hold-banner"><span class="grow">You took over. The auto-director waits <b data-count="hold"></b> and then resumes.</span><button class="btn small" data-act="director_resume">Resume now</button></div>`);
  const A = s.presentation?.autopilot;
  if (A?.armed && A.holdMs > 0) parts.push(`<div class="banner info" data-testid="ap-hold-banner"><span class="grow">You took over the slides. The autopilot resumes in <b data-count="aphold"></b>.</span><button class="btn small" data-act="auto_resume">Resume now</button></div>`);
  if (A?.undo) parts.push(`<div class="banner info" data-testid="ap-undo-banner"><span class="grow">Autopilot moved the slides on. Undo for <b data-count="aundo"></b>.</span><button class="btn small primary" data-act="auto_undo">Undo</button></div>`);
  const key = JSON.stringify(parts);
  if (key !== lastBanner) { lastBanner = key; $("#notices").innerHTML = parts.join("") + s.notices.slice(-1).map((n) => `<div class="banner" data-testid="notice"><span class="grow">${esc(n.text)}</span><button class="btn small quiet" data-act="dismiss_notice" data-arg="${n.id}">OK</button></div>`).join(""); lastNoticeId = s.notices.at(-1)?.id; }
  else if (s.notices.at(-1)?.id !== lastNoticeId) { lastBanner = ""; renderBanners(s); }
}
let lastNoticeId;

function render(force) {
  const s = engine.state(); if (!s) return;
  // Presentation is optional: its tab exists only once it has been turned on in Setup.
  tabs = BASE.filter(([k]) => (k !== "presentation" || s.presentation?.enabled) && (k !== "follow" || s.follow) && (k !== "media" || s.media));
  if (!tabs.some(([k]) => k === tab)) tab = tabs[0][0];
  last = s;
  const sig = volatile(s);
  if (force || sig !== lastSig) {
    lastSig = sig;
    renderChrome(s);
    const v = views[tab];
    const main = $("#main");
    const scroll = main.scrollLeft;
    const a = document.activeElement, typing = !force && main.contains(a) && ((a.tagName === "INPUT" && ["text", "password", "number"].includes(a.type)) || a.tagName === "TEXTAREA") && a.value !== a.defaultValue;
    if (typing) { lastSig = ""; }   // a field is being typed in: leave it alone, draw again when it loses focus
    else if (!ui.dragging) { const f = focusKey(main); main.innerHTML = v.render(s, ctx); v.mount?.(main, s, ctx); main.scrollLeft = scroll; restoreFocus(main, f); }
    document.title = `${tabs.find(([k]) => k === tab)[1]} · SnapEye Studio`;
  }
  lastBanner = lastBanner; renderBanners(s);
  patchLive(document, s);
}

document.addEventListener("click", (e) => {
  const t = e.target.closest("[data-tab]"); if (t) { tabTo(t.dataset.tab); return; }
  const a = e.target.closest("[data-act]"); if (!a || a.disabled) return;
  const arg = a.dataset.arg;
  const act = a.dataset.act;
  if (act === "tab") return tabTo(arg);
  if (ctx.local?.[act]) return ctx.local[act](a, e);
  send(act, arg === undefined ? undefined : arg === "true" ? true : arg === "false" ? false : (/^-?\d+(\.\d+)?$/.test(arg) ? +arg : arg));
});
document.addEventListener("keydown", (e) => {
  if (e.target.closest?.("[role=tablist]") && (e.key === "ArrowRight" || e.key === "ArrowLeft")) {
    const i = tabs.findIndex(([k]) => k === tab) + (e.key === "ArrowRight" ? 1 : -1);
    tabTo(tabs[(i + tabs.length) % tabs.length][0]); $("#tabs [aria-selected=true]").focus(); return;
  }
  if (e.altKey && /^[1-9]$/.test(e.key) && tabs[+e.key - 1]) { e.preventDefault(); tabTo(tabs[+e.key - 1][0]); return; }
  if (last?.keys && !ui.capturing && !e.target.closest("input, select, textarea, dialog")) {
    const chord = chordOf(e), b = chord && bound(last.keys, chord);
    if (b && !(e.target.closest("button, a, [role=button]") && !picks(e.target) && (chord === "Enter" || chord === "Space"))) { e.preventDefault(); send("key", chord); return; }
  }
  if (e.target.closest("input, select, textarea, dialog") || e.ctrlKey || e.metaKey || e.altKey) return;
  const s = last; if (!s) return;
  const k = e.key;
  if (e.shiftKey && /^Digit[1-9]$/.test(e.code) && s.layouts?.[+e.code.slice(5) - 1]) { send("layout:" + s.layouts[+e.code.slice(5) - 1].id); return; }
  if (k === "?") { const d = $("#help"); d.innerHTML = helpHtml() + `<form method="dialog"><button class="btn primary">Close</button></form>`; d.showModal(); return; }
  if (s.keys) return; // the engine's key map is in charge; keys it doesn't bind do nothing
  if (k === "Enter" && (!e.target.closest("button, a, [role=button]") || picks(e.target))) send("take");
  else if (k === "c" || k === "C") send("cut");
  else if (/^[1-9]$/.test(k) && s.scenes[+k - 1]) send("set_preview", s.scenes[+k - 1].id);
  else if (k === " " && !e.target.closest("button")) { e.preventDefault(); send("cue_go"); }
  else if (k === "b" || k === "B") send("cue_back");
  else if (k === "S") send("standby_now");
  else if (k === "R" && e.shiftKey) send("record");
});
const helpHtml = () => last?.keys ? `<h2>Shortcuts</h2><table>${last.keys.bindings.map((b) => `<tr><td><kbd>${esc(b.chord)}</kbd></td><td>${esc(what(b))}</td></tr>`).join("")}<tr><td><kbd>Alt+1–9</kbd></td><td>Switch section</td></tr></table><p class="muted small">Change these in Setup.</p>` : `<h2>Shortcuts</h2><table>${[["Enter", "Take (preview to program)"], ["C", "Cut"], ["1–9", "Choose the preview scene"], ["Space", "Next cue"], ["B", "Previous cue"], ["Shift+S", "Go to the standby card (you can undo it)"], ["Shift+1–9", "Switch to that layout"], ["Shift+R", "Start or stop recording"], ["Alt+1–9", "Switch section"]].map(([a, b]) => `<tr><td><kbd>${a}</kbd></td><td>${b}</td></tr>`).join("")}</table>`;

engine.subscribe(() => render());
document.addEventListener("focusout", (e) => { if (!e.relatedTarget || !$("#main").contains(e.relatedTarget)) setTimeout(() => render(), 0); });
engine.start?.();
// Tests drive time and read state through this (manual clock only).
window.studioTest = { engine, advance: (ms) => { for (let t = 0; t < ms; t += 100) engine.tick(Math.min(100, ms - t)); }, tab: () => tab, render: () => render(true) };
if (engine.state()) render(true); else { const off = engine.subscribe(() => { off(); render(true); }); }
// If the engine never answers, say so in the window instead of leaving it blank.
setTimeout(() => {
  if (engine.state()) return;
  const why = engine.lastError?.() || "it gave no answer";
  $("#main").innerHTML = `<div class="card" role="alert" data-testid="engine-error" style="max-width:640px;margin:48px auto"><h2>Studio's engine isn't answering</h2><p>${esc(why)}</p><p class="muted small">Close this window and open Studio again. If it keeps happening, the app's log (SnapEye's log file) says why.</p><button class="btn primary" data-reload>Try again</button></div>`;
  $("#main").querySelector("[data-reload]").addEventListener("click", () => location.reload());
}, 8000);
