// SnapEye Studio page. Everything the page shows comes from engine.state(); every action is
// engine.press(id, arg). Rendering follows the state/press architecture of docs/app: render a view
// only when what it shows changes, patch fast-moving values (meters, countdowns) in place.
import { pickEngine } from "./transports.js";
import { TRANSITIONS } from "./fake-engine.js";
import { views, patchLive, isSample } from "./views.js";
import { esc, openMenu } from "./ui-lib.js";
import { syncCanvas } from "./titles.js";
import { openPaywall, lockEl, locked, planOf } from "./plan.js";
import { installPlanHost } from "./plan-host.js";
import { chordOf, bound, what } from "./keys.js";
import { start as startI18n } from "./i18n/i18n.js";

// The person's language before anything is drawn, so English never flashes (tables: ./i18n/<lang>.json).
await startI18n();

const params = new URLSearchParams(location.search);
const remote = params.has("remote");
if (!remote) installPlanHost();
const engine = pickEngine(params);
document.body.classList.toggle("remote", remote);

// The rail: each group is a panel that slides over the right of the picture; a group with several
// views shows them as small tabs at the top of the panel. [key, label, may the phone remote use it]
const GROUPS = [
  { id: "scenes", short: "Scenes", label: "Scenes and layouts", subs: [["scenes", "Scenes", false], ["layouts", "Layouts", true], ["director", "Auto-director", true]] },
  { id: "titles", short: "Titles", label: "Titles and overlays", subs: [["designer", "Titles", false], ["brand", "Brand mark", false]] },
  { id: "audio", short: "Audio", label: "Audio mixer", subs: [["mixer", "Mixer", true]] },
  { id: "effects", short: "Effects", label: "Effects", subs: [["cameras", "Cameras", true], ["picture", "Picture", true], ["captions", "Captions", true]] },
  { id: "media", short: "Media", label: "Media", subs: [["media", "Media", true], ["presentation", "Presentation", true]] },
  { id: "slides", short: "Slides", label: "Slides", subs: [["slides", "Slides", true]] },
  { id: "rundown", short: "Rundown", label: "Rundown", subs: [["rundown", "Rundown", true], ["follow", "Follow speech", true], ["library", "Saved", false]] },
  { id: "destinations", short: "Outputs", label: "Outputs", subs: [["stream", "Stream and record", true], ["edit", "Edit", false]] },
  { id: "settings", short: "Settings", label: "Settings", subs: [["projects", "Projects", false], ["plan", "Plan", false], ["setup", "Setup", false], ["support", "Support", false]] },
];
const ICONS = {
  scenes: '<rect x="3" y="4" width="8" height="7" rx="1.5"/><rect x="13" y="4" width="8" height="7" rx="1.5"/><rect x="3" y="13" width="8" height="7" rx="1.5"/><rect x="13" y="13" width="8" height="7" rx="1.5"/>',
  titles: '<path d="M4 6h16M12 6v13M8 19h8"/>',
  audio: '<path d="M5 20V10M10 20V4M15 20v-7M20 20V8"/>',
  effects: '<path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z"/>',
  media: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M10 9.5l5 2.5-5 2.5z"/>',
  slides: '<rect x="3" y="5" width="18" height="12" rx="2"/><path d="M8 21h8M12 17v4"/>',
  rundown: '<path d="M8 6h12M8 12h12M8 18h12"/><circle cx="4" cy="6" r="1"/><circle cx="4" cy="12" r="1"/><circle cx="4" cy="18" r="1"/>',
  destinations: '<path d="M4 12a8 8 0 0 1 16 0M7.5 12a4.5 4.5 0 0 1 9 0"/><circle cx="12" cy="12" r="1.2"/><path d="M12 13v7"/>',
  settings: '<circle cx="12" cy="12" r="3"/><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M18.4 5.6l-2.1 2.1M7.7 16.3l-2.1 2.1"/>',
};
let panel = null; // the open group's id, or null: the picture alone
let tab = null; // the open view inside the panel
const subsOf = (g, s) => g.subs.filter(([k, , r]) => (!remote || r) && (k !== "presentation" || s.presentation?.enabled) && (k !== "slides" || s.presentation?.enabled) && (k !== "follow" || s.follow) && (k !== "media" || s.media) && (k !== "designer" || s.designer || s.overlays));
const groupsOf = (s) => GROUPS.map((g) => ({ ...g, subs: subsOf(g, s) })).filter((g) => g.subs.length);
const groupOfTab = (k) => GROUPS.find((g) => g.subs.some(([x]) => x === k));
{ const t0 = params.get("tab"), g0 = t0 && groupOfTab(t0); if (g0) { panel = g0.id; tab = t0; } }
const stored = (k, d) => { try { return localStorage.getItem("studio." + k) ?? d; } catch { return d; } };
const keep = (k, v) => { try { localStorage.setItem("studio." + k, v); } catch { /* nothing to remember with */ } };
const ui = { dragging: false, selection: {}, notice: null, previewMode: stored("previewMode", "0") === "1" };
// Dots on the rail for things that are happening right now.
const BADGES = { destinations: (s) => s.stream.live, media: (s) => !!s.media?.clips?.some((c) => c.state === "playing"), rundown: (s) => s.cueIndex >= 0 && s.cueIndex < s.cues.length - 1 && false };
let last = null, lastSig = "", lastBanner = "", sentClock = false;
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
  return JSON.stringify([panel, tab, ui.previewMode, c, ui.selection, ui.sig, s.scenes.map((x) => !!engine.thumb?.(x.id))]);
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
const picks = (el) => !!el.closest("#stage .scenes button, #stage [role=radio]");

function send(id, arg) {
  return Promise.resolve(engine.press(id, arg)).catch((e) => {
    // A refusal because of the plan opens the paywall (not an error banner); the page is redrawn so a control the person just flipped goes back.
    if (e.code === "paid_feature") { openPaywall(engine.state(), e.feature); render(true); return; }
    ui.error = e.message || String(e); showError();
  });
}
/** Ask before something is removed: resolves true on the red button. A title with {1} in it carries
 *  the name inside the sentence ('Delete "{1}"?'); otherwise the name is shown under the title. */
function ask(title, name, note, yes) {
  const d = $("#confirm"), own = `<span data-no-i18n>${esc(name)}</span>`, inline = title.includes("{1}");
  d.innerHTML = `<h2 data-testid="confirm-title">${inline ? esc(title).replace("{1}", own) : esc(title)}</h2>${inline ? "" : `<p><b data-no-i18n>${esc(name)}</b></p>`}${note ? `<p class="muted">${note.includes("{1}") ? esc(note).replace("{1}", own) : esc(note)}</p>` : ""}<form method="dialog" class="row end"><button class="btn quiet" value="no" data-testid="confirm-no">Cancel</button><button class="btn danger" value="yes" data-testid="confirm-yes">${esc(yes)}</button></form>`;
  return new Promise((done) => { d.onclose = () => done(d.returnValue === "yes"); d.returnValue = "no"; d.showModal(); });
}
/** Delete a scene. One that is on air, or picked next, is replaced first: the stage is never left empty. */
async function deleteScene(id) {
  const s = engine.state(), sc = s?.scenes.find((x) => x.id === id); if (!sc) return;
  const other = s.scenes.find((x) => x.id !== id && !x.hidden);
  if (!other) { ui.error = "Add another scene first: the stage can't be left empty."; showError(); return; }
  const live = s.program === id, next = s.preview === id;
  const note = live ? "It is on air. Studio puts another scene on air first." : next ? "It is picked next. Studio picks another scene first." : "";
  if (!(await ask("Delete this scene?", sc.name, note, "Delete scene"))) return;
  if (live) { await send("set_preview", other.id); await send("cut"); }
  if (live || next) await send("set_preview", other.id);
  await send("scene_delete", id);
}
function showError() {
  const el = $("#notices"); const d = document.createElement("div");
  d.className = "banner warn"; d.setAttribute("role", "alert"); d.innerHTML = `<span class="grow">${esc(ui.error)}</span><button class="btn small" type="button">OK</button>`;
  d.querySelector("button").onclick = () => d.remove(); el.prepend(d); setTimeout(() => d.remove(), 6000);
}
const ctx = { remote, local: {}, send, ask, fail: (e) => { ui.error = (e && e.message) || String(e); showError(); }, ui, engine, rerender: () => render(true), tabTo };

ctx.local.delete_scene = (a) => deleteScene(a.dataset.arg);
// A scene tile's menu: right-click the tile, or the "…" that shows on hover and focus.
function sceneMenu(anchor, id) {
  openMenu(anchor, [
    { id: "edit-scene", label: "Edit scene", run: () => { ui.selection.scene = id; tabTo("scenes"); } },
    { id: "delete-scene", label: "Delete scene…", destructive: true, run: () => deleteScene(id) },
  ].filter((x) => !remote || x.id !== "edit-scene"));
}
ctx.local.scene_menu = (a) => sceneMenu(a, a.dataset.arg);
document.addEventListener("contextmenu", (e) => { const t = e.target.closest("#stage .sourcestrip .scene"); if (t?.dataset.sceneId) { e.preventDefault(); sceneMenu(t, t.dataset.sceneId); } });
function tabTo(k) {
  if (k === "switcher") return closePanel();
  const g = groupOfTab(k); if (!g) return;
  panel = g.id; tab = k; render(true);
}
function openGroup(id) { const s = engine.state(), g = s && groupsOf(s).find((x) => x.id === id); if (!g) return; panel = id; if (!g.subs.some(([k]) => k === tab)) tab = g.subs[0][0]; render(true); }
function closePanel() { panel = null; render(true); }

const LOCKED_HELP = "Recording and going live need the Studio plan. You can try everything else.";
function renderChrome(s) {
  const groups = groupsOf(s);
  $("#rail").innerHTML = groups.map((g) => `<button class="railbtn" data-panel="${g.id}" id="studio-rail-${g.id}" data-testid="studio-rail-${g.id}" aria-pressed="${g.id === panel}" aria-label="${g.label}" title="${g.label}"><svg class="ic" viewBox="0 0 24 24" aria-hidden="true">${ICONS[g.id] ?? ""}</svg><span class="raillabel" aria-hidden="true">${g.short ?? g.label}</span>${BADGES[g.id]?.(s) ? `<i class="dot" aria-hidden="true"></i>` : ""}<span class="railtip">${g.label}</span></button>`).join("");
  const open = groups.find((g) => g.id === panel);
  $("#panel").hidden = !open;
  document.body.classList.toggle("panel-open", !!open);
  // Effects › Picture on a phone (or a short landscape window) is a whole-screen sheet: the stage needs the room.
  document.body.classList.toggle("fx-open", !!open && tab === "picture");
  if (open) {
    $("#panel-title").textContent = open.label;
    $("#panel-icon").innerHTML = ICONS[open.id] ?? "";
    $("#subtabs").innerHTML = open.subs.length > 1 ? open.subs.map(([k, l]) => `<button class="tab" role="tab" data-tab="${k}" aria-selected="${k === tab}" tabindex="${k === tab ? 0 : -1}">${l}</button>`).join("") : "";
    $("#panel").setAttribute("aria-label", open.label);
  }
  // "live" for the Go Live button also covers a stream that is still starting, so one press ends it.
  const rec = s.recording.on, onAir = s.stream.live || !!s.streamOut?.live, live = onAir || !!s.streamOut?.destinations.some((d) => ["connecting", "live", "reconnecting"].includes(d.state));
  $("#status").innerHTML = [
    onAir ? `<span class="pill onair" data-testid="onair" id="studio-pill-live"><i></i>Live</span>` : `<span class="pill" data-testid="offair"><i></i>${live ? "Starting…" : "Off air"}</span>`,
    rec ? `<span class="pill onair" data-testid="recording" id="studio-pill-rec"><i></i>Rec <span data-rectime></span></span>` : `<span class="pill" data-testid="idle"><i></i>Not recording</span>`,
    s.pause?.paused ? `<span class="pill info" data-testid="paused-pill"><i></i>Paused</span>` : "",
    s.standby.active ? `<span class="pill info" data-testid="standby-pill"><i></i>Standby</span>` : "",
    s.director.on ? `<span class="pill info" data-testid="auto-pill"><i></i>Auto</span>` : "",
    s.captions.enabled ? `<span class="pill info" data-testid="cc-pill"><i></i>CC${s.captions.hidden ? " hidden" : ""}</span>` : "",
    s.offline ? `<span class="pill onair"><i></i>Offline</span>` : "",
  ].join("");
  const pm = $("#previewmode"); pm.checked = ui.previewMode; pm.setAttribute("aria-checked", String(ui.previewMode));
  const phase = s.recording.phase;
  const ctl = (cls, id, act, testid, text, attrs = {}) => {
    const b = document.createElement("button");
    b.className = cls; b.id = id; b.dataset.act = act; b.dataset.testid = testid; b.textContent = text;
    for (const [k, v] of Object.entries(attrs)) b.setAttribute(k, v);
    return b;
  };
  const kids = [];
  // Record and Go Live are always both there. A locked one says why in its help text; the gate itself is the engine's.
  const lockOn = (b, feature) => { const l = !rec && !live && lockEl(s, feature); if (l) { b.append(" ", l); b.dataset.locked = feature; b.title = LOCKED_HELP; } return b; };
  kids.push(lockOn(ctl(`btn ${rec ? "danger" : ""}`, "studio-record", "record", "rec-top", rec ? "Stop recording" : phase === "preparing" ? "Starting…" : "Record"), "recording"));
  if (live || rec || s.pause?.paused) kids.push(ctl("btn", "studio-pause", "pause", "pause", s.pause?.paused ? "Resume" : "Pause", { "aria-pressed": String(!!s.pause?.paused), title: "Pause: put the holding card on air (Ctrl+H)" }));
  kids.push(lockOn(ctl(`btn golive ${live ? "danger" : ""}`, "studio-golive", "stream", "golive-bar", live ? "End stream" : "Go Live"), "live"));
  $("#recctl").replaceChildren(...kids);
  const fm = $("#freemark"), pl = planOf(s); fm.hidden = !(pl && pl.enforced && !pl.paid);
}

function renderBanners(s) {
  const sb = s.standby;
  const parts = [];
  if (sb.pending) parts.push(`<div class="banner warn" data-testid="standby-pending" role="alert"><div class="grow"><b>Heard “${esc(sb.pending.phrase)}” (${Math.round(sb.pending.confidence * 100)}% sure).</b> <span>${sb.pending.kind === "standby" ? "Going to the standby card" : "Returning to the show"} in <span data-count="pending" data-no-i18n></span>.</span><div class="bar" aria-hidden="true"><i data-bar="pending"></i></div></div><button class="btn small" data-act="standby_confirm">Do it now</button><button class="btn small" data-act="standby_cancel">Cancel</button></div>`);
  if (sb.undoUntil) parts.push(`<div class="banner info" data-testid="standby-undo"><span class="grow">${sb.undoKind === "standby" ? "Standby is on air." : "Back on the show."} You can still undo this for <span data-count="undo" data-no-i18n></span>.</span><button class="btn small" data-act="standby_undo">Undo</button></div>`);
  if (s.director.on && s.director.holdMs > 0) parts.push(`<div class="banner info" data-testid="hold-banner"><span class="grow">You took over. The auto-director waits <b data-count="hold" data-no-i18n></b> and then resumes.</span><button class="btn small" data-act="director_resume">Resume now</button></div>`);
  const A = s.presentation?.autopilot;
  if (A?.armed && A.holdMs > 0) parts.push(`<div class="banner info" data-testid="ap-hold-banner"><span class="grow">You took over the slides. Follow speech resumes in <b data-count="aphold" data-no-i18n></b>.</span><button class="btn small" data-act="auto_resume">Resume now</button></div>`);
  if (A?.undo) parts.push(`<div class="banner info" data-testid="ap-undo-banner"><span class="grow">Follow speech moved the slides on. Undo for <b data-count="aundo" data-no-i18n></b>.</span><button class="btn small" data-act="auto_undo">Undo</button></div>`);
  if (engine.demo && s.scenes.some((x) => isSample(x.id))) parts.push(`<div class="banner info" data-testid="demo-samples"><span class="grow">Sample set-up: these cameras, titles and sounds are examples.</span><button class="btn small" data-act="demo_clear" data-testid="demo-clear">Clear samples</button></div>`);
  const key = JSON.stringify(parts);
  if (key !== lastBanner) {
    lastBanner = key;
    const box = $("#notices");
    box.innerHTML = parts.join("");
    for (const n of s.notices.slice(-1)) {
      const row = document.createElement("div"); row.className = "banner"; row.dataset.testid = "notice";
      const msg = document.createElement("span"); msg.className = "grow"; msg.textContent = String(n.text);
      const ok = document.createElement("button"); ok.className = "btn small quiet"; ok.dataset.act = "dismiss_notice"; ok.dataset.arg = String(n.id); ok.textContent = "OK";
      row.append(msg, ok); box.append(row);
    }
    lastNoticeId = s.notices.at(-1)?.id;
  }
  else if (s.notices.at(-1)?.id !== lastNoticeId) { lastBanner = ""; renderBanners(s); }
}
let lastNoticeId;

// Draw a view into a container, unless a field in it is being typed in; keeps focus where it was.
function paint(container, view, s, force) {
  const a = document.activeElement;
  const typing = !force && container.contains(a) && ((a.tagName === "INPUT" && ["text", "password", "number"].includes(a.type)) || a.tagName === "TEXTAREA") && a.value !== a.defaultValue;
  if (typing || ui.dragging) return false;
  const scroll = container.scrollLeft, top = container.scrollTop, f = focusKey(container);
  container.innerHTML = view.render(s, ctx); view.mount?.(container, s, ctx);
  container.scrollLeft = scroll; container.scrollTop = top; restoreFocus(container, f);
  return true;
}

function render(force) {
  const s = engine.state(); if (!s) return;
  const groups = groupsOf(s);
  if (panel && !groups.some((g) => g.id === panel)) panel = null;
  const open = groups.find((g) => g.id === panel);
  if (open && !open.subs.some(([k]) => k === tab)) tab = open.subs[0][0];
  // The title editor lives in the Titles panel: leaving that panel (or closing it) closes the editor and its canvas.
  if (ui.selection.titleEdit && !(open?.id === "titles" && tab === "designer")) ui.selection.titleEdit = null;
  last = s;
  // The stage clock follows this computer's time zone (sent once, when the engine has slides).
  if (s.presentation?.available && s.presentation?.enabled && !sentClock) { sentClock = true; send("pres_clock_offset", { minutes: -new Date().getTimezoneOffset() }); }
  const sig = volatile(s);
  if (force || sig !== lastSig) {
    lastSig = sig;
    renderChrome(s);
    document.body.classList.toggle("preview-mode", ui.previewMode);
    // the picture: always there; the panel: only when a group is open
    const a = paint($("#stage"), views.switcher, s, force);
    const b = open ? paint($("#main"), views[tab], s, force) : true;
    if (!a || !b) lastSig = "";   // a field is being typed in: leave it alone, draw again when it loses focus
    document.title = `${open ? open.label + " · " : ""}SnapEye Studio`;
    syncCanvas(s, ctx);   // the one edit canvas: on the on-air picture, or at the top of a narrow panel
  }
  lastBanner = lastBanner; renderBanners(s);
  patchLive(document, s);
  queueMicrotask(paintLive);   // a redraw makes new picture elements: give them the picture at once
}

document.addEventListener("click", (e) => {
  const r = e.target.closest("[data-panel]"); if (r) { if (r.dataset.panel === panel) closePanel(); else openGroup(r.dataset.panel); return; }
  if (e.target.closest("#panel-close")) { closePanel(); return; }
  if (e.target.closest("#previewmode")) { ui.previewMode = !ui.previewMode; keep("previewMode", ui.previewMode ? "1" : "0"); render(true); return; }
  if (e.target.closest("#helpbtn")) { showHelp(); return; }
  if (e.target.closest("#freemark")) { openPaywall(engine.state(), "recording"); return; }
  // Without Preview first a click on a scene goes straight to air.
  const tile = !ui.previewMode && e.target.closest("#stage .sourcestrip .scene"); if (tile && !tile.disabled) { send("set_preview", tile.dataset.sceneId); send("cut"); return; }
  const t = e.target.closest("[data-tab]"); if (t) { tabTo(t.dataset.tab); return; }
  const a = e.target.closest("[data-act]"); if (!a || a.disabled) return;
  const arg = a.dataset.arg;
  const act = a.dataset.act;
  if (act === "tab") return tabTo(arg);
  if (act === "demo_clear") return void engine.demo.clear().catch((err) => ctx.fail(err));
  if (ctx.local?.[act]) return ctx.local[act](a, e);
  send(act, arg === undefined ? undefined : arg === "true" ? true : arg === "false" ? false : (/^-?\d+(\.\d+)?$/.test(arg) ? +arg : arg));
});
document.addEventListener("keydown", (e) => {
  if (e.target.closest?.("#subtabs") && (e.key === "ArrowRight" || e.key === "ArrowLeft")) {
    const g = last && groupsOf(last).find((x) => x.id === panel); if (g) { const i = g.subs.findIndex(([k]) => k === tab) + (e.key === "ArrowRight" ? 1 : -1); tabTo(g.subs[(i + g.subs.length) % g.subs.length][0]); $("#subtabs [aria-selected=true]")?.focus(); return; }
  }
  if (e.ctrlKey && (e.key === "h" || e.key === "H") && last && !last.keys) { e.preventDefault(); send("pause"); return; }
  if (e.altKey && /^[1-9]$/.test(e.key) && last) { const g = groupsOf(last)[+e.key - 1]; if (g) { e.preventDefault(); openGroup(g.id); return; } }
  if (e.key === "Escape" && panel && !e.target.closest("dialog") && !ui.capturing) {
    e.preventDefault();
    if (ui.selection.titleEdit) { ui.selection.titleEdit = null; render(true); $("#main")?.focus(); return; }   // Esc leaves the title editor first
    closePanel(); $(`#rail [data-panel]`)?.blur(); return;
  }
  if (last?.keys && !ui.capturing && !e.target.closest("input, select, textarea, dialog")) {
    const chord = chordOf(e), b = chord && bound(last.keys, chord);
    if (b && !(e.target.closest("button, a, [role=button]") && !picks(e.target) && (chord === "Enter" || chord === "Space"))) { e.preventDefault(); send("key", chord); return; }
  }
  if (e.target.closest("input, select, textarea, dialog") || e.ctrlKey || e.metaKey || e.altKey) return;
  const s = last; if (!s) return;
  const k = e.key;
  if (e.shiftKey && /^Digit[1-9]$/.test(e.code) && s.layouts?.[+e.code.slice(5) - 1]) { send("layout:" + s.layouts[+e.code.slice(5) - 1].id); return; }
  if (k === "?") { showHelp(); return; }
  if (s.keys) return; // the engine's key map is in charge; keys it doesn't bind do nothing
  if (k === "Enter" && (!e.target.closest("button, a, [role=button]") || picks(e.target))) send("take");
  else if (k === "c" || k === "C") send("cut");
  else if (/^[1-9]$/.test(k) && s.scenes.filter((x) => !x.hidden)[+k - 1]) send("set_preview", s.scenes.filter((x) => !x.hidden)[+k - 1].id);
  else if (k === " " && !e.target.closest("button")) { e.preventDefault(); send("cue_go"); }
  else if (k === "b" || k === "B") send("cue_back");
  else if (k === "S") send("standby_now");
  else if (k === "R" && e.shiftKey) send("record");
});
const showHelp = () => { const d = $("#help"); d.innerHTML = helpHtml() + `<form method="dialog" class="row end"><button class="btn quiet">Close</button></form>`; d.showModal(); };
const howTo = `<h2>How Studio works</h2><dl class="howto" data-testid="howto"><dt>On air and next</dt><dd>The big picture is on air: it is what viewers, the recording and the stream get. A red outline marks what is on air. A green outline marks the scene picked next; it is not on air yet.</dd>
  <dt>Take and Cut</dt><dd>Turn on Preview first to pick the next scene before it goes on air. Take brings it on air with the transition you chose. Cut does it at once, with no transition.</dd>
  <dt>Cues</dt><dd>A cue is one step of your show, such as "Welcome" or "Interview". It can change the scene, show a title or start a clip. Press Space, or Next cue in the Rundown, to run the next cue. Red marks the cue you are on, green the next one.</dd>
  <dt>Record and Go Live</dt><dd>Record saves the show to a file on this device. Go Live sends it to the destinations you set up. Use both to do both. Nothing leaves this device until you press one.</dd></dl>`;
const helpHtml = () => last?.keys ? howTo + `<h2>Shortcuts</h2><table>${last.keys.bindings.map((b) => `<tr><td><kbd>${esc(b.chord)}</kbd></td><td>${esc(what(b))}</td></tr>`).join("")}<tr><td><kbd>Alt+1–9</kbd></td><td>Open a panel</td></tr></table><p class="muted small">Change these in Setup.</p>` : howTo + `<h2>Shortcuts</h2><table>${[["Enter", "Take (the next scene goes on air)"], ["C", "Cut"], ["1–9", "Choose the next scene"], ["Space", "Next cue"], ["B", "Previous cue"], ["Shift+S", "Go to the standby card (you can undo it)"], ["Shift+1–9", "Switch to that layout"], ["Shift+R", "Start or stop recording"], ["Alt+1–9", "Switch section"]].map(([a, b]) => `<tr><td><kbd>${a}</kbd></td><td>${b}</td></tr>`).join("")}</table>`;

engine.subscribe(() => render());
document.addEventListener("focusout", (e) => { if (!e.relatedTarget || !$("#studio").contains(e.relatedTarget)) setTimeout(() => render(), 0); });
engine.start?.();
// The real program and preview pictures, asked for at the size they are shown (device pixels, at most
// 1920 wide). They are swapped in place, without redrawing the page.
const live = { last: {}, busy: {} };
function paintLive() {
  if (!engine.picture || document.hidden) return;
  for (const which of ["program", "preview"]) {
    const imgs = [...document.querySelectorAll(`img[data-live="${which}"]`)].filter((i) => i.parentElement.clientWidth > 0);
    if (!imgs.length) continue;
    const show = () => imgs.forEach((i) => { if (live.last[which] && i.getAttribute("src") !== live.last[which]) i.src = live.last[which]; });
    show();
    if (live.busy[which]) continue;
    live.busy[which] = true;
    const w = Math.min(1920, Math.ceil(Math.max(...imgs.map((i) => i.parentElement.clientWidth)) * (window.devicePixelRatio || 1)));
    engine.picture(which, w).then((uri) => { live.last[which] = uri; if (uri) document.querySelectorAll(`img[data-live="${which}"]`).forEach((i) => { i.src = uri; }); }, () => {}).finally(() => { live.busy[which] = false; });
  }
}
setInterval(paintLive, remote ? 400 : 100);
// The very first time, the person chooses: the sample project, or a blank studio. Nothing loads the samples by
// itself: `demo.auto` only gives a session that already has them (because they were chosen) its pictures back,
// or loads them for a capture or test that asked by name. ("ready" tells scripted captures the page is settled.)
const ready = () => { document.body.dataset.samples = "ready"; };
function firstRun() {
  const d = $("#firstrun"); if (!d || d.open) return;
  d.innerHTML = `<h2>Welcome to SnapEye Studio</h2><p>Start with a ready-made sample project to look around, or begin with a blank studio of your own. You can load the samples later or remove them at any time, and the Help button explains how Studio works.</p>
    <div class="row wrap"><button class="btn primary" data-testid="first-sample">Load the sample project</button><button class="btn" data-testid="first-blank">Start a blank studio</button></div>`;
  const done = (go) => { d.close(); Promise.resolve(go()).then(() => engine.press("project_first_run", { done: true })).then(ready, (e) => ctx.fail(e)); };
  d.querySelector("[data-testid=first-sample]").onclick = () => done(() => engine.demo?.load?.() ?? engine.demo?.auto());
  // a blank studio: the engine takes out the samples an earlier build put in by itself, by the same rules as a reopened session
  // (a sample the person renamed, bound to a real input or shows in a scene of their own stays), and notes they are not wanted
  d.querySelector("[data-testid=first-blank]").onclick = () => done(() => engine.press("project_first_run", { done: true, samples: false }));
  d.addEventListener("cancel", (e) => e.preventDefault());
  d.showModal();
}
if (!remote) {
  const start = () => { const p = engine.state()?.projects; if (p?.firstRun && !params.has("nofirstrun")) { firstRun(); return true; } return false; };
  // the samples that are in (chosen before, or named by a capture) get their pictures first; the welcome is for a studio without them
  const go = () => { Promise.resolve(engine.demo?.auto?.()).then((loaded) => { if (loaded === true || !start()) ready(); }, (e) => { ctx.fail(e); start(); }); };
  if (engine.state()) go(); else { const off = engine.subscribe(() => { if (!engine.state()) return; off(); go(); }); }
}
engine.demo?.marks?.().then((on) => document.body.classList.toggle("no-sample-marks", !on), () => {});
// Tests drive time and read state through this (manual clock only).
window.studioTest = { engine, editing: () => ui.selection.titleEdit ?? null, panel: () => panel, advance: (ms) => { for (let t = 0; t < ms; t += 100) engine.tick(Math.min(100, ms - t)); }, tab: () => tab, render: () => render(true) };
if (engine.state()) render(true); else { const off = engine.subscribe(() => { off(); render(true); }); }
// If the engine never answers, say so in the window instead of leaving it blank.
setTimeout(() => {
  if (engine.state()) return;
  const why = engine.lastError?.() || "it gave no answer";
  $("#stage").innerHTML = `<div class="card" role="alert" data-testid="engine-error" style="max-width:640px;margin:48px auto"><h2>Studio's engine isn't answering</h2><p>${esc(why)}</p><p class="muted small">Close this window and open Studio again. If it keeps happening, the app's log (SnapEye's log file) says why.</p><button class="btn primary" data-reload>Try again</button></div>`;
  $("#stage").querySelector("[data-reload]").addEventListener("click", () => location.reload());
}, 8000);
