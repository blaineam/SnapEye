import { keysCard, mountKeys } from "./keys.js";
import { TRANSITIONS, CLEANUP_FEATURES } from "./fake-engine.js";
import { esc, user, colorOf, srcName, sceneName, fmtTime, fmtSec, fmtBytes, sel, monitor, lyr, lowerThird, originLine, icon, switchRow, wordOf, openMenu, chooseFile, canChoose } from "./ui-lib.js";

const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const pct = (n) => Math.round(n * 100);
const ic = (d) => `<svg class="ic" viewBox="0 0 24 24" aria-hidden="true">${d}</svg>`;

/** Wire inputs that carry data-change="<press id>" (value) or data-change + data-id (object arg). */
function wire(main, ctx, handlers = {}) {
  main.querySelectorAll("[data-change]").forEach((el) => el.addEventListener("change", () => {
    const v = el.type === "checkbox" ? el.checked : el.type === "range" || el.type === "number" ? +el.value : el.value;
    const f = handlers[el.dataset.change];
    ctx.send(el.dataset.change, f ? f(v, el) : v);
  }));
  main.querySelectorAll("input[type=range][data-live-label]").forEach((el) => el.addEventListener("input", () => {
    const o = main.querySelector(el.dataset.liveLabel); if (o) o.textContent = el.dataset.fmt === "db" ? `${(+el.value).toFixed(1)} dB` : el.value;
  }));
}

import { presentationView, slidesView } from "./presentation.js";
import { followView } from "./follow.js";
import { phoneCard, mountPhone } from "./phone.js";
import { mediaView, clipOfScene } from "./media.js";
import { brandCard, mountBrand } from "./bug.js";
import { streamCard, mountStream, liveStats } from "./stream.js";
import { layoutsView } from "./layouts.js";
import { supportCard, mountSupport, fundingAllowed, pickLanguage } from "./support.js";
import { titlesView } from "./titles.js";
import { projectsView } from "./projects.js";
import { planView, lockMark } from "./plan.js";
import { libraryView } from "./library.js";
import { pictureView } from "./picture.js";
export const views = {};
views.presentation = presentationView;
views.slides = slidesView;
views.follow = followView;
views.media = mediaView;
views.brand = { render: (s, ctx) => brandCard(s, ctx) || `<div class="card"><div class="empty">This engine has no brand mark.</div></div>`, mount: (m, s, c) => mountBrand(m, s, c) };
views.layouts = layoutsView;

/* ------------------------------------------------------------------ setup */
const LAYOUTS = [["single", "One camera", "A single full-screen camera per scene"], ["pip", "Camera plus slides", "Slides keyed over the wide camera, black made clear"], ["multi", "Every camera + standby", "One scene per camera, a wide camera and a standby card"]];
views.setup = {
  render(s) {
    const w = s.wizard; const picked = new Set(w.picked.length ? w.picked : []);
    return `<div class="grid" style="max-width:900px;margin:auto"><div class="card" data-testid="wizard">
      <h2>Set up in minutes ${w.done ? `<span class="pill ok"><i></i>Ready</span>` : ""}</h2>
      <div class="steps"><span class="pill ${picked.size ? "ok" : "info"}"><i></i>1 · Pick sources</span><span class="pill ${w.layout && picked.size ? "ok" : ""}"><i></i>2 · Pick a layout</span><span class="pill ${w.done ? "ok" : ""}"><i></i>3 · Press record</span></div>
      <h3>1. What is plugged in?</h3><p class="muted small">Cameras, capture cards and screens found on this computer. Tick the ones to use.</p>
      <div class="picks" role="group" aria-label="Sources">${s.sources.map((x) => `<label class="pick"><input type="checkbox" data-pick="${x.id}" ${picked.has(x.id) ? "checked" : ""}><span><b data-no-i18n>${esc(x.name)}</b><br><span class="muted small">${esc(x.kind)}</span></span></label>`).join("")}</div>
      <h3>2. Pick a layout</h3>
      <div class="layouts">${LAYOUTS.map(([k, t, d]) => `<button class="layout" data-act="wizard_layout" data-arg="${k}" aria-pressed="${w.layout === k}"><b>${t}</b><span class="muted small">${d}</span></button>`).join("")}</div>
      <h3>3. Go</h3>
      <div class="row"><button class="btn primary big" data-act="wizard_done" ${picked.size ? "" : "disabled"} data-testid="wizard-finish">Finish setup</button>
      ${w.done ? `<button class="btn big" data-act="tab" data-arg="switcher">Back to the picture</button>` : ""}</div>
      <label class="row" data-testid="pres-opt"><input type="checkbox" data-presenable ${s.presentation?.enabled ? "checked" : ""} ${s.presentation?.available ? "" : "disabled"}> <b>Also run slides, songs and screens</b> <span class="muted small">${s.presentation?.available ? "for an event or a talk; adds a Presentation tab. Leave it off if you only want cameras" : "not in this engine yet"}</span></label>
      <label class="row" data-login hidden><input type="checkbox" data-studiologin> <b>Open Studio when I sign in to this computer</b> <span class="muted small">for a broadcast computer that runs the show</span></label>
      <p class="muted small">Nothing else to configure first: scenes, a standby card and the local backup are made for you. Change anything later in Scenes.</p>
    </div>${keysCard(s)}</div>`;
  },
  mount(main, s, ctx) {
    mountKeys(main, s, ctx);
    main.querySelector("[data-presenable]")?.addEventListener("change", (e) => ctx.send("pres_enable", e.target.checked));
    const lg = ctx.engine.login, box = main.querySelector("[data-studiologin]");
    if (lg && box) Promise.resolve(lg.get()).then((v) => { if (v === null || v === undefined) return; box.checked = !!v; main.querySelector("[data-login]").hidden = false; }).catch(() => {});
    box?.addEventListener("change", () => Promise.resolve(lg.set(box.checked)).catch((e) => { box.checked = !box.checked; ctx.ui.error = e?.message || String(e); ctx.send("dismiss_notice", 0); }));
    main.querySelectorAll("[data-pick]").forEach((el) => el.addEventListener("change", () => ctx.send("wizard_pick", [...main.querySelectorAll("[data-pick]:checked")].map((x) => x.dataset.pick))));
  },
};

/* ---------------------------------------------------------------- support */
views.support = {
  render(s, ctx) {
    ctx.ui.funding ??= null;
    if (ctx.ui.funding === null) { ctx.ui.funding = true; fundingAllowed().then((f) => { if (f !== ctx.ui.funding) { ctx.ui.funding = f; ctx.rerender(); } }); }
    return `<div class="grid" style="max-width:640px;margin:auto">${supportCard({ lang: pickLanguage(new URLSearchParams(location.search).get("lang") || navigator.language), funding: ctx.ui.funding })}</div>`;
  },
  mount(main, s, ctx) { mountSupport(main, ctx); },
};

/* --------------------------------------------------------------- switcher */
views.switcher = {
  render(s, ctx) {
    const cue = s.cues[s.cueIndex], next = s.cues[s.cueIndex + 1];
    const e = s.log.at(-1), first = !!ctx?.ui?.previewMode, k = s.transition.kind;
    // Take and Cut only make sense while a next scene is being picked: without Preview first a tile goes straight to air.
    const take = first ? `<div class="floatctl glass" role="group" aria-label="Switching"><button class="btn primary" data-act="take" data-testid="take" title="Put the next scene on air with the transition">Take <kbd>Enter</kbd></button><button class="btn" data-act="cut" data-testid="cut" title="Put the next scene on air instantly">Cut <kbd>C</kbd></button>
        <div class="takewith" data-testid="take-with"><span class="muted small">Take with</span><div class="seg" role="radiogroup" aria-label="Take with">${TRANSITIONS.filter(([id]) => id !== "cut").map(([id, l]) => `<button role="radio" aria-checked="${k === id}" data-act="set_transition" data-arg="${id}">${l}</button>`).join("")}</div>
        ${k === "cut" ? "" : `<label class="row small"><input type="number" min="0" max="5" step="0.1" value="${Math.round(s.transition.ms / 100) / 10}" data-change="set_duration" style="width:72px" aria-label="Transition length in seconds" data-testid="take-length"> s</label>`}</div></div>` : "";
    const chip = s.cues.length ? `<button class="btn nextchip" data-act="cue_go" data-testid="cue-go" title="Run the next cue (Space)" ${next ? "" : "disabled"}>${icon("play")}${next ? `<span>Next cue: ${user(next.name)}</span>` : `<span>End of the rundown</span>`} <kbd>Space</kbd><span class="sr-only" data-testid="cue-card">Now: ${cue ? user(cue.name) : "not started"}</span></button>` : "";
    return `<div class="livestage ${take || chip ? "docked" : ""}"><div class="picbox">
      <div class="mon-wrap pgmwrap"><div class="mon-head pgm"><span>On air</span><span class="muted small" data-no-i18n>${esc(sceneName(s, s.program))}</span></div>${monitor(s, s.program, "pgm")}${e ? originLine(s) : ""}</div>
      <div class="mon-wrap pvwwrap"><div class="mon-head pvw"><span>Next</span><span class="muted small" data-no-i18n>${esc(sceneName(s, s.preview))}</span></div>${monitor(s, s.preview, "pvw")}</div>
      <div class="dock" data-testid="studio-dock">${take}${chip}</div>
      <div class="sourcestrip scenes" role="group" aria-label="Scenes" data-testid="studio-strip">${s.scenes.filter((sc) => !sc.hidden).map((sc, i) => `<span class="scenewrap"><button class="scene ${sc.id === s.program ? "on-pgm" : ""}" aria-pressed="${sc.id === s.preview}" data-act="set_preview" data-arg="${sc.id}" data-scene-id="${sc.id}" data-testid="studio-strip-${sc.id}" aria-label="${esc(sc.name)}${sc.id === s.program ? ", on air" : sc.id === s.preview ? ", next" : ""}">${ctx?.engine.thumb?.(sc.id) ? `<img class="thumb" data-thumb="${esc(sc.id)}" src="${ctx.engine.thumb(sc.id)}" alt="">` : monitor(s, sc.id, "", false)}${clipTile(s, sc)}<span class="nm" data-no-i18n>${esc(sc.name)}</span><kbd>${i + 1}</kbd>${isSample(sc.id) ? `<span class="sample" data-testid="sample-badge">Sample</span>` : ""}</button>${ctx?.remote ? "" : `<button class="btn quiet icon scenemore" data-act="scene_menu" data-arg="${esc(sc.id)}" data-testid="studio-strip-more-${esc(sc.id)}" aria-label="Scene options" aria-haspopup="menu">${icon("more")}</button>`}</span>`).join("")}</div>
    </div></div>`;
  },
  mount(main, s, ctx) { wire(main, ctx, { set_duration: (v) => Math.round(clamp(v, 0, 5) * 1000) }); },
};
function autoStrip(s) {
  const d = s.director, sb = s.standby;
  return `<div class="stack small">
    <div class="row between"><span>Auto-director: <b data-testid="auto-state">${d.on ? "on" : "off"}</b>${d.on ? ` · ${esc(d.lastReason)}` : ""}</span></div>
    <div class="row between"><span>Standby phrases: <b>${sb.enabled ? "listening" : "off"}</b></span><button class="btn small" data-act="standby_now" data-testid="standby-now">${sb.active ? "Standby is on" : "Go to standby"}</button>${sb.active ? `<button class="btn small" data-act="standby_resume">Resume</button>` : ""}</div>
    <div class="row between"><span>Titles on air: <b${s.titlesOn.length ? " data-no-i18n" : ""}>${s.titlesOn.length ? esc(s.titlesOn[0].values.name ?? s.titlesOn[0].values.text) : "none"}</b></span>${s.titlesOn.length ? `<button class="btn small" data-act="title_hide">Hide</button>` : ""}</div></div>`;
}

/* ----------------------------------------------------------------- scenes */
const hex = (c) => "#" + c.map((v) => v.toString(16).padStart(2, "0")).join("");
const SLIDERS = [["similarity", "Tolerance", 0, 0.6, 0.01], ["smoothness", "Softness", 0, 0.6, 0.01], ["despill", "Despill (remove green spill)", 0, 1, 0.05], ["erode", "Edge erode (px)", 0, 6, 0.5], ["feather", "Edge feather (px)", 0, 6, 0.5], ["lightWrap", "Light wrap", 0, 1, 0.05], ["wrapRadius", "Wrap radius (px)", 1, 6, 0.5]];
function chromaPanel(s, L, si) {
  const c = L.chroma, k = s.keyers, mode = si.ckmode || null, view = si.ckview || "result";
  const head = `<h3 style="margin:10px 0 0;font-size:15px">Background removal <span class="pill ${c?.on ? "ok" : ""}" data-testid="key-state"><i></i>${c?.on ? "Keying" : "Off"}</span></h3>`;
  const toggle = `<label class="row"><input type="checkbox" data-ckon ${c?.on ? "checked" : ""}> <b>Remove a screen colour</b> <span class="muted small">green or blue screens</span></label>`;
  if (!c?.on) return head + toggle;
  const keyerBtn = (id, label) => `<button role="radio" aria-checked="${c.keyer === id}" data-ckkeyer="${id}" ${k[id].available ? "" : 'class="unavail"'} title="${esc(k[id].why || "")}">${label}${k[id].available ? "" : " (unavailable)"}</button>`;
  return head + toggle + `<div class="stack" data-testid="chroma">
    <div class="seg" role="radiogroup" aria-label="Keyer">${keyerBtn("builtin", "Built-in")}${keyerBtn("neural", "Neural")}${keyerBtn("external", "Your own")}</div>
    ${c.keyer === "external" || !k.external.available ? `<label class="f">Your keyer's program (never bundled) <span class="row"><input type="text" data-ckext value="${esc(k.external.command)}" placeholder="C:\\Tools\\mykeyer.exe"><button class="btn small" data-ckextset>Use</button></span></label>` : ""}
    <div class="row"><span class="swatch" style="background:${hex(c.color)};width:26px;height:26px;border-radius:8px" data-testid="key-swatch"></span><code data-testid="key-hex">${hex(c.color)}</code>
      <button class="btn small" data-ckmode="pick" aria-pressed="${mode === "pick"}" data-testid="eyedropper">Pick from the picture</button>
      <button class="btn small" data-ckpreset="green">Green</button><button class="btn small" data-ckpreset="blue">Blue</button></div>
    ${mode === "pick" ? `<p class="muted small" style="margin:0">Click the screen colour on the canvas.</p>` : ""}
    ${SLIDERS.map(([id, label, a, b, st]) => `<label class="f">${label} <span data-testid="ck-${id}-val">${c[id]}</span><input type="range" min="${a}" max="${b}" step="${st}" value="${c[id]}" data-ck="${id}" aria-label="${label}"></label>`).join("")}
    <div class="row"><button class="btn small" data-ckmode="garbage" aria-pressed="${mode === "garbage"}" data-testid="draw-garbage">Draw garbage matte</button><button class="btn small" data-ckmode="holdout" aria-pressed="${mode === "holdout"}" data-testid="draw-holdout">Draw holdout</button><button class="btn small quiet" data-ckresetmatte>Reset mattes</button></div>
    ${mode === "garbage" || mode === "holdout" ? `<p class="muted small" style="margin:0">Drag a box on the canvas. ${mode === "garbage" ? "Everything outside it is removed." : "Everything inside it is kept whole."}</p>` : ""}
    <div><div class="muted small">View</div><div class="seg" role="radiogroup" aria-label="Key view">${[["result", "Result"], ["before", "Before"], ["matte", "Matte only"], ["split", "Before | After"]].map(([v, l]) => `<button role="radio" aria-checked="${view === v}" data-ckview="${v}">${l}</button>`).join("")}</div></div></div>`;
}

/* The ids the sample pack gives (design/demo-studio; the engine's studio-core samples.rs holds the same list). Not every id that
   starts "demo-" is a sample: a person's own clip demo-reel.mp4 or title "Demo night" gets one too. */
const SAMPLE_IDS = new Set(["demo-wide", "demo-host", "demo-guest", "demo-desk", "demo-lower-third", "demo-name-strap", "demo-logo-bug",
  "demo-title-card", "demo-slide", "demo-clip", "demo-mic-host", "demo-mic-guest", "demo-music", "demo-clip-sound", "demo-single",
  "demo-wide-s", "demo-two-up", "demo-pip", "demo-screen", "demo-clip-s", "demo-title", "c-demo-clip"]);
export const isSample = (id) => SAMPLE_IDS.has(id) || /^demo-cue-[1-7]$/.test(id);

/* Scenes the engine keeps out of the strip until they are used (Paused, Audio only), and the holding card's settings. */
function moreScenes(s) {
  const hidden = s.scenes.filter((x) => x.hidden); if (!hidden.length) return "";
  return `<div class="card" data-testid="more-scenes"><h2>More scenes <span class="muted small">kept out of the strip until you use them</span></h2><div class="stack">${hidden.map((x) => `<div class="row between"><span data-no-i18n>${esc(x.name)}</span><button class="btn small" data-act="set_preview" data-arg="${esc(x.id)}" aria-label="Put ${esc(x.name)} in preview">Preview</button></div>`).join("")}</div></div>`;
}
// The engine keeps the countdown as a moment on its own clock and does not say what that clock reads, so
// the page remembers the seconds it sent for that moment and shows them again. A countdown this page
// did not set shows as set, and Save leaves it alone unless the field was changed.
const pcKept = () => { try { return JSON.parse(localStorage.getItem("studio.pauseCount") || "null"); } catch { return null; } };
const pcKeep = (v) => { try { v ? localStorage.setItem("studio.pauseCount", JSON.stringify(v)) : localStorage.removeItem("studio.pauseCount"); } catch { /* nothing to remember with */ } };
let pcWait = null;   // seconds just sent, until the engine's state shows the moment they became
function pauseCardEditor(s) {
  const p = s.pauseCard; if (!p) return "";
  if (pcWait != null && p.countdown_to_us != null) { pcKeep({ to: p.countdown_to_us, secs: pcWait }); pcWait = null; }
  const kept = pcKept(), secs = p.countdown_to_us == null ? "" : kept?.to === p.countdown_to_us ? String(kept.secs) : "";
  return `<div class="card" data-testid="pause-card-editor"><h2>Pause card <span class="muted small">shown when you pause: <kbd>Ctrl</kbd>+<kbd>H</kbd></span></h2><div class="stack">
    <label class="f">Message <input type="text" data-pc="message" value="${esc(p.message ?? "")}" placeholder="We'll be right back"></label>
    <label class="f">Logo (picture file) <span class="row"><input type="text" data-pc="logo" value="${esc(p.logo ?? "")}" placeholder="C:\\Brand\\logo.png" style="flex:1 1 10rem;width:auto">${canChoose() ? `<button class="btn small" data-pc-choose data-testid="pause-card-choose">Choose…</button>` : ""}<button class="btn small quiet" data-pc-nologo ${p.logo ? "" : "disabled"}>Remove</button></span></label>
    <label class="f">Countdown (seconds, empty for none) <input type="number" min="0" max="3600" step="5" data-pc="countdown_s" data-shown="${secs}" value="${secs}" ${p.countdown_to_us != null && secs === "" ? 'placeholder="A countdown is set"' : ""} style="width:160px" data-testid="pause-card-countdown"></label>
    <div class="row"><button class="btn small" data-pc-save data-testid="pause-card-save">Save</button>${p.countdown_to_us != null ? `<button class="btn small quiet" data-pc-nocount data-testid="pause-card-nocount">Remove the countdown</button>` : ""}</div></div></div>`;
}
function wirePauseCard(main, ctx) {
  const q = (k) => main.querySelector(`[data-pc="${k}"]`);
  main.querySelector("[data-pc-save]")?.addEventListener("click", () => {
    const g = (k) => q(k).value.trim();
    const n = g("countdown_s"), arg = { message: g("message"), logo: g("logo") || null };
    // only a countdown the person changed is sent: an untouched field must not clear the one that is set
    if (n !== q("countdown_s").dataset.shown) { arg.countdown_s = n === "" ? null : +n; pcWait = n === "" ? null : +n; if (n === "") pcKeep(null); }
    ctx.send("pause_card_set", arg);
  });
  main.querySelector("[data-pc-choose]")?.addEventListener("click", async () => { try { const [f] = (await chooseFile("image")) ?? []; if (f) q("logo").value = f; } catch (e) { ctx.fail(e); } });
  main.querySelector("[data-pc-nologo]")?.addEventListener("click", () => ctx.send("pause_card_set", { logo: null }));
  main.querySelector("[data-pc-nocount]")?.addEventListener("click", () => { pcKeep(null); pcWait = null; ctx.send("pause_card_set", { countdown_s: null }); });
}

views.scenes = {
  render(s, ctx) {
    const sc = s.scenes.find((x) => x.id === ctx.ui.selection.scene) ?? s.scenes[0]; ctx.ui.selection.scene = sc.id;
    const li = clamp(ctx.ui.selection.layer ?? 0, 0, Math.max(0, sc.layers.length - 1)); ctx.ui.selection.layer = li;
    const L = sc.layers[li];
    return `<div class="grid split">
      <div class="card"><h2><label class="row small" data-testid="scene-editing">Editing scene ${sel("Editing scene", s.scenes.map((x) => [x.id, x.name, 1]), sc.id, 'data-scenepick style="width:auto"')}</label><span class="row"><button class="btn small" data-act="scene_add">New scene</button></span></h2>
        <div class="canvas" id="canvas" data-testid="canvas">${sc.layers.map((l, i) => lyr(s, l, `data-i="${i}" tabindex="0" role="button" aria-label="${esc(srcName(s, l.source))}, layer ${i + 1}. Arrow keys move, Alt plus arrows resize" ${i === li ? 'data-sel="1"' : ""}`).replace('class="lyr', `class="lyr ${i === li ? "sel" : ""}`)).join("")}${L && L.visible ? "" : ""}</div>
        <p class="muted small">Drag a layer to move it, drag the corner to resize. With the keyboard: arrows move, <kbd>Alt</kbd>+arrows resize, <kbd>Shift</kbd> for bigger steps.</p></div>
      <div class="card"><h2>Layers</h2><div class="stack">
        ${sc.layers.map((l, i) => `<div class="layerrow" role="option" aria-selected="${i === li}" data-layer="${i}"><span class="swatch" style="background:${colorOf(l.source)}"></span><span class="grow">${user(srcName(s, l.source))}${l.luma || l.chroma?.on ? " · keyed" : ""}</span>
          <button class="btn quiet icon" data-up="${i}" aria-label="Move up" title="Move up" ${i === 0 ? "disabled" : ""}>${icon("up")}</button><button class="btn quiet icon" data-down="${i}" aria-label="Move down" title="Move down" ${i === sc.layers.length - 1 ? "disabled" : ""}>${icon("down")}</button>
          <button class="btn quiet icon" data-vis="${i}" aria-pressed="${!!l.visible}" aria-label="Show / Hide" title="Show / Hide">${icon(l.visible ? "eye" : "eyeoff")}</button></div>`).join("") || `<div class="empty">No layers yet. Add a source below.</div>`}
        <div class="row"><button class="btn small" data-addlayer data-testid="scene-add-source" aria-haspopup="menu">${icon("plus")}Add a source to this scene</button></div></div>
        ${L ? `<h2 style="margin-top:14px">Selected layer</h2><div class="stack">
          <div class="nums">${["x", "y", "w", "h"].map((k) => `<label class="f">${k.toUpperCase()} %<input type="number" step="1" data-rect="${k}" value="${pct(L.rect[k])}"></label>`).join("")}</div>
          <label class="f">Opacity <input type="range" min="0" max="100" value="${pct(L.opacity)}" data-opacity aria-label="Opacity"></label>
          <label class="row"><input type="checkbox" data-luma ${L.luma ? "checked" : ""}> <b>Luma key</b> <span class="muted small">black becomes see-through (slides with a black background)</span></label>
          ${L.luma ? `<label class="f">Threshold <span data-testid="luma-th">${pct(L.luma.threshold)}%</span><input type="range" min="0" max="100" value="${pct(L.luma.threshold)}" data-lk="threshold" aria-label="Luma key threshold"></label>
          <label class="f">Softness <span>${pct(L.luma.softness)}%</span><input type="range" min="0" max="100" value="${pct(L.luma.softness)}" data-lk="softness" aria-label="Luma key softness"></label>
          <label class="row"><input type="checkbox" data-lk="invert" ${L.luma.invert ? "checked" : ""}> Invert (keep the dark parts)</label>` : ""}
          ${chromaPanel(s, L, ctx.ui.selection)}
          <div><button class="btn small destructive" data-removelayer data-testid="layer-remove">Remove layer</button></div></div>` : ""}</div></div>${moreScenes(s)}${pauseCardEditor(s)}`;
  },
  mount(main, s, ctx) {
    wirePauseCard(main, ctx);
    const sc = s.scenes.find((x) => x.id === ctx.ui.selection.scene); const si = ctx.ui.selection;
    const rectEl = (el) => { const st = el.style; return { x: parseFloat(st.left) / 100, y: parseFloat(st.top) / 100, w: parseFloat(st.width) / 100, h: parseFloat(st.height) / 100 }; };
    main.querySelector("[data-scenepick]").addEventListener("change", (e) => { si.scene = e.target.value; si.layer = 0; ctx.rerender(); });
    main.querySelectorAll("[data-layer]").forEach((el) => el.addEventListener("click", (e) => { if (e.target.closest("button, input")) return; si.layer = +el.dataset.layer; ctx.rerender(); }));
    main.querySelectorAll("[data-vis]").forEach((el) => el.addEventListener("click", (e) => { e.stopPropagation(); ctx.send("layer_set", { scene: sc.id, index: +el.dataset.vis, visible: !sc.layers[+el.dataset.vis].visible }); }));
    main.querySelectorAll("[data-up]").forEach((el) => el.addEventListener("click", (e) => { e.stopPropagation(); si.layer = Math.max(0, +el.dataset.up - 1); ctx.send("layer_order", { scene: sc.id, index: +el.dataset.up, by: -1 }); }));
    main.querySelectorAll("[data-down]").forEach((el) => el.addEventListener("click", (e) => { e.stopPropagation(); si.layer = +el.dataset.down + 1; ctx.send("layer_order", { scene: sc.id, index: +el.dataset.down, by: 1 }); }));
    main.querySelector("[data-addlayer]")?.addEventListener("click", (e) => openMenu(e.currentTarget, s.sources.map((x) => ({ id: x.id, label: x.name, user: true, run: () => { si.layer = sc.layers.length; ctx.send("layer_add", { scene: sc.id, source: x.id }); } })), "Add a source to this scene"));
    main.querySelector("[data-removelayer]")?.addEventListener("click", async () => { const l = sc.layers[si.layer]; if (!l || !(await ctx.ask("Remove this layer?", srcName(s, l.source), "", "Remove layer"))) return; ctx.send("layer_remove", { scene: sc.id, index: si.layer }); si.layer = 0; });
    main.querySelectorAll("[data-rect]").forEach((el) => el.addEventListener("change", () => { const r = { ...sc.layers[si.layer].rect }; r[el.dataset.rect] = +el.value / 100; ctx.send("layer_set", { scene: sc.id, index: si.layer, rect: r }); }));
    main.querySelector("[data-opacity]")?.addEventListener("change", (e) => ctx.send("layer_set", { scene: sc.id, index: si.layer, opacity: +e.target.value / 100 }));
    const lk = () => { const l = { ...sc.layers[si.layer].luma }; main.querySelectorAll("[data-lk]").forEach((e) => (l[e.dataset.lk] = e.type === "checkbox" ? e.checked : +e.value / 100)); return l; };
    main.querySelector("[data-luma]")?.addEventListener("change", (e) => ctx.send("layer_set", { scene: sc.id, index: si.layer, luma: e.target.checked ? { threshold: 0.12, softness: 0.05, invert: false } : null }));
    main.querySelectorAll("[data-lk]").forEach((e) => e.addEventListener("change", () => ctx.send("layer_set", { scene: sc.id, index: si.layer, luma: lk() })));
    const L0 = sc.layers[si.layer];
    const key = (patch) => ctx.send("chroma_set", { scene: sc.id, index: si.layer, patch });
    main.querySelector("[data-ckon]")?.addEventListener("change", (e) => ctx.send("chroma_on", { scene: sc.id, index: si.layer, on: e.target.checked }));
    main.querySelectorAll("[data-ck]").forEach((e) => e.addEventListener("change", () => key({ [e.dataset.ck]: +e.value })));
    main.querySelectorAll("[data-ck]").forEach((e) => e.addEventListener("input", () => { const o = main.querySelector(`[data-testid="ck-${e.dataset.ck}-val"]`); if (o) o.textContent = e.value; }));
    main.querySelectorAll("[data-ckkeyer]").forEach((e) => e.addEventListener("click", () => ctx.send("chroma_keyer", { scene: sc.id, index: si.layer, keyer: e.dataset.ckkeyer })));
    main.querySelectorAll("[data-ckpreset]").forEach((e) => e.addEventListener("click", () => ctx.send("chroma_preset", { scene: sc.id, index: si.layer, preset: e.dataset.ckpreset })));
    main.querySelectorAll("[data-ckview]").forEach((e) => e.addEventListener("click", () => { si.ckview = e.dataset.ckview; ctx.rerender(); }));
    main.querySelectorAll("[data-ckmode]").forEach((e) => e.addEventListener("click", () => { si.ckmode = si.ckmode === e.dataset.ckmode ? null : e.dataset.ckmode; ctx.rerender(); }));
    main.querySelector("[data-ckresetmatte]")?.addEventListener("click", () => key({ garbage: [0, 0, 1, 1], holdout: [-1, -1, -1, -1] }));
    main.querySelector("[data-ckextset]")?.addEventListener("click", () => ctx.send("chroma_external", main.querySelector("[data-ckext]").value));
    if (L0?.chroma?.on) paintChroma(main.querySelector(`.lyr[data-i="${si.layer}"]`), L0, si.ckview || "result");
    const cvEl = main.querySelector("#canvas");
    if (L0?.chroma?.on && (si.ckmode === "pick" || si.ckmode === "garbage" || si.ckmode === "holdout")) {
      cvEl.classList.add("drawing");
      cvEl.addEventListener("pointerdown", (e) => {
        e.preventDefault(); e.stopPropagation();
        const lel = cvEl.querySelector(`.lyr[data-i="${si.layer}"]`), bx = lel.getBoundingClientRect();
        const f = (m) => [clamp((m.clientX - bx.left) / bx.width, 0, 1), clamp((m.clientY - bx.top) / bx.height, 0, 1)];
        const [x0, y0] = f(e);
        if (si.ckmode === "pick") { si.ckmode = null; ctx.send("chroma_pick", { scene: sc.id, index: si.layer, x: x0, y: y0 }); return; }
        const kind = si.ckmode; ctx.ui.dragging = true; cvEl.setPointerCapture(e.pointerId);
        const box = document.createElement("div"); box.className = "matte-draw"; lel.append(box);
        const move = (m) => { const [x1, y1] = f(m); Object.assign(box.style, { left: Math.min(x0, x1) * 100 + "%", top: Math.min(y0, y1) * 100 + "%", width: Math.abs(x1 - x0) * 100 + "%", height: Math.abs(y1 - y0) * 100 + "%" }); box._r = [Math.min(x0, x1), Math.min(y0, y1), Math.max(x0, x1), Math.max(y0, y1)]; };
        const up = () => { cvEl.removeEventListener("pointermove", move); cvEl.removeEventListener("pointerup", up); ctx.ui.dragging = false; si.ckmode = null; const r = box._r; box.remove(); if (r && r[2] - r[0] > 0.02 && r[3] - r[1] > 0.02) key({ [kind]: r }); else ctx.rerender(); };
        cvEl.addEventListener("pointermove", move); cvEl.addEventListener("pointerup", up);
      }, true);
    }
    // drag and resize on the canvas
    const cv = main.querySelector("#canvas");
    cv.querySelectorAll(".lyr").forEach((el) => {
      const i = +el.dataset.i;
      if (i === si.layer) { const h = document.createElement("span"); h.className = "hnd"; h.dataset.handle = "1"; el.append(h); }
      el.addEventListener("pointerdown", (e) => {
        e.preventDefault(); si.layer = i; const handle = e.target.dataset.handle;
        const box = cv.getBoundingClientRect(); const start = rectEl(el); let cur = start; ctx.ui.dragging = true; el.setPointerCapture(e.pointerId);
        main.querySelectorAll(".lyr").forEach((x) => x.classList.toggle("sel", x === el));
        const move = (m) => {
          const dx = (m.clientX - e.clientX) / box.width, dy = (m.clientY - e.clientY) / box.height;
          cur = handle ? { ...start, w: clamp(start.w + dx, 0.05, 2), h: clamp(start.h + dy, 0.05, 2) } : { ...start, x: clamp(start.x + dx, -0.5, 1.5), y: clamp(start.y + dy, -0.5, 1.5) };
          Object.assign(el.style, { left: cur.x * 100 + "%", top: cur.y * 100 + "%", width: cur.w * 100 + "%", height: cur.h * 100 + "%" });
        };
        const up = () => { el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); el.removeEventListener("pointercancel", up); ctx.ui.dragging = false; ctx.send("layer_set", { scene: sc.id, index: i, rect: cur }).then(() => ctx.rerender()); };
        el.addEventListener("pointermove", move); el.addEventListener("pointerup", up); el.addEventListener("pointercancel", up);
      });
      el.addEventListener("keydown", (e) => {
        const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!d) return;
        e.preventDefault(); const st = (e.shiftKey ? 0.05 : 0.01); const r = { ...sc.layers[i].rect };
        if (e.altKey) { r.w += d[0] * st; r.h += d[1] * st; } else { r.x += d[0] * st; r.y += d[1] * st; }
        si.layer = i; ctx.send("layer_set", { scene: sc.id, index: i, rect: r }).then(() => main.querySelector(`.lyr[data-i="${i}"]`)?.focus());
      });
    });
  },
};

/** Show what the key does to the selected layer: the removed area, the mattes, and the chosen view. */
function paintChroma(el, L, view) {
  if (!el) return;
  const c = L.chroma, add = (cls, r, extra = "") => { const d = document.createElement("div"); d.className = cls; Object.assign(d.style, { left: r[0] * 100 + "%", top: r[1] * 100 + "%", width: (r[2] - r[0]) * 100 + "%", height: (r[3] - r[1]) * 100 + "%" }); if (extra) d.dataset.k = extra; el.append(d); return d; };
  el.dataset.view = view;
  if (view === "before") { el.classList.remove("keyed"); return; }
  const hasHold = c.holdout[0] >= 0;
  if (view === "matte") {
    el.style.backgroundImage = "none"; el.style.backgroundColor = "#000"; el.style.mixBlendMode = "normal"; el.style.opacity = 1; el.textContent = "";
    add("matte-white", c.garbage, "garbage-keep"); if (hasHold) add("matte-white", c.holdout, "holdout");
    return;
  }
  if (view === "split") { const h = add("split-before", [0, 0, 0.5, 1], "before"); h.style.background = colorOf(L.source); }
  const g = c.garbage; if (g[0] > 0 || g[1] > 0 || g[2] < 1 || g[3] < 1) add("garbage-box", g, "garbage");
  if (hasHold) add("holdout-box", c.holdout, "holdout");
}

views.designer = titlesView;
views.projects = projectsView;
views.plan = planView;
views.library = libraryView;
views.picture = pictureView;

/* ---------------------------------------------------------------- rundown */
// A clip's scene shows how far the clip has played.
function clipTile(s, sc) {
  const c = clipOfScene(s, sc.id); if (!c) return "";
  const pct = c.durationMs ? Math.round((c.positionMs / c.durationMs) * 100) : 0;
  return `<span class="cliptile" data-testid="tile-clip-${esc(sc.id)}" role="progressbar" aria-label="${esc(c.name)} ${c.state === "playing" ? "playing" : c.state === "paused" ? "paused" : c.state === "ended" ? "finished" : "ready"}" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100"><b>${c.state === "playing" ? "▶" : c.state === "paused" ? "❚❚" : c.state === "ended" ? "■" : "▷"}</b><i style="width:${pct}%"></i></span>`;
}

const CUE_MEDIA = [["", "No change"], ["play", "Play"], ["pause", "Pause"], ["stop", "Stop"], ["restart", "Restart"]];
views.rundown = {
  render(s, ctx) {
    const edit = !!ctx.ui.selection.rdEdit && !ctx.remote;
    const more = (c, i) => `<div class="row cuemore">
      ${s.layouts?.length ? `<label class="f">Layout ${sel(`Cue ${i + 1} layout`, [["", "No change"], ...s.layouts.map((l) => [l.id, l.name, l.custom])], c.layout ?? "", `data-cuelayout="${i}"`)}</label>` : ""}
      ${s.media?.clips.length ? `<label class="f">Media <span class="row">${sel(`Cue ${i + 1} media`, CUE_MEDIA, c.media?.op ?? "", `data-cuemedia="${i}"`)}${c.media ? sel(`Cue ${i + 1} clip`, s.media.clips.map((x) => [x.id, x.name, 1]), c.media.clip, `data-cuemediaclip="${i}"`) : ""}</span></label>` : ""}
      ${s.bug?.marks.length ? `<label class="f">Brand mark ${sel(`Cue ${i + 1} brand mark`, [["", "No change"], ["on", "Show"], ["off", "Hide"]], c.bug ? (c.bug.on ? "on" : "off") : "", `data-cuebug="${i}"`)}</label>` : ""}
      <span class="row"><button class="btn quiet icon" data-cuemove="${i}" data-by="-1" aria-label="Move up" title="Move up" ${i === 0 ? "disabled" : ""}>${icon("up")}</button><button class="btn quiet icon" data-cuemove="${i}" data-by="1" aria-label="Move down" title="Move down" ${i === s.cues.length - 1 ? "disabled" : ""}>${icon("down")}</button>
      <button class="btn quiet icon destructive" data-act="cue_remove" data-arg="${i}" aria-label="Remove cue ${i + 1}" title="Remove cue ${i + 1}">${icon("trash")}</button></span></div>`;
    return `<div class="card" style="max-width:900px;margin:auto"><div class="row between" style="margin-bottom:12px"><span class="row"><button class="btn quiet" data-act="cue_back" data-testid="rd-back">Previous cue</button>${ctx.remote ? "" : `<button class="btn" data-rdedit aria-pressed="${edit}" data-testid="rd-edit">Edit</button>`}</span><button class="btn primary" data-act="cue_go" data-testid="rd-go" ${s.cues.length ? "" : "disabled"}>Next cue</button></div>
    <p class="muted small" data-testid="rundown-help">A cue is one step of your show. Next cue runs the next one. Red is the cue you are on, green is the next.</p>
    ${s.cues.length ? "" : `<div class="empty" data-testid="rundown-empty">No cues yet. Press Edit to add the steps of your show.</div>`}
    <div class="stack" role="list">${s.cues.map((c, i) => `<div class="cue ${i === s.cueIndex ? "cur" : i === s.cueIndex + 1 ? "next" : ""}" role="listitem" data-cue="${i}" ${i === s.cueIndex ? 'aria-current="true"' : ""}>
      <span class="n">${i + 1}</span><input type="text" value="${esc(c.name)}" data-cuename="${i}" aria-label="Cue ${i + 1} name" class="grow" style="flex:1">
      ${sel(`Cue ${i + 1} scene`, [...(c.scene ? [] : [["", "No change"]]), ...s.scenes.map((x) => [x.id, x.name, 1])], c.scene, `data-cuescene="${i}"`)}
      ${c.title ? `<span class="pill small"><i></i>Title</span>` : ""}
      <button class="btn small" data-act="cue_goto" data-arg="${i}" aria-label="Run cue ${i + 1}" title="Run this cue now" data-testid="cue-run-${i}">Run${icon("play")}</button>
      ${edit ? more(c, i) : ""}</div>`).join("")}</div>
    ${edit ? `<div class="row" style="margin-top:12px"><button class="btn" data-act="cue_add" data-testid="cue-add" ${s.preview ? "" : "disabled"}>Add cue from the next scene</button>${s.preview ? "" : `<span class="muted small">Pick a scene first</span>`}</div>` : ""}</div>`;
  },
  mount(main, s, ctx) {
    main.querySelector("[data-rdedit]")?.addEventListener("click", () => { ctx.ui.selection.rdEdit = !ctx.ui.selection.rdEdit; ctx.rerender(); });
    main.querySelectorAll("[data-cuename]").forEach((e) => e.addEventListener("change", () => ctx.send("cue_rename", { index: +e.dataset.cuename, name: e.value })));
    main.querySelectorAll("[data-cuescene]").forEach((e) => e.addEventListener("change", () => ctx.send("cue_scene", { index: +e.dataset.cuescene, scene: e.value })));
    main.querySelectorAll("[data-cuebug]").forEach((e) => e.addEventListener("change", () => ctx.send("cue_bug", { index: +e.dataset.cuebug, on: e.value === "" ? null : e.value === "on" })));
    main.querySelectorAll("[data-cuemedia]").forEach((e) => e.addEventListener("change", () => { const i = +e.dataset.cuemedia, cue = s.cues[i]; ctx.send("cue_media", { index: i, op: e.value || null, clip: e.value ? (cue.media?.clip ?? s.media.clips[0].id) : null }); }));
    main.querySelectorAll("[data-cuemediaclip]").forEach((e) => e.addEventListener("change", () => { const i = +e.dataset.cuemediaclip; ctx.send("cue_media", { index: i, op: s.cues[i].media.op, clip: e.value }); }));
    main.querySelectorAll("[data-cuelayout]").forEach((e) => e.addEventListener("change", () => ctx.send("cue_layout", { index: +e.dataset.cuelayout, layout: e.value || null })));
    main.querySelectorAll("[data-cuemove]").forEach((e) => e.addEventListener("click", () => ctx.send("cue_move", { from: +e.dataset.cuemove, to: +e.dataset.cuemove + +e.dataset.by })));
  },
};

/* ------------------------------------------------------------------ mixer */
const PLUGINS = ["smart:EQ", "smart:comp", "smart:limit", "De-esser", "Gate"];
const strip = (c, master, edit) => `<div class="strip ${master ? "master" : ""} ${c.mute ? "muted-ch" : ""}" data-ch="${c.id}" role="group" aria-label="${esc(c.name)}"><h3${master ? "" : " data-no-i18n"}>${esc(c.name)}</h3>
  <div class="faderbox"><input class="fader" type="range" min="-60" max="12" step="0.5" value="${c.gain}" orient="vertical" data-gain="${c.id}" data-live-label="[data-db='${c.id}']" data-fmt="db" aria-label="${esc(c.name)} level in dB"><div class="meter" aria-hidden="true"><i data-meter="${c.id}"></i></div></div>
  <div class="db" data-db="${c.id}">${c.gain.toFixed(1)} dB</div>
  <div class="row"><button class="btn small" data-mute="${c.id}" aria-pressed="${c.mute}">${c.mute ? "Muted" : "Mute"}</button>${edit && !master ? `<button class="btn small" data-chsolo="${c.id}" aria-pressed="${c.solo}" ${c.soloOff ? `disabled title="Listening needs a monitor output"` : `title="Hear only this channel in the monitor. The program does not change."`}>Solo</button>` : ""}</div>
  ${edit && !master ? channelEdit(c, edit) : ""}
  <div class="stack" aria-label="Plugin chain">${c.chain.map((p) => `<div class="plug ${p.bypass ? "byp" : ""}">${switchRow(user(p.name), !p.bypass, `data-byp="${c.id}:${p.id}"`)}<button class="btn quiet icon" data-rmp="${c.id}:${p.id}" aria-label="Remove ${esc(p.name)}" title="Remove ${esc(p.name)}">${icon("close")}</button></div>`).join("") || `<span class="muted small">No plugins</span>`}
  ${edit && !edit.plugins.length ? "" : sel("Add plugin to " + c.name, [["", "+ Plugin"], ...(edit ? edit.plugins.map((p) => [p.id, p.name]) : PLUGINS.map((p) => [p, p]))], "", `data-addp="${c.id}" class="small"`)}</div></div>`;
/* A channel's own settings: which input feeds it, name, solo, pan, monitor, removal. Open state is kept
   by the page so a redraw doesn't close it. */
function channelEdit(c, edit) {
  const dev = edit.devices.find((d) => d.id === c.input?.device);
  const nums = Array.from({ length: Math.max(dev?.channels ?? 0, ...(c.input?.channels ?? [0])) }, (_, i) => i + 1);
  const sample = c.source === "sample" || c.deviceState === "demo", note = c.deviceState === "missing" ? "Input missing" : sample ? "Sample sound" : c.deviceState === "unassigned" ? "No input chosen" : "";
  const heard = c.inputName && !sample ? `<span class="small muted" data-testid="ch-input-${c.id}" data-no-i18n>${esc(c.inputName)}</span>` : "";
  return `${heard}${note ? `<span class="small ${c.deviceState === "missing" ? "chmissing" : "muted"}" data-testid="ch-state-${c.id}">${note}</span>` : ""}
  <details class="chedit" data-chedit="${c.id}" ${edit.open.has(c.id) ? "open" : ""}><summary class="small">Edit channel</summary><div class="stack">
    <label class="f">Channel name <input type="text" maxlength="40" value="${esc(c.name)}" data-chname="${c.id}" data-no-i18n></label>
    ${c.deviceState === "none" || c.source === "fed" ? "" : `<label class="f">Input ${sel("Input of " + c.name, [["", "No input"], ...edit.devices.map((d) => [d.id, d.name, true])], c.input?.device ?? "", `data-chdev="${c.id}"`)}</label>
    ${c.input && nums.length > 1 ? `<label class="f">Input channel ${sel("Input channel of " + c.name, nums.map((n) => [String(n), String(n)]), String(c.input.channels?.[0] ?? 1), `data-chnum="${c.id}"`)}</label>` : ""}`}
    <label class="f">Pan <input type="range" min="-100" max="100" step="5" value="${c.pan}" data-chpan="${c.id}" aria-label="Pan of ${esc(c.name)}"></label>
    ${c.monitor === null ? "" : switchRow("Send to headphones", !!c.monitor, `data-chmon="${c.id}"`)}
    ${c.removable ? `<div><button class="btn small destructive" data-chrm="${c.id}" data-testid="ch-remove-${c.id}">Remove channel</button></div>` : ""}</div></details>`;
}
const LOUD = [["broadcast", "Broadcast (-23 LUFS)"], ["web", "Web and streaming (-16 LUFS)"], ["webloud", "Streaming, loud (-14 LUFS)"], ["podcast", "Podcast (-16 LUFS)"]];
function cleanupCard(s, ctx) {
  const ids = [...s.mixer.channels.map((c) => c.id), "master"].filter((id) => s.cleanup[id]);
  if (!ids.length) return `<div class="card"><h2>Self-tuning clean-up</h2><div class="empty" data-testid="cleanup-none">This engine has no clean-up yet.</div></div>`;
  const id = ids.includes(ctx.ui.selection.cleanup) ? ctx.ui.selection.cleanup : ids[0]; ctx.ui.selection.cleanup = id;
  const c = s.cleanup[id], name = id === "master" ? "Master" : s.mixer.channels.find((x) => x.id === id)?.name ?? id;
  const names = Object.fromEntries(CLEANUP_FEATURES.map(([k, l, d]) => [k, [l, d]])); names.limiter = ["True-peak limiter", "Stops peaks above the ceiling, always last"]; names.loudness = ["Loudness target", "Brings the whole mix to the chosen loudness"]; if (id === "master") names.level = ["Glue", "A gentle compressor that holds the whole mix together"];
  return `<div class="card" data-testid="cleanup"><h2>Self-tuning clean-up <span class="row">${sel("Feed", ids.map((i) => [i, i === "master" ? "Master" : s.mixer.channels.find((x) => x.id === i)?.name ?? i, i !== "master"]), id, "data-cleanuppick")}</span></h2><div class="stack">
    <p class="muted small" style="margin:0">Tick what you want for <b${id === "master" ? "" : " data-no-i18n"}>${esc(name)}</b>. It tunes itself to the sound it hears; the bar shows how hard each one is working. Heard as: <b data-testid="cleanup-source">${esc(c.source)}</b>.</p>
    <div class="row"><button class="btn small" data-cu="cleanup_learn" data-testid="cleanup-learn">${c.learn === "learned" ? "Learn again" : "Learn"}</button>
      <button class="btn small" data-cu="cleanup_freeze" aria-pressed="${c.frozen}" data-testid="cleanup-freeze">${c.frozen ? "Frozen: settings held" : "Freeze settings"}</button>
      <button class="btn small" data-cu="cleanup_bypass" aria-pressed="${c.bypass}" data-testid="cleanup-bypass">${c.bypass ? "Bypassed (hear the original)" : "Bypass to compare"}</button></div>
    ${Object.entries(c.features).map(([f, v]) => `<div class="cu-row"><label class="row"><input type="checkbox" data-cufeat="${f}" ${v.on ? "checked" : ""}> <b>${esc(names[f]?.[0] ?? f)}</b></label><span class="muted small cu-desc">${esc(names[f]?.[1] ?? "")}</span>
      <label class="cu-str small muted">Strength <input type="range" min="0" max="1" step="0.05" value="${v.strength}" data-custr="${f}" aria-label="${esc(names[f]?.[0] ?? f)} strength"></label>
      <div class="bar" role="meter" aria-label="${esc(names[f]?.[0] ?? f)} working" aria-valuemin="0" aria-valuemax="1"><i data-work="${id}:${f}" style="width:${Math.round(v.working * 100)}%"></i></div></div>`).join("")}
    ${c.loudness ? `<label class="f">Loudness target ${sel("Loudness target", LOUD, c.loudness.preset, "data-culoud")}</label><div class="muted small" data-testid="cleanup-loud">${c.loudness.lufs} LUFS, true peak ${c.loudness.truePeak} dB</div>` : ""}</div></div>`;
}
/* Adding a channel is choosing its input: the channel takes the input's name as the system gives it (with the
   input's number in plain words when the device has several, and a number after it for a second channel from
   the same input). Nothing is typed; the name is changed under "Edit channel". */
export function inputChoices(devices) {
  return (devices ?? []).filter((d) => d.present !== false && d.channels > 0).flatMap((d) => {
    const n = Math.min(d.channels, 16); if (n < 2) return [{ device: d.id, channels: [1], base: d.name, label: null }];
    const one = Array.from({ length: n }, (_, i) => ({ device: d.id, channels: [i + 1], base: d.name, label: ["{1}, input {2}", i + 1] }));
    const two = Array.from({ length: Math.floor(n / 2) }, (_, i) => ({ device: d.id, channels: [2 * i + 1, 2 * i + 2], base: d.name, label: ["{1}, inputs {2} and {3}", 2 * i + 1, 2 * i + 2] }));
    return [...one, ...two];
  });
}
/** The channel's name for a choice, in the person's language, at most 40 characters, told apart from the ones there are. */
export function channelNameFor(choice, existing, translate = (x) => x) {
  const fill = (dev) => choice.label ? (translate(choice.label[0]) ?? choice.label[0]).replace("{1}", dev).replace("{2}", choice.label[1]).replace("{3}", choice.label[2] ?? "") : dev;
  const room = 40 - fill("").length, dev = String(choice.base ?? "").trim() || translate("Input");
  const name = fill(dev.length > room ? dev.slice(0, Math.max(1, room)).trim() : dev);
  if (!existing.includes(name)) return name;
  for (let n = 2; ; n++) { const tail = " " + n, cand = name.slice(0, 40 - tail.length).trim() + tail; if (!existing.includes(cand)) return cand; }
}
function addChannel(s, ctx, choice) {
  const names = s.mixer.channels.map((c) => c.name), ids = new Set([...s.mixer.channels.map((c) => c.id), "master"]);
  let name; if (choice) name = channelNameFor(choice, names, window.__i18n?.translate);
  else { let n = s.mixer.channels.length + 1; while (names.includes("Mic " + n)) n++; name = "Mic " + n; }   // no input to name it after
  const base = name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 24) || "channel";
  let id = base; for (let n = 2; ids.has(id); n++) id = base + "-" + n;
  ctx.ui.selection.chpick = false;
  if (!choice) ctx.ui.selection.chedit.add(id);   // with no input chosen, the channel opens on its settings
  return ctx.send("channel_add", { id, name, ...(choice ? { input: { device: choice.device, channels: choice.channels } } : {}) });
}
const choiceLabel = (c) => `<span data-no-i18n>${esc(channelNameFor(c, [], window.__i18n?.translate))}</span>`;   // as the channel will be named
const inputPicker = (s) => { const list = inputChoices(s.mixer.devices);
  return `<div class="stack" data-testid="ch-inputs" style="margin-bottom:12px"><p class="muted small" style="margin:0">${list.length ? "Choose one and its channel is added under the input's name. To call it something else, open Edit channel." : "No microphone or sound input is connected."}</p>
    <div class="row wrap">${list.map((c, i) => `<button class="btn small" data-chin="${i}" data-testid="ch-input-pick-${i}">${choiceLabel(c)}</button>`).join("")}<button class="btn small quiet" data-chin="none" data-testid="ch-input-none">A channel with no input</button><button class="btn small quiet" data-chcancel data-testid="ch-input-cancel">Cancel</button></div></div>`; };
views.mixer = {
  render(s, ctx) { const open = (ctx.ui.selection.chedit ??= new Set()); const edit = s.mixer.editable ? { devices: s.mixer.devices, plugins: s.mixer.plugins, open } : null; const none = !s.mixer.channels.length, picking = edit && ctx.ui.selection.chpick; return `<div class="grid"><div class="card">${none ? `<div class="empty" data-testid="mixer-empty"><p style="margin:0 0 12px">No sound inputs yet.</p>${picking || !edit ? "" : `<button class="btn primary" data-chadd data-testid="ch-add">Add a microphone or input</button>`}</div>` : ""}${picking ? inputPicker(s) : ""}${edit ? `<div class="row" style="margin-bottom:12px">${none ? "" : `<button class="btn small" data-chadd data-testid="ch-add">Add channel</button>`}${s.mixer.monitorOutput ? `<label class="f">Headphone output${lockMark(s, "live")} ${sel("Headphone output", s.mixer.monitorOutput.choices.map(([v, l]) => [v, v === "" ? "Default output" : l, v !== ""]), s.mixer.monitorOutput.value, "data-monout")}</label>` : ""}${s.mixer.listenProgram === null ? "" : switchRow("Hear the program in headphones", !!s.mixer.listenProgram, 'data-listenprog data-testid="listen-program"').replace('class="switch"', 'class="switch inline"')}</div>` : ""}<div class="strips" data-testid="strips">${s.mixer.channels.map((c) => strip(c, false, edit)).join("")}${strip(s.mixer.master, true, edit)}</div>${!edit || edit.plugins.length ? `<p class="muted small" style="margin:8px 0 0">A plugin that crashes is switched off; the stream carries on.</p>` : ""}</div>${cleanupCard(s, ctx)}</div>`; },
  mount(main, s, ctx) {
    main.querySelectorAll("[data-chedit]").forEach((d) => d.addEventListener("toggle", () => d.open ? ctx.ui.selection.chedit.add(d.dataset.chedit) : ctx.ui.selection.chedit.delete(d.dataset.chedit)));
    main.querySelector("[data-chadd]")?.addEventListener("click", () => { ctx.ui.selection.chpick = !ctx.ui.selection.chpick; ctx.rerender(); });
    main.querySelector("[data-chcancel]")?.addEventListener("click", () => { ctx.ui.selection.chpick = false; ctx.rerender(); });
    main.querySelectorAll("[data-chin]").forEach((e) => e.addEventListener("click", () => addChannel(s, ctx, e.dataset.chin === "none" ? null : inputChoices(s.mixer.devices)[+e.dataset.chin])));
    main.querySelectorAll("[data-chname]").forEach((e) => e.addEventListener("change", () => e.value.trim() && ctx.send("channel_rename", { id: e.dataset.chname, name: e.value.trim() })));
    main.querySelectorAll("[data-chdev]").forEach((e) => e.addEventListener("change", () => ctx.send("channel_input", { id: e.dataset.chdev, device: e.value || null, ...(e.value ? { channels: [1] } : {}) })));
    main.querySelectorAll("[data-chnum]").forEach((e) => e.addEventListener("change", () => ctx.send("channel_input", { id: e.dataset.chnum, device: s.mixer.channels.find((c) => c.id === e.dataset.chnum).input.device, channels: [+e.value] })));
    main.querySelectorAll("[data-chpan]").forEach((e) => e.addEventListener("change", () => ctx.send("mixer_pan", { id: e.dataset.chpan, pan: +e.value })));
    main.querySelectorAll("[data-chsolo]").forEach((e) => e.addEventListener("click", () => ctx.send("mixer_solo", { id: e.dataset.chsolo })));
    main.querySelector("[data-monout]")?.addEventListener("change", (e) => ctx.send("mixer_monitor_output", { id: e.target.value }));
    main.querySelector("[data-listenprog]")?.addEventListener("change", (e) => ctx.send("mixer_listen_program", { on: e.target.checked }));
    main.querySelectorAll("[data-chmon]").forEach((e) => e.addEventListener("change", () => ctx.send("mixer_monitor", { id: e.dataset.chmon, on: e.checked })));
    main.querySelectorAll("[data-chrm]").forEach((e) => e.addEventListener("click", async () => { const c = s.mixer.channels.find((x) => x.id === e.dataset.chrm); if (c && (await ctx.ask('Remove "{1}"?', c.name, "", "Remove"))) ctx.send("channel_remove", { id: c.id }); }));
    main.querySelectorAll("[data-gain]").forEach((e) => e.addEventListener("change", () => ctx.send("mixer_gain", { id: e.dataset.gain, db: +e.value })));
    main.querySelectorAll("[data-mute]").forEach((e) => (e.onclick = (ev) => { ev.stopPropagation(); ctx.send("mixer_mute", { id: e.dataset.mute }); }));
    main.querySelectorAll("[data-byp]").forEach((e) => e.addEventListener("change", () => { const [id, plugin] = e.dataset.byp.split(":"); ctx.send("plugin_bypass", { id, plugin }); }));
    main.querySelectorAll("[data-rmp]").forEach((e) => e.addEventListener("click", () => { const [id, plugin] = e.dataset.rmp.split(":"); ctx.send("plugin_remove", { id, plugin }); }));
    const cid = ctx.ui.selection.cleanup;
    main.querySelector("[data-cleanuppick]")?.addEventListener("change", (e) => { ctx.ui.selection.cleanup = e.target.value; ctx.rerender(); });
    main.querySelectorAll("[data-cu]").forEach((e) => e.addEventListener("click", () => ctx.send(e.dataset.cu, { id: cid })));
    main.querySelectorAll("[data-cufeat]").forEach((e) => e.addEventListener("change", () => ctx.send("cleanup_feature", { id: cid, feature: e.dataset.cufeat, on: e.checked })));
    main.querySelectorAll("[data-custr]").forEach((e) => e.addEventListener("change", () => ctx.send("cleanup_strength", { id: cid, feature: e.dataset.custr, value: +e.value })));
    main.querySelector("[data-culoud]")?.addEventListener("change", (e) => ctx.send("cleanup_loudness", { id: cid, preset: e.target.value }));
    main.querySelectorAll("[data-addp]").forEach((e) => e.addEventListener("change", () => e.value && ctx.send("plugin_add", { id: e.dataset.addp, name: e.value })));
  },
};

/* --------------------------------------------------------------- director */
views.director = {
  render(s) {
    const d = s.director, sb = s.standby, mics = [["cam1", "closeup"], ["cam2", "wide"], ["cam3", "side"]].map(([id, sc]) => [id, sceneName(s, sc)]);
    return `<div class="grid cols2"><div class="card"><h2>Right now</h2>${autoStrip(s)}</div><div class="card" data-testid="director"><div class="stack">${switchRow("<b>Auto-director</b>", d.on, 'data-act="director_on" data-testid="director-toggle"')}
      <p class="muted small" style="margin:0">Picks the camera of whoever is speaking. It never cuts faster than the pace allows, goes wide when several people talk or nobody does, and steps aside the moment you cut by hand.</p>
      <label class="f">Pace <span class="row between"><span>Calm</span><span data-testid="pace-val">${d.pace}</span><span>Lively</span></span><input type="range" min="0" max="100" value="${d.pace}" data-change="director_pace" aria-label="Pace, calm to lively"></label>
      <div><div class="muted small">Who is speaking now</div><div class="who" data-testid="who">${mics.map(([id, n]) => `<span class="pill" data-talk="${id}"><i></i>${n}</span>`).join("")}</div></div>
      <div data-testid="why">Why: ${esc(d.lastReason)}</div>
      ${d.on ? `<div class="banner" ${d.holdMs > 0 ? "" : "hidden"} data-testid="hold"><span class="grow">Manual hold. Resumes in <b data-count="hold"></b></span><button class="btn small" data-act="director_resume">Resume now</button></div>` : ""}
      <div><div class="muted small">Take over (the director waits ${d.holdTotal / 1000} s, then resumes)</div><div class="row">${s.scenes.filter((x) => x.id !== "standby").map((x) => `<button class="btn small" data-act="director_override" data-arg="${x.id}" aria-pressed="${s.program === x.id}" data-no-i18n>${esc(x.name)}</button>`).join("")}</div></div>
      <hr style="border:0;border-top:1px solid var(--line);width:100%"><div class="row between"><b>Test mode</b><button class="btn small" data-act="director_test" data-testid="director-test">Replay a past recording</button></div>
      ${d.test ? `<div class="tl" data-testid="test-result"><div class="muted small">At pace ${d.test.pace}: ${d.test.cuts.length} cuts in 40 seconds. Nothing went to air.</div>${d.test.cuts.map((c) => `<div class="tlrow"><span class="pill"><i></i>${fmtTime(c.at)}</span> ${user(sceneName(s, c.scene))}</div>`).join("")}</div>` : `<p class="muted small" style="margin:0">Replays a past recording against your pace setting so you can tune it without going live.</p>`}</div></div>
    <div class="card" data-testid="standby-card"><h2>Standby by voice ${switchRow("Listening", sb.enabled, "data-sbenable").replace('class="switch"', 'class="switch inline small"')}</h2><div class="stack">
      <p class="muted small" style="margin:0">Say the attention word, then a phrase. Studio shows what it heard and waits ${sb.confirmMs / 1000} s so you can cancel; after it airs you can undo for ${sb.undoMs / 1000} s. Going to standby mutes the microphones and shows the standby card; resuming returns to the show.</p>
      <label class="f">Attention word<input type="text" data-sbatt value="${esc(sb.attention)}"></label>
      <label class="f">Phrase to go to standby<input type="text" data-sbph="standby" value="${esc(sb.phrases.standby)}"></label>
      <label class="f">Phrase to resume<input type="text" data-sbph="resume" value="${esc(sb.phrases.resume)}"></label>
      <div class="pill ${sb.active ? "info" : ""}" data-testid="standby-state"><i></i>${sb.active ? "On standby" : "Live show"}</div>
      <div><div class="muted small">Rehearse (no microphone needed)</div><div class="row">
        <button class="btn small" data-heard="${esc(sb.phrases.standby)}:0.95" data-testid="hear-standby">Hear “${esc(sb.phrases.standby)}”</button>
        <button class="btn small" data-heard="${esc(sb.phrases.resume)}:0.95" data-testid="hear-resume">Hear “${esc(sb.phrases.resume)}”</button>
        <button class="btn small" data-heard="${esc(sb.phrases.standby)}:0.5" data-testid="hear-unsure">Hear it unclearly</button></div></div></div></div></div>`;
  },
  mount(main, s, ctx) {
    wire(main, ctx);
    main.querySelectorAll("[data-heard]").forEach((e) => e.addEventListener("click", () => { const [p, c] = e.dataset.heard.split(/:(?=[\d.]+$)/); ctx.send("standby_heard", { phrase: p, confidence: +c }); }));
    main.querySelector("[data-sbenable]").addEventListener("change", (e) => ctx.send("standby_phrases", { enabled: e.target.checked }));
    main.querySelector("[data-sbatt]").addEventListener("change", (e) => ctx.send("standby_phrases", { attention: e.target.value }));
    main.querySelectorAll("[data-sbph]").forEach((e) => e.addEventListener("change", () => ctx.send("standby_phrases", { phrases: { [e.dataset.sbph]: e.value } })));
  },
};

/* ---------------------------------------------------------------- cameras */
const HEALTH = { good: "ok", ok: "info", poor: "onair", offline: "onair" };
const healthPill = (c) => `<span class="pill ${HEALTH[c.health.level] || ""}" data-testid="health-${c.id}"><i></i>${c.online ? `<span>${wordOf(c.health.level)}</span>${c.health.latencyMs != null ? ` · <span data-no-i18n>${c.health.latencyMs} ms</span>` : ""}` : "Offline"}</span>`;
const CTL_ORDER = ["zoom", "focus", "exposure", "gain", "shutter", "iris", "wb", "wb_red", "wb_blue", "brightness", "contrast", "saturation", "sharpness", "wdr", "daynight", "flip"];
const DIRS = [["up-left", "↖", "left", "up"], ["up", "↑"], ["up-right", "↗"], ["left", "←"], ["home", "●"], ["right", "→"], ["down-left", "↙"], ["down", "↓"], ["down-right", "↘"]];
function cameraPanel(s, c, ctx) {
  const ctls = CTL_ORDER.filter((k) => c.controls[k]);
  const ptz = c.ptz && `<div class="stack"><h3 class="h3">Move the camera</h3><div class="pad" role="group" aria-label="Pan and tilt" data-testid="ptz-pad">${DIRS.map(([d, g]) => `<button class="btn small pad-btn" data-ptz="${d}" aria-label="${d.replace("-", " ")}">${g}</button>`).join("")}</div>
    <div class="muted small" data-testid="ptz-pos">Pan ${c.ptz.pan}°, tilt ${c.ptz.tilt}°</div>
    <div class="row">${c.presets.map((p) => `<span class="row" style="gap:2px"><button class="btn small" aria-pressed="${c.lastPreset === p.id}" data-preset="${p.id}" data-testid="preset-${p.id}" data-no-i18n>${esc(p.name)}</button><button class="btn quiet icon" data-presetdel="${p.id}" aria-label="Delete preset ${esc(p.name)}" title="Delete preset ${esc(p.name)}">${icon("close")}</button></span>`).join("")}
      <input type="text" data-presetname placeholder="Name this view" aria-label="Preset name" style="width:140px"><button class="btn small" data-presetsave data-testid="preset-save">Save view</button></div></div>`;
  const sliders = ctls.map((k) => { const x = c.controls[k]; return `<div class="ctl"><label class="f">${esc(x.label)} <span data-testid="ctl-${c.id}-${k}-val">${x.value}${esc(x.unit || "")}</span><input type="range" min="${x.min}" max="${x.max}" step="${x.step}" value="${x.value}" data-ctl="${k}" ${x.auto ? "disabled" : ""} aria-label="${esc(x.label)}"></label>${x.auto === null ? "" : `<label class="row small"><input type="checkbox" data-ctlauto="${k}" ${x.auto ? "checked" : ""}> Auto</label>`}</div>`; }).join("");
  const ip = c.ip && `<div class="card" data-testid="ip-card" style="box-shadow:none"><h2>Network camera ${healthPill(c)}</h2><div class="stack small">
    <div><b>${esc(c.ip.address)}</b> · ${esc(c.ip.model)} · firmware ${esc(c.ip.firmware)}</div>
    <div>Login: ${c.ip.credentialsSaved ? "saved (never shown again)" : "none"} · Certificate: ${{ pinned: `trusted and pinned (${esc(c.ip.tls.fingerprint || "")})`, "needs-trust": "self-signed, not trusted yet", none: "not encrypted" }[c.ip.tls.state]}</div>
    <div class="row">${c.ip.tls.state === "needs-trust" ? `<button class="btn small" data-iptrust>Trust this camera's certificate</button>` : ""}<button class="btn small" data-dash aria-pressed="${ctx.ui.selection.dash === c.id}" data-testid="dash-toggle">${ctx.ui.selection.dash === c.id ? "Hide the camera's own page" : "Open the camera's own page"}</button><button class="btn small destructive" data-ipremove data-testid="ip-remove">Remove…</button></div>
    ${ctx.ui.selection.dash === c.id ? `<iframe class="dash" data-testid="dash" title="${esc(c.name)} dashboard" sandbox="allow-forms allow-scripts allow-same-origin" ${/^https?:/.test(c.ip.dashboardUrl) ? `src="${esc(c.ip.dashboardUrl)}"` : `srcdoc="&lt;body style='font:14px system-ui;padding:16px'&gt;&lt;h3&gt;${esc(c.name)}&lt;/h3&gt;The camera's own settings page appears here for anything Studio does not control itself.&lt;/body&gt;"`}></iframe>` : ""}</div></div>`;
  return `<div class="stack" data-testid="cam-panel"><h2 style="margin:0;display:flex;justify-content:space-between;align-items:center"><span data-no-i18n>${esc(c.name)}</span>${healthPill(c)}</h2>
    ${c.online ? "" : `<div class="banner warn" style="margin:0" role="alert">This camera isn't answering. Studio keeps trying and shows the last picture meanwhile.</div>`}
    ${ptz || (c.kind !== "ip" ? "" : "")}${ctls.length ? `<h3 class="h3">Picture</h3><div class="ctls">${sliders}</div>` : `<p class="muted small">This camera reports no controls Studio can change.</p>`}${ip || ""}</div>`;
}
const ADD_TYPES = [["ip", "Network camera (test first)"], ["visca", "PTZ camera (VISCA over IP)"], ["onvif", "ONVIF camera"], ["vendor", "Network camera with its own controls"], ["uvc", "USB camera"], ["digital", "Digital zoom only"]];
function addOther(s, ctx, type) {
  const si = ctx.ui.selection, v = (k) => esc(si["add_" + k] || "");
  const f = (k, label, ph = "", pw = false) => `<label class="f">${label}<input type="${pw ? "password" : "text"}" data-addf="${k}" value="${v(k)}" placeholder="${esc(ph)}" autocomplete="off"></label>`;
  const fields = { visca: f("address", "Address", "192.168.1.70 or host:port") + f("visca_address", "VISCA address (usually 1)"), onvif: f("address", "Address", "192.168.1.71") + f("user", "User") + f("password", "Password", "", true), vendor: f("address", "Address", "192.168.1.72") + `<p class="helpline" data-testid="cam-detect">${icon("info")}<span>Detected automatically. If the camera is not recognised, add it as an ONVIF camera or a PTZ camera instead.</span></p>` + f("user", "User") + f("password", "Password", "", true), uvc: f("device", "Camera (leave empty for the first one)"), digital: f("max_zoom", "Largest zoom", "4") }[type];
  return `<div class="stack">${fields}${f("name", "Name", "Camera 5")}<div class="row"><button class="btn primary" data-camadd="${type}" data-testid="cam-add">Add camera</button></div></div>`;
}
function addCamera(s, ctx) {
  const t = s.ipTest, type = ctx.ui.selection.addtype || "ip";
  if (type !== "ip") return `<div class="card" data-testid="add-camera"><h2>Add a camera</h2><div class="stack">${sel("Kind of camera", ADD_TYPES, type, "data-addtype")}${addOther(s, ctx, type)}</div></div>`;
  return `<div class="card" data-testid="add-camera"><h2>Add a camera ${sel("Kind of camera", ADD_TYPES, type, "data-addtype")}</h2><div class="row between"><span class="muted small">Network cameras are found and tested first</span><button class="btn small" data-act="ip_discover" data-testid="discover" ${s.busy ? "disabled" : ""}>Look on the network</button></div><div class="stack">
    ${s.discovered.length ? `<div class="stack small">${s.discovered.map((d) => `<div class="row between"><span><b data-no-i18n>${esc(d.name)}</b> <span class="muted">${esc(d.address)} · ${esc(d.protocol.toUpperCase())}</span></span><button class="btn small" data-usedisc="${d.id}">Use</button></div>`).join("")}</div>` : `<p class="muted small" style="margin:0">Nothing found yet. Add one by its address.</p>`}
    <label class="f">Address<input type="text" data-ipaddr value="${esc(ctx.ui.selection.ipaddr || "")}" placeholder="192.168.1.60 or https://camera.local"></label>
    <div class="row"><label class="f" style="flex:1">User<input type="text" data-ipuser autocomplete="off" value="${esc(ctx.ui.selection.ipuser || "")}"></label><label class="f" style="flex:1">Password<input type="password" data-ippass autocomplete="off" value="${esc(ctx.ui.selection.ippass || "")}"></label></div>
    <label class="f">Name<input type="text" data-ipname placeholder="Camera 4" value="${esc(ctx.ui.selection.ipname || "")}"></label>
    <div class="row"><button class="btn" data-iptest data-testid="ip-test" ${s.busy ? "disabled" : ""}>${s.busy === "test" ? "Testing the connection…" : "Test the connection"}</button><button class="btn primary" data-ipadd ${t?.ok ? "" : "disabled"} data-testid="ip-add">Add camera</button></div>
    ${t ? `<div class="banner ${t.ok ? "info" : "warn"}" style="margin:0" data-testid="ip-result" role="status">${t.ok ? `Connected: ${esc(t.model)}, firmware ${esc(t.firmware)}, ${t.latencyMs} ms.${t.tls === "untrusted" ? " The camera uses a self-signed certificate; you'll be asked to trust it." : ""}` : esc(t.error)}</div>` : ""}</div></div>`;
}
/** How a camera looks now, as a colour: neutral grey, toward rose when warm and toward blue when cool.
 *  Never a hue between 30 and 70 degrees (no yellow, gold or amber anywhere in Studio). */
export const chipLook = (shown) => {
  const w = clamp(shown?.warm ?? 0.5, 0, 1), hue = w >= 0.5 ? 350 : 215, sat = Math.round(Math.abs(w - 0.5) * 2 * clamp(shown?.sat ?? 0.5, 0, 1) * 60), l = clamp(shown?.luma ?? 0.5, 0, 1);
  return `linear-gradient(135deg, hsl(${hue}, ${sat}%, ${Math.round(l * 100)}%), hsl(${hue}, ${sat}%, ${Math.round(l * 85)}%))`;
};
function matchCard(s) {
  const m = s.match, ref = s.cameras.find((c) => c.id === m.reference);
  const row = (c) => `<div class="match-row" data-testid="match-${c.id}"><span class="swatch" style="background:${colorOf(c.id)}"></span><b data-no-i18n>${esc(c.name)}</b> <span class="pill ${c.matchState === "matched" || c.matchState === "reference" ? "ok" : c.matchState === "drifted" ? "info" : ""}" data-testid="match-state-${c.id}"><i></i>${wordOf(c.matchState)}</span><span class="muted small">${c.id === m.reference ? "" : `difference ${c.delta}`}</span>
    <div class="scope" role="img" aria-label="Brightness spread of ${esc(c.name)}">${c.scope.luma.map((v) => `<i style="height:${Math.min(100, v)}%"></i>`).join("")}</div>
    <div class="parade" aria-label="Red, green, blue levels">${["r", "g", "b"].map((ch, i) => `<i class="${ch}" style="height:${Math.max(4, Math.min(100, c.scope.rgb[i]))}%"></i>`).join("")}</div>
    <div class="chip-look" data-testid="chip-look-${c.id}" style="background:${chipLook(c.shown)}" title="How it looks now"></div></div>`;
  return `<div class="card" data-testid="match-card"><h2>Match the cameras <span class="pill ${m.locked ? "ok" : ""}" data-testid="match-lock-state"><i></i>${m.locked ? "Locked: holding the match" : "Not locked"}</span></h2><div class="stack">
    <div class="row"><label class="row small muted">Look like ${sel("Reference camera", s.cameras.map((c) => [c.id, c.name, 1]), m.reference, "data-matchref")}</label>
      <button class="btn" data-act="match_run" data-testid="match-run">Match the others to ${ref ? user(ref.name) : "it"}</button>
      <button class="btn" data-act="match_lock" data-arg="${!m.locked}" aria-pressed="${m.locked}" data-testid="match-lock">${m.locked ? "Unlock" : "Lock the match"}</button><button class="btn quiet" data-act="match_clear">Clear</button></div>
    <p class="muted small" style="margin:0">Every other camera is corrected toward the reference. Locked, a change to one camera's picture re-matches it, and a "drifted" tag shows when a camera has moved away since.</p>
    <div class="match-grid">${s.cameras.map(row).join("")}</div></div></div>`;
}
views.cameras = {
  render(s, ctx) { return this.inner(s, ctx) + phoneCard(s, ctx); },
  inner(s, ctx) {
    const id = s.cameras.some((c) => c.id === ctx.ui.selection.cam) ? ctx.ui.selection.cam : s.cameras[0]?.id; ctx.ui.selection.cam = id;
    const c = s.cameras.find((x) => x.id === id);
    if (!c) return `<div class="grid cols2">${addCamera(s, ctx)}<div class="card"><div class="empty" data-testid="no-cameras">No cameras yet. Add one by its address, or set up cameras in Setup.</div></div></div>`;
    return `<div class="grid"><div class="grid split"><div class="card"><div class="tabbar" role="group" aria-label="Cameras">${s.cameras.map((x) => `<button class="btn small" data-cam="${x.id}" aria-pressed="${x.id === id}">${user(x.name)} ${x.online ? "" : "(offline)"}</button>`).join("")}</div>${cameraPanel(s, c, ctx)}</div>
      <div class="stack">${addCamera(s, ctx)}</div></div>${matchCard(s)}</div>`;
  },
  mount(main, s, ctx) {
    mountPhone(main, s, ctx);
    const si = ctx.ui.selection, id = si.cam, send = ctx.send;
    main.querySelectorAll("[data-cam]").forEach((e) => e.addEventListener("click", () => { si.cam = e.dataset.cam; ctx.rerender(); }));
    main.querySelectorAll("[data-ctl]").forEach((e) => { e.addEventListener("change", () => send("cam_set", { id, control: e.dataset.ctl, value: +e.value })); e.addEventListener("input", () => { const o = main.querySelector(`[data-testid="ctl-${id}-${e.dataset.ctl}-val"]`); if (o) o.textContent = e.value; }); });
    main.querySelectorAll("[data-ctlauto]").forEach((e) => e.addEventListener("change", () => send("cam_set", { id, control: e.dataset.ctlauto, auto: e.checked })));
    main.querySelectorAll("[data-ptz]").forEach((e) => {
      const d = e.dataset.ptz, stop = () => send("cam_ptz_stop", { id });
      e.addEventListener("pointerdown", (ev) => { ev.preventDefault(); send("cam_ptz", { id, dir: d }); });
      e.addEventListener("pointerup", stop); e.addEventListener("pointerleave", (ev) => ev.buttons && stop());
      e.addEventListener("keydown", (ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); send("cam_ptz", { id, dir: d }).then(stop); } });
    });
    main.querySelectorAll("[data-preset]").forEach((e) => e.addEventListener("click", () => send("cam_preset", { id, action: "recall", preset: e.dataset.preset })));
    main.querySelectorAll("[data-presetdel]").forEach((e) => e.addEventListener("click", async () => { const p = s.cameras.find((x) => x.id === id)?.presets.find((x) => x.id === e.dataset.presetdel); if (p && (await ctx.ask('Delete "{1}"?', p.name, "", "Delete"))) send("cam_preset", { id, action: "delete", preset: p.id }); }));
    main.querySelector("[data-presetsave]")?.addEventListener("click", () => send("cam_preset", { id, action: "save", name: main.querySelector("[data-presetname]").value }));
    main.querySelector("[data-dash]")?.addEventListener("click", () => { si.dash = si.dash === id ? null : id; ctx.rerender(); });
    main.querySelector("[data-iptrust]")?.addEventListener("click", () => send("ip_trust", { id }));
    main.querySelector("[data-ipremove]")?.addEventListener("click", async () => { const c = s.cameras.find((x) => x.id === id); if (c && (await ctx.ask('Remove "{1}"?', c.name, "", "Remove"))) send("ip_remove", { id }); });
    const field = (k) => main.querySelector(`[data-${k}]`)?.value ?? "";
    for (const k of ["ipaddr", "ipuser", "ippass", "ipname"]) main.querySelector(`[data-${k}]`)?.addEventListener("input", (e) => (si[k] = e.target.value));
    main.querySelectorAll("[data-usedisc]").forEach((e) => e.addEventListener("click", () => { const d = s.discovered.find((x) => x.id === e.dataset.usedisc); si.ipaddr = d.address; main.querySelector("[data-ipaddr]").value = d.address; main.querySelector("[data-ipname]").value = d.name; }));
    main.querySelector("[data-iptest]")?.addEventListener("click", () => send("ip_test", { address: field("ipaddr"), user: field("ipuser"), password: field("ippass") }));
    main.querySelector("[data-ipadd]")?.addEventListener("click", () => send("ip_add", { address: field("ipaddr"), user: field("ipuser"), password: field("ippass"), name: field("ipname") }).then(() => { if (!ctx.engine.state().ipTest) { si.ipaddr = si.ipuser = si.ippass = si.ipname = ""; ctx.rerender(); } }));
    main.querySelector("[data-addtype]")?.addEventListener("change", (e) => { si.addtype = e.target.value; ctx.rerender(); });
    main.querySelectorAll("[data-addf]").forEach((e) => e.addEventListener("input", () => (si["add_" + e.dataset.addf] = e.value)));
    main.querySelector("[data-camadd]")?.addEventListener("click", (e) => { const a = { type: e.currentTarget.dataset.camadd }; main.querySelectorAll("[data-addf]").forEach((x) => { if (x.value !== "") a[x.dataset.addf] = x.value; }); ctx.ui.error = null; send("cam_add", a).then(() => { if (!ctx.ui.error) { for (const k of Object.keys(si)) if (k.startsWith("add_")) delete si[k]; ctx.rerender(); } }); });
    main.querySelector("[data-matchref]")?.addEventListener("change", (e) => send("match_reference", { id: e.target.value }));
  },
};

/* --------------------------------------------------------------- captions */
views.captions = {
  render(s) {
    const c = s.captions, off = !c.model.present;
    return `<div class="grid cols2"><div class="card" data-testid="captions-card"><div class="stack">${switchRow("<b>Live captions</b>", c.enabled, `data-act="captions_on" data-arg="${!c.enabled}" data-testid="captions-toggle"`)}
      <p class="muted small" style="margin:0">Spoken words become captions on this computer. Nothing is sent anywhere to be recognised.</p>
      <div class="banner ${off ? "warn" : ""}" style="margin:0" data-testid="model-state"><span class="grow">${off ? `<b>No speech model yet.</b> ${esc(c.model.why || "Download one (about 50 MB) and captions can be turned on.")}` : `Speech model: <b>${esc(c.model.name)}</b>`}</span><button class="btn small" data-act="captions_model" data-arg="${off}">${off ? "Download a model" : "Remove"}</button></div>
      <div class="row" data-testid="rehearse"><input type="text" data-say placeholder="Type a line to rehearse the captions" aria-label="Type a caption line" style="flex:1"><button class="btn small" data-saysend>Caption it</button></div>
      <label class="row"><input type="checkbox" data-change="captions_burn" ${c.burn ? "checked" : ""}> Show captions on the program (burned in)</label>
      <div class="row"><span class="muted small">Position</span><div class="seg" role="radiogroup" aria-label="Caption position">${["bottom", "top"].map((k) => `<button role="radio" aria-checked="${c.position === k}" data-act="caption_position" data-arg="${k}">${wordOf(k)}</button>`).join("")}</div>
        <span class="muted small">Size</span><div class="seg" role="radiogroup" aria-label="Caption size">${["small", "medium", "large"].map((k) => `<button role="radio" aria-checked="${c.size === k}" data-act="caption_size" data-arg="${k}">${wordOf(k)}</button>`).join("")}</div></div>
      <label class="f">Delay with the program (ms) <input type="number" min="0" max="30000" step="500" value="${c.delayMs}" data-change="captions_delay" aria-label="Caption delay in milliseconds"></label>
      <label class="row"><input type="checkbox" data-change="captions_sidecar" ${c.sidecar ? "checked" : ""}> Save a caption file (.vtt and .srt) beside each recording</label>
      <label class="row"><input type="checkbox" data-change="captions_stream" ${c.stream ? "checked" : ""}> Send caption data with the stream (CEA-608)</label>
      <div class="row"><button class="btn" data-act="captions_hide" data-arg="${!c.hidden}" aria-pressed="${c.hidden}" data-testid="captions-hide">${c.hidden ? "Show captions again" : "Hide captions now"}</button><span class="muted small">Takes them off the picture at once; the sidecar file still keeps them.</span></div></div></div>
    <div class="grid"><div class="mon-wrap"><div class="mon-head pgm"><span>Program with captions</span></div>${monitor(s, s.program, "pgm")}</div>
      <div class="card"><h2>Hearing now</h2><div class="heard" data-cc="hearing" data-testid="hearing">${esc(c.hearing || "(listening…)")}</div><div class="muted small" style="margin-top:8px">On the program (after the ${c.delayMs / 1000} s delay)</div><div class="heard" data-cc="onair" data-testid="onair-text">${esc(c.onAir || "(nothing on screen)")}</div></div>
      <div class="card" data-testid="cue-list"><h2>Captions so far <span class="muted small">${c.cues.length}</span></h2><div class="cuelist">${c.cues.map((q) => `<div class="cuerow"><span class="pill small"><i></i>${fmtTime(q.start)}</span><input type="text" value="${esc(q.text)}" data-fix="${q.id}" aria-label="Correct the caption at ${fmtTime(q.start)}">${q.fixed ? '<span class="pill ok small"><i></i>corrected</span>' : ""}</div>`).join("") || `<div class="empty">Captions appear here as people speak. Fix a mistake by editing the line; it is corrected in the file and in the re-render.</div>`}</div></div></div></div>`;
  },
  mount(main, s, ctx) {
    wire(main, ctx);
    main.querySelectorAll("[data-fix]").forEach((e) => e.addEventListener("change", () => ctx.send("caption_correct", { id: /^\d+$/.test(e.dataset.fix) ? +e.dataset.fix : e.dataset.fix, text: e.value })));
    const say = main.querySelector("[data-say]"), go = () => { if (say.value.trim()) { ctx.send("caption_say", say.value); say.value = ""; } };
    main.querySelector("[data-saysend]").addEventListener("click", go);
    say.addEventListener("keydown", (e) => e.key === "Enter" && go());
  },
};

/* ------------------------------------------------------------------- edit */
// Where cut-out stretches were: a mark at the program time where the time was taken out.
function removedTicks(ed, D, left) {
  let gone = 0;
  return [...(ed.removed ?? [])].sort((a, b) => a.from - b.from).map((r) => {
    const at = r.from - gone; gone += r.to - r.from;
    return `<i class="cutmark" style="left:${left(Math.min(at, D))}" data-removed role="img" aria-label="${((r.to - r.from) / 1000).toFixed(1)} seconds were cut out here" title="${((r.to - r.from) / 1000).toFixed(1)} s cut out here"></i>`;
  }).join("");
}

function renderStatus(ed) {
  const R = ed.rerender; if (!R) return "";
  if (R.state === "running") return `<div class="small" role="status" data-testid="render-progress"><div>Rendering your edit… ${Math.round((R.fraction ?? 0) * 100)}%</div><div class="bar" role="progressbar" aria-valuenow="${Math.round((R.fraction ?? 0) * 100)}" aria-valuemin="0" aria-valuemax="100"><i style="width:${Math.round((R.fraction ?? 0) * 100)}%"></i></div></div>`;
  if (R.state === "done") return `<div class="small" role="status" data-testid="render-done"><span>${R.path ? `Saved to <span data-no-i18n>${esc(R.path)}</span>` : "Saved"}</span>${R.upToDate === false ? ` <span>(before your latest edits)</span>` : ""}</div>`;
  if (R.state === "failed") return `<div class="small" role="alert" data-testid="render-failed">The render failed: ${esc(R.error ?? "unknown error")}</div>`;
  if (R.state === "cancelled") return `<div class="small muted" data-testid="render-cancelled">The render was cancelled; nothing was saved.</div>`;
  return "";
}

function titlePanel(s, ed, si) {
  const T = (ed.titles ?? [])[si.title];
  const tpl = s.titleTemplates ?? [];
  return `<div class="card" data-testid="title-panel"><h2>Titles</h2><div class="stack">
    ${T ? `<div class="small" data-no-i18n><b>${esc(Object.values(T.values ?? {}).join(" · ") || T.template)}</b> <span class="muted">(${esc(T.template)})</span></div>
      <label class="f">Shows from (seconds)<input type="number" step="0.1" min="0" value="${(T.at / 1000).toFixed(1)}" data-tstart></label>
      <label class="f">Until (seconds)<input type="number" step="0.1" min="0" value="${((T.until ?? ed.duration) / 1000).toFixed(1)}" data-tend></label>
      <div class="row"><button class="btn small" data-tdelete data-testid="title-delete">Remove this title</button></div>` : `<div class="muted small">Pick a title on the timeline to move or remove it.</div>`}
    ${tpl.length ? `<h3 style="margin:8px 0 0">Add a title</h3><div class="row">${sel("Template", tpl.map((t) => [t.id, t.name]), tpl[0].id, "data-taddtpl")}<input type="text" data-taddname placeholder="Name" aria-label="Title text"></div>
      <div class="row"><label class="f small">From (s)<input type="number" step="0.1" min="0" value="0" data-taddat style="width:80px"></label><label class="f small">For (s)<input type="number" step="0.1" min="0.1" value="3" data-taddlen style="width:80px"></label><button class="btn small" data-taddgo data-testid="title-add">Add</button></div>` : ""}</div></div>`;
}

views.edit = {
  render(s, ctx) {
    const ed = s.edit, ev = ed.events, D = ed.duration, si = ctx.ui.selection;
    if (si.cut == null || si.cut >= ev.length) si.cut = 0;
    const segs = ev.map((e, i) => ({ ...e, i, end: ev[i + 1]?.at ?? D }));
    const left = (ms) => (ms / D) * 100 + "%";
    const ticks = Array.from({ length: Math.floor(D / 5000) + 1 }, (_, i) => i * 5000);
    const cur = segs[si.cut];
    if (!ev.length) return `<div class="card"><div class="empty" data-testid="edit-empty"><b>Nothing to edit yet.</b><p>Record a show and every camera is kept as its own file, with a log of each switch. Then you can move cuts and change scenes here.</p><button class="btn" data-act="record">Start recording</button></div></div>`;
    return `<div class="grid"><div class="card"><h2>Edit list <span class="row"><span class="pill ${ed.rendered ? "ok" : "info"}" data-testid="render-state"><i></i>${ed.rendered ? "Render is up to date" : "Changes not rendered yet"}</span>
      <button class="btn small" data-act="edit_undo" data-testid="edit-undo" ${ed.canUndo ? "" : "disabled"}>Undo</button><button class="btn small" data-act="edit_redo" data-testid="edit-redo" ${ed.canRedo ? "" : "disabled"}>Redo</button>
      ${ed.canRender === false ? "" : ed.rerender?.state === "running" ? `<button class="btn small" data-act="edit_render_cancel" data-testid="render-cancel">Cancel render</button>` : `<button class="btn small" data-act="edit_render" data-testid="render">Re-render</button>`}<button class="btn small" data-act="edit_export" data-arg="fcpxml" data-testid="export-fcpxml">Export FCPXML</button><button class="btn small" data-act="edit_export" data-arg="edl" data-testid="export-edl">Export EDL</button></span></h2>
      ${renderStatus(ed)}
      <div class="timeline" id="timeline" data-duration="${D}" data-testid="timeline"><div class="ruler" data-ruler title="Drag here to choose a stretch to cut out">${ticks.map((t) => `<span style="left:${left(t)}">${fmtTime(t)}</span>`).join("")}${removedTicks(ed, D, left)}<div class="selrange" data-selrange hidden></div></div>
        ${s.recording.isos.concat(s.recording.isos.length ? [] : s.sources.filter((x) => x.kind !== "image").map((x) => x.id)).map((id) => `<div class="track"><b title="${esc(srcName(s, id))}" data-no-i18n><span class="swatch" style="background:${colorOf(id)}"></span>${esc(srcName(s, id))}</b><div class="lane"><div class="seg-bar" style="left:0;right:0;background:${colorOf(id)};opacity:.55;cursor:default">ISO file, untouched</div></div></div>`).join("")}
        <div class="track"><b>Program</b><div class="lane pgmlane" data-lane>${segs.map((g) => `<div class="seg-bar ${g.origin === "auto" ? "auto-seg" : ""} ${g.i === si.cut ? "sel" : ""}" data-seg="${g.i}" tabindex="0" role="button" aria-label="${esc(sceneName(s, g.scene))}, scene ${g.i + 1}, from ${fmtTime(g.at)}" style="left:${left(g.at)};width:${((g.end - g.at) / D) * 100}%;background:${colorOf(s.scenes.find((x) => x.id === g.scene)?.layers[0]?.source)}"><span data-no-i18n>${esc(sceneName(s, g.scene))}</span></div>`).join("")}
          ${segs.slice(1).map((g) => `<button class="cut" data-cut="${g.i}" style="left:${left(g.at)}" role="slider" aria-label="Cut ${g.i} at ${fmtTime(g.at)}" aria-valuemin="0" aria-valuemax="${D}" aria-valuenow="${g.at}" aria-valuetext="${(g.at / 1000).toFixed(1)} seconds"></button>`).join("")}</div></div>
      ${(ed.titles ?? []).length ? `<div class="track"><b>Titles</b><div class="lane" data-testid="title-lane">${ed.titles.map((t, i) => { const end = t.until ?? D; return `<div class="seg-bar ${si.title === i ? "sel" : ""}" tabindex="0" role="button" data-pick-title="${i}" style="left:${left(t.at)};width:${Math.max(0.5, ((end - t.at) / D) * 100)}%;background:var(--accent-2);color:var(--on-accent)" data-title="${i}" title="${esc(Object.values(t.values ?? {}).join(" · "))}" aria-label="Title ${esc(t.template)}: ${esc(Object.values(t.values ?? {}).join(", "))}, ${fmtTime(t.at)} to ${fmtTime(end)}"><span data-no-i18n>${esc(Object.values(t.values ?? {})[0] ?? t.template)}</span></div>`; }).join("")}</div></div>` : ""}</div>
      <p class="muted small">Drag a cut to move it, or focus it and use ← → (Shift for 1 s). Hatched scenes were chosen by the auto-director. The render uses the same compositor as live, so it looks identical.</p></div>
      <div class="grid cols2"><div class="card" data-testid="shot-panel"><h2>Scene ${si.cut + 1}</h2><div class="stack">
        ${ed.canSetShot === false ? `<div class="muted small" data-testid="shot-scene">Scene: <b data-no-i18n>${esc(sceneName(s, cur.scene))}</b></div>` : `<label class="f">Scene ${sel("Scene", s.scenes.filter((x) => x.id !== "standby").map((x) => [x.id, x.name, 1]), cur.scene, "data-shotpick")}</label>`}
        <label class="f">Starts at (seconds)<input type="number" step="0.1" min="0" value="${(cur.at / 1000).toFixed(1)}" data-cuttime ${cur.i === 0 && !ed.canTrim ? "disabled" : ""}></label>
        ${ed.canTrim && cur.i === segs.length - 1 ? `<label class="f">Program ends at (seconds)<input type="number" step="0.1" min="0" value="${(D / 1000).toFixed(1)}" data-trimout></label>` : ""}
        <div class="muted small"><span>Made by:</span> <span>${esc(cur.origin)}</span>${cur.origin === "auto" ? ` <span>(the auto-director)</span>` : ""}</div>
        <div class="row"><button class="btn small" data-act="edit_remove_cut" data-arg="${cur.i}" ${cur.i === 0 && !ed.canTrim ? "disabled" : ""}>Delete this cut</button><button class="btn small" data-splitshot>Split in the middle</button></div></div></div>
      ${(ed.editable !== false) ? titlePanel(s, ed, si) : `<div class="card"><div class="muted small" data-testid="edit-locked">Stop the recording to edit it here.</div></div>`}
      ${(ed.editable !== false) ? `<div class="card" data-testid="ripple-panel"><h2>Cut out a stretch</h2><div class="stack"><p class="muted small" style="margin:0">Removes the time between two points and closes the gap. Undo brings it back.</p>
        <div class="row"><label class="f small">From (s)<input type="number" step="0.1" min="0" value="0" data-rfrom style="width:90px"></label><label class="f small">To (s)<input type="number" step="0.1" min="0" value="1" data-rto style="width:90px"></label><button class="btn small" data-rdelete data-testid="ripple-delete">Cut it out</button></div></div></div>` : ""}
      <div class="card"><h2>Export</h2>${ed.exported ? `<pre data-testid="export-text" style="max-height:200px;overflow:auto;font-size:12px;margin:0;white-space:pre-wrap">${esc(ed.exported.text)}</pre><div class="row" style="margin-top:8px"><button class="btn small" data-savexp>Save ${ed.exported.format.toUpperCase()}</button></div>` : `<p class="muted small">Export the cuts to open the same edit in your video editor. The camera files are referenced, not copied.</p>`}</div></div></div>`;
  },
  mount(main, s, ctx) {
    const si = ctx.ui.selection, ed = s.edit, D = ed.duration, lane = main.querySelector("[data-lane]");
    main.querySelectorAll("[data-seg]").forEach((e) => { const pick = () => { si.cut = +e.dataset.seg; ctx.rerender(); }; e.addEventListener("click", pick); e.addEventListener("keydown", (k) => (k.key === "Enter" || k.key === " ") && (k.preventDefault(), pick())); });
    main.querySelectorAll("[data-pick-title]").forEach((e) => { const pick = () => { si.title = +e.dataset.pickTitle; ctx.rerender(); }; e.addEventListener("click", pick); e.addEventListener("keydown", (k) => (k.key === "Enter" || k.key === " ") && (k.preventDefault(), pick())); });
    const T = (ed.titles ?? [])[si.title], secs = (el) => Math.round(+el.value * 1000);
    main.querySelector("[data-tstart]")?.addEventListener("change", (e) => ctx.send("edit_title_move", { index: si.title, start: secs(e.target), end: secs(main.querySelector("[data-tend]")) }));
    main.querySelector("[data-tend]")?.addEventListener("change", (e) => ctx.send("edit_title_move", { index: si.title, start: secs(main.querySelector("[data-tstart]")), end: secs(e.target) }));
    main.querySelector("[data-tdelete]")?.addEventListener("click", () => { ctx.send("edit_title_delete", si.title); si.title = null; });
    main.querySelector("[data-taddgo]")?.addEventListener("click", () => { const at = secs(main.querySelector("[data-taddat]")); ctx.send("edit_title_add", { template: main.querySelector("[data-taddtpl]").value, values: { name: main.querySelector("[data-taddname]").value }, start: at, end: at + secs(main.querySelector("[data-taddlen]")) }); });
    // drag on the ruler to choose the stretch (the fields follow, and can be typed over)
    const ruler = main.querySelector("[data-ruler]"), sel = main.querySelector("[data-selrange]");
    ruler?.addEventListener("pointerdown", (e) => {
      if (e.target.closest("[data-removed]")) return;
      const box = ruler.getBoundingClientRect(), at = (ev) => Math.max(0, Math.min(D, ((ev.clientX - box.left) / box.width) * D)), a0 = at(e);
      ruler.setPointerCapture(e.pointerId);
      const move = (ev) => { const a = Math.min(a0, at(ev)), b = Math.max(a0, at(ev)); sel.hidden = false; sel.style.left = (a / D) * 100 + "%"; sel.style.width = ((b - a) / D) * 100 + "%"; const f = main.querySelector("[data-rfrom]"), t = main.querySelector("[data-rto]"); if (f && t) { f.value = (a / 1000).toFixed(1); t.value = (b / 1000).toFixed(1); } };
      const up = () => { ruler.removeEventListener("pointermove", move); ruler.removeEventListener("pointerup", up); };
      ruler.addEventListener("pointermove", move); ruler.addEventListener("pointerup", up); move(e);
    });
    main.querySelector("[data-rdelete]")?.addEventListener("click", () => ctx.send("edit_delete_range", { from: Math.round(+main.querySelector("[data-rfrom]").value * 1000), to: Math.round(+main.querySelector("[data-rto]").value * 1000) }));
    main.querySelector("[data-trimout]")?.addEventListener("change", (e) => ctx.send("edit_trim_out", { segment: ed.events.length - 1, at: secs(e.target) }));
    void T;
    main.querySelector("[data-shotpick]")?.addEventListener("change", (e) => ctx.send("edit_set_shot", { index: si.cut, scene: e.target.value }));
    main.querySelector("[data-cuttime]")?.addEventListener("change", (e) => ctx.send("edit_move_cut", { index: si.cut, at: Math.round(+e.target.value * 1000) }));
    main.querySelector("[data-splitshot]")?.addEventListener("click", () => { const a = ed.events[si.cut].at, b = ed.events[si.cut + 1]?.at ?? D; ctx.send("edit_add_cut", { at: Math.round((a + b) / 2), scene: ed.events[si.cut].scene }); });
    main.querySelector("[data-savexp]")?.addEventListener("click", () => { const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([ed.exported.text])); a.download = `snapeye-edit.${ed.exported.format === "edl" ? "edl" : "fcpxml"}`; a.click(); });
    main.querySelectorAll("[data-cut]").forEach((h) => {
      const i = +h.dataset.cut;
      const commit = (at, refocus) => ctx.send("edit_move_cut", { index: i, at: Math.round(at) }).then(() => { ctx.rerender(); if (refocus) document.querySelector(`[data-cut="${i}"]`)?.focus(); });
      h.addEventListener("keydown", (k) => { const d = { ArrowLeft: -1, ArrowRight: 1 }[k.key]; if (!d) return; k.preventDefault(); commit(ed.events[i].at + d * (k.shiftKey ? 1000 : 100), true); });
      h.addEventListener("pointerdown", (e) => {
        e.preventDefault(); h.setPointerCapture(e.pointerId); ctx.ui.dragging = true; const box = lane.getBoundingClientRect(); let at = ed.events[i].at;
        const move = (m) => { at = clamp(((m.clientX - box.left) / box.width) * D, (ed.events[i - 1].at) + 500, (ed.events[i + 1]?.at ?? D) - 500); h.style.left = (at / D) * 100 + "%"; };
        const up = () => { h.removeEventListener("pointermove", move); h.removeEventListener("pointerup", up); ctx.ui.dragging = false; commit(at); };
        h.addEventListener("pointermove", move); h.addEventListener("pointerup", up);
      });
    });
  },
};

/* ----------------------------------------------------------------- stream */
function vcamCard(s) {
  const V = s.vcam, m = V.mic, on = V.enabled && V.state === "serving", wait = V.approval && V.enabled;
  return `<div class="card" data-testid="vcam-card"><h2>Other outputs</h2><div class="stack">
    <div class="row between"><h3 class="h3" style="margin:0">Virtual camera</h3><span class="pill ${on ? "onair" : ""}" data-testid="vcam-light"><i></i>${wait ? "Waiting for approval" : on ? "In use" : "Off"}</span></div>
    <p class="muted small" style="margin:0" data-testid="vcam-status">${esc(V.capabilityText)}</p>
    ${switchRow(`Offer SnapEye as a camera${lockMark(s, "live")}`, !!V.enabled, "data-vcamon", { hint: "for meeting apps and browsers", disabled: !V.available })}
    ${V.available ? `<div class="row"><label class="row small muted">Sends ${sel("What it sends", [["program", "The program"], ["preview", "The preview"], ["layout", "A saved layout"], ["slides", "Slides only"]], V.source, "data-vcamsrc")}</label>${V.source === "layout" ? sel("Layout", s.layouts.map((l) => [l.id, l.name, l.custom]), V.layout, "data-vcamlayout") : ""}<label class="row small muted">Size ${sel("Size", V.formats, V.format, "data-vcamfmt")}</label></div>
    <div class="row"><label class="row small"><input type="checkbox" data-vcammirror ${V.mirror ? "checked" : ""}> Mirror</label><label class="row small"><input type="checkbox" data-vcamflip ${V.flip ? "checked" : ""}> Flip upside down</label></div>
    ${wait ? `<div class="banner info" style="margin:0" role="status" data-testid="vcam-approval">Your computer is waiting for you to approve the SnapEye camera extension in its settings.</div>` : ""}
    <h3 class="h3">Virtual microphone</h3>
    ${m.mode === "switch" ? `${switchRow(`Offer the program sound as a microphone${lockMark(s, "live")}`, !!m.on, "data-vmicon")}` : `<div class="small" data-testid="vmic-cable">${m.cable?.found ? `Found a virtual audio cable: <b data-no-i18n>${esc(m.cable.name)}</b>. Send SnapEye's sound to it, then pick it as the microphone in your meeting app.` : `<b>No virtual audio cable found.</b> ${esc(m.guidance)}`}</div>`}` : ""}</div></div>`;
}
views.stream = {
  render(s, ctx) {
    const r = s.recording, st = s.stream, b = s.backup;
    // Record and Go Live live under the picture, once. This panel shows their state and their settings.
    return `<div class="grid cols2">${s.streamOut ? streamCard(s, ctx) : `<div class="card" data-testid="stream-card"><h2>Streaming destinations <span class="pill ${st.live ? "onair" : ""}" data-testid="stream-pill"><i></i>${st.live ? "On air" : "Not streaming"}</span></h2><div class="stack">
      <label class="f">Service ${sel("Streaming service", [["youtube", "A streaming service"], ["custom", "RTMP or RTMPS server"]], st.service, 'data-change="stream_service"')}</label>
      <label class="f">Stream key <input type="password" autocomplete="off" data-streamkey placeholder="${st.keySet ? "Saved (never shown again)" : "Paste your stream key"}"></label>
      <div class="banner ${b.on ? "info" : ""}" data-testid="backup" style="margin:0"><span class="grow">Local backup: <b>${b.on ? "recording" : "idle"}</b> ${b.on ? `· <span data-backup></span>` : ""}<br><span class="muted small"><span data-no-i18n>${esc(b.path)}</span>. Going live always records a copy here too.</span></span></div></div></div>`}
    <div class="card" data-testid="record-card"><h2>Recording <span class="pill ${r.on ? "onair" : ""}" data-testid="rec-state"><i></i>${r.on ? "Recording" : r.phase === "preparing" ? "Starting…" : "Not recording"}</span></h2><div class="stack">
      <div class="timer" style="font-size:32px;font-weight:700;font-variant-numeric:tabular-nums" data-rectime>${r.on ? "" : "0:00"}</div>
      <p class="helpline" data-testid="outputs-where">${icon("info")}<span>Record and Go Live are under the picture.</span></p>
      <p class="muted small" style="margin:0">Records the program and every camera as its own file, plus the log of every switch, so the show can be edited afterwards.</p>
      ${r.on ? `<div class="small">Also saving: <span data-no-i18n>${r.isos.map((id) => esc(srcName(s, id))).join(", ")}</span></div>` : ""}</div></div>
    ${vcamCard(s)}</div>`;
  },
  mount(main, s, ctx) {
    mountStream(main, s, ctx);
    const vc = (sel2, ev, fn) => main.querySelector(sel2)?.addEventListener(ev, fn);
    vc("[data-vcamon]", "change", (e) => ctx.send("vcam_on", e.target.checked));
    vc("[data-vcamsrc]", "change", (e) => ctx.send("vcam_source", { source: e.target.value, layout: s.vcam.layout }));
    vc("[data-vcamlayout]", "change", (e) => ctx.send("vcam_source", { source: "layout", layout: e.target.value }));
    vc("[data-vcamfmt]", "change", (e) => ctx.send("vcam_format", e.target.value));
    vc("[data-vcammirror]", "change", (e) => ctx.send("vcam_mirror", e.target.checked));
    vc("[data-vcamflip]", "change", (e) => ctx.send("vcam_flip", e.target.checked));
    vc("[data-vmicon]", "change", (e) => ctx.send("vmic_on", e.target.checked));
    main.querySelector("[data-streamkey]")?.addEventListener("change", (e) => { ctx.send("stream_key", !!e.target.value); e.target.value = ""; });
    wire(main, ctx);
  },
};

/* --------------------------------------------------------------- live bits */
export function patchLive(root, s) {
  const q = (sel) => root.querySelectorAll(sel);
  const levels = Object.fromEntries([...s.mixer.channels, s.mixer.master].map((c) => [c.id, c.level]));
  q("[data-meter]").forEach((e) => (e.style.height = clamp(((levels[e.dataset.meter] + 60) / 60) * 100, 0, 100) + "%"));
  q("[data-talk]").forEach((e) => e.classList.toggle("talk", !!s.director.speaking[e.dataset.talk]));
  const sb = s.standby, now = s.clock;
  q("[data-count=pending]").forEach((e) => (e.textContent = sb.pending ? fmtSec(sb.pending.until - now) : ""));
  q("[data-bar=pending]").forEach((e) => (e.style.width = sb.pending ? clamp(100 - ((sb.pending.until - now) / sb.pending.total) * 100, 0, 100) + "%" : "0"));
  q("[data-count=undo]").forEach((e) => (e.textContent = fmtSec(sb.undoUntil - now)));
  q("[data-count=hold]").forEach((e) => (e.textContent = fmtSec(s.director.holdMs)));
  { const st = liveStats(s); q("[data-dest-stat]").forEach((e) => (e.textContent = st[e.dataset.deststat ?? e.dataset.destStat] ?? "")); }
  q("[data-rectime]").forEach((e) => (e.textContent = s.recording.on ? fmtTime(now - s.recording.startedAt) : e.textContent));
  q("[data-backup]").forEach((e) => (e.textContent = fmtBytes(s.backup.bytes)));
  for (const [id, c] of Object.entries(s.cleanup || {})) for (const [f, v] of Object.entries(c.features)) q(`[data-work="${id}:${f}"]`).forEach((e) => (e.style.width = Math.round(v.working * 100) + "%"));
  const pr = s.presentation;
  q("[data-count=aphold]").forEach((e) => (e.textContent = fmtSec(pr?.autopilot?.holdMs ?? 0)));
  q("[data-count=aundo]").forEach((e) => (e.textContent = fmtSec(Math.max(0, (pr?.autopilot?.undo?.until ?? 0) - now))));
  q('[data-testid="countdown"]').forEach((e) => { const on = pr?.countdownLeft != null; e.className = "pill" + (on ? " onair" : ""); e.innerHTML = "<i></i>" + (on ? fmtTime(pr.countdownLeft) : "no countdown"); });
  const cc = s.captions;
  q("[data-testid=caption-on-air]").forEach((e) => (e.textContent = cc.onAir));
  q("[data-cc=hearing]").forEach((e) => { e.textContent = cc.hearing || "(listening…)"; e.classList.toggle("prov", !cc.hearingFinal); });
  q("[data-cc=onair]").forEach((e) => (e.textContent = cc.onAir || "(nothing on screen)"));
  root.querySelector('[data-testid="hold"]')?.toggleAttribute("hidden", !(s.director.holdMs > 0));
}
