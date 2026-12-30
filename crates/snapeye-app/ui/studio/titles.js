// Titles and overlays (design/STUDIO-POLISH.md 2): one list of everything in the show, one editor for
// every kind, and one edit canvas. The canvas is the engine's own picture of the item being edited,
// laid over the on-air picture in a wide window and pinned at the top of the panel in a narrow one.
// Every change is drawn first from a local draft (the state item with the change applied) and then
// sent: text after 150 ms without typing and on blur or Return, sliders and colours on release.
import { esc, sel, chooseFile, icon, switchRow, openMenu } from "./ui-lib.js";
import { ANCHORS, boxRect, snapPlace, snapRect, box, inspector, layerName, SHADOW, OUTLINE } from "./designer.js";
import { KIND_LABEL, fieldLabel, fieldKeys, STYLED, MOVES, OUTPUTS, clockText, seconds, timeText } from "./overlays.js";

const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const WIDE = "(min-width: 761px)";
const GRID = ["top_left", "top_center", "top_right", null, "center", null, "bottom_left", "bottom_center", "bottom_right"];
const ANCHOR_NAME = Object.fromEntries(ANCHORS);
const GROUPS = [["text", "Text"], ["look", "Look"], ["position", "Position"], ["timing", "Timing"], ["layers", "Layers"]];
const KNOWN_FIELDS = new Set(["Title", "Subtitle", "Text", "Label", "Name", "Role", "Handle", "Comment", "Author"]);

/** Everything in the show, whatever its kind: designed titles first, then the other overlays. */
export function itemsOf(s) {
  const out = [];
  for (const o of s.designer?.designs ?? []) out.push({ id: o.id, name: o.name, kind: "design", on: !!o.on, design: true, o });
  for (const o of s.overlays?.items ?? []) out.push({ id: o.id, name: o.name, kind: o.kind, on: !!o.on, design: false, o });
  return out;
}
const groupsOf = (it) => GROUPS.filter(([g]) => (it.design ? true : g === "layers" ? false : g !== "text" || it.kind !== "image"));

// ---- the draft: what the person changed and the engine has not answered yet -------------------------
// patch and layers are in the form the presses take (overlay_edit / design_edit, design_layer_edit).
const ed = { id: null, patch: {}, layers: {}, sent: null, timer: 0, pos: null, playing: false, tick: 0, busy: false, next: null, lastKey: "", unavailable: false, noFont: false };
function resetEd(id) {
  clearTimeout(ed.timer); clearTimeout(ed.tick); Object.assign(ed, { id, patch: {}, layers: {}, sent: null, timer: 0, pos: null, playing: false, tick: 0, next: null, lastKey: "", unavailable: false, noFont: false });
  const old = canvas?.querySelector("[data-dpreview]"); if (old) old.hidden = true;   // never the last title's picture under another one
}
const join = (a, b) => {
  const out = { ...a };
  for (const [k, v] of Object.entries(b)) out[k] = v && typeof v === "object" && !Array.isArray(v) && out[k] && typeof out[k] === "object" ? { ...out[k], ...v } : v;
  return out;
};
const stamp = (it) => JSON.stringify(it.o.raw ?? it.o);
/** The changes not yet in the engine's state: the ones just sent (until the state moves) and the ones being made. */
function pending(it) {
  if (ed.sent && (stamp(it) !== ed.sent.stamp || Date.now() > ed.sent.until)) ed.sent = null;
  const patch = ed.sent ? join(ed.sent.patch, ed.patch) : ed.patch;
  const layers = { ...(ed.sent?.layers ?? {}) };
  for (const [id, p] of Object.entries(ed.layers)) layers[id] = { ...(layers[id] ?? {}), ...p };
  return { patch, layers };
}
/** What the inspector shows: the item's values with the pending changes applied. */
function valuesOf(it) {
  const o = it.o, { patch, layers } = pending(it);
  const anim = (k) => (it.design ? { kind: "fade", easing: "ease_in_out", duration_ms: 400, stagger_ms: 0, ...o.design[k] } : { kind: typeof o[k] === "string" ? o[k] : o[k]?.kind ?? "fade", duration_ms: o[k + "_ms"] ?? o[k]?.duration_ms ?? 400 });
  const v = join({
    name: o.name, fields: { ...(o.fields ?? {}) }, anchor: o.anchor ?? "bottom_left", x: o.x ?? null, y: o.y ?? null, margin_pct: o.margin_pct ?? 3, size_pct: o.size_pct ?? 40,
    opacity: o.opacity ?? 1, text_color: o.text_color ?? null, bg_color: o.bg_color ?? null, text_scale: o.text_scale ?? 1, anim_in: anim("anim_in"), anim_out: anim("anim_out"),
    hold_ms: o.hold_ms ?? 0, global: o.global ?? true, outputs: { ...(o.outputs ?? {}) }, countdown: o.countdown ? { ...o.countdown } : null, ticker: o.ticker ? { ...o.ticker } : null, image: o.image ?? null,
  }, patch);
  if ("anchor" in patch && !("x" in patch)) { v.x = null; v.y = null; }
  v.layers = it.design ? o.design.layers.map((l) => (layers[l.id] ? { ...l, ...layers[l.id] } : l)) : [];
  return v;
}
/** An overlay the fake engine (or an older host) gave without its state item: the same thing in the state item's form. */
const synth = (it) => {
  const o = it.o, a = (k) => ({ kind: typeof o[k] === "string" ? o[k] : o[k]?.kind ?? "fade", duration_ms: o[k + "_ms"] ?? o[k]?.duration_ms ?? 400 });
  return { kind: "overlay", id: o.id, name: o.name, overlay_kind: it.kind, fields: { ...(o.fields ?? {}) }, image: o.image ?? null, anchor: o.anchor ?? "bottom_left", margin_pct: o.margin_pct ?? 3, size_pct: o.size_pct ?? 40, opacity: o.opacity ?? 1,
    text_color: o.text_color ?? null, bg_color: o.bg_color ?? null, text_scale: o.text_scale ?? 1, anim_in: a("anim_in"), anim_out: a("anim_out"), hold_ms: o.hold_ms || null, outputs: o.outputs ?? null,
    countdown: o.countdown ? { ...o.countdown, duration_us: (o.countdown.duration_ms ?? 0) * 1000 } : null, ticker: o.ticker ?? null, design: o.design ?? null, x: o.x ?? null, y: o.y ?? null };
};
/** The item as the engine's preview takes it: its state item with the pending changes applied. */
export function draftOverlay(it) {
  const { patch, layers } = pending(it);
  const b = structuredClone(it.o.raw ?? synth(it));
  if (!b.overlay_kind) b.overlay_kind = it.kind;
  for (const [k, v] of Object.entries(patch)) {
    if (k === "fields" || k === "outputs" || k === "ticker") b[k] = { ...(b[k] ?? {}), ...v };
    else if (k === "countdown") { b.countdown = { ...(b.countdown ?? {}), ...v }; if (v.duration_ms != null) b.countdown.duration_us = v.duration_ms * 1000; }
    else if (k === "anim_in" || k === "anim_out") {
      // A designed title's movement is its design's (more kinds than the plain overlay field takes): the top-level field stays as the engine gave it.
      if (!b.design) b[k] = { kind: v.kind, duration_ms: v.duration_ms, duration_us: v.duration_ms * 1000 };
      else b.design[k] = { ...(b.design[k] ?? {}), kind: v.kind, easing: v.easing ?? "ease_in_out", duration_ms: v.duration_ms, stagger_ms: v.stagger_ms ?? 0, duration_us: v.duration_ms * 1000, stagger_us: (v.stagger_ms ?? 0) * 1000 };
    } else if (k === "hold_ms") { b.hold_ms = v; delete b.hold_us; }
    else b[k] = v;
  }
  if ("anchor" in patch && !("x" in patch)) { b.x = null; b.y = null; }
  if (b.design?.layers) b.design.layers = b.design.layers.map((l) => (layers[l.id] ? { ...l, ...layers[l.id] } : l));
  return b;
}

// ---- timing: where the scrubber is across entrance + time on air + exit -----------------------------
function spans(it, v) {
  const len = (a) => (a.kind === "none" || a.kind === "cut" ? 0 : (a.duration_ms ?? 0) + (it.design ? (a.stagger_ms ?? 0) * 3 : 0));
  const inMs = len(v.anim_in), outMs = len(v.anim_out), hold = v.hold_ms > 0 ? v.hold_ms : 2000;
  return { inMs, hold, outMs, total: inMs + hold + outMs };
}
function momentOf(it, v) {
  const t = spans(it, v), p = ed.pos == null ? t.inMs : clamp(ed.pos, 0, t.total);
  if (p < t.inMs) return { moment: "in", at_ms: Math.round(p) };
  if (p <= t.inMs + t.hold) return { moment: "hold", at_ms: Math.round(p - t.inMs) };
  return { moment: "out", at_ms: Math.round(p - t.inMs - t.hold) };
}

// ---- the edit canvas ---------------------------------------------------------------------------------
let canvas = null, host = null;
const current = (s) => (ed.id ? itemsOf(s).find((x) => x.id === ed.id) : null);
const insetsOf = (s) => {
  const safe = s.designer?.safe;
  return { inset: (safe?.options.find((x) => x.id === safe.current)?.inset_pct ?? 0) / 100, guide: (safe?.options.find((x) => x.id === "title")?.inset_pct ?? 5) / 100 };
};
function canvasEl(ctx) {
  if (canvas) return canvas;
  host = ctx;
  canvas = document.createElement("div");
  canvas.className = "editcanvas"; canvas.dataset.testid = "design-canvas";
  canvas.innerHTML = `<img data-dpreview alt="" hidden><span class="editbadge" data-testid="edit-preview-badge"><i aria-hidden="true"></i><span data-badge></span></span><div data-boxes></div>`;
  // Drag to move, the corner to resize. The title snaps to the nearest place; a layer snaps to the box.
  canvas.addEventListener("pointerdown", (ev) => {
    const el = ev.target.closest("[data-ddrag]"); if (!el) return;
    const s = ctx.engine.state(), it = s && current(s); if (!it?.design) return;
    ev.preventDefault();
    const what = el.dataset.ddrag, resizing = !!ev.target.dataset.dsize, size = canvas.getBoundingClientRect(), { inset, guide } = insetsOf(s);
    const start = { x: ev.clientX, y: ev.clientY, left: el.offsetLeft / size.width, top: el.offsetTop / size.height, w: el.offsetWidth / size.width, h: el.offsetHeight / size.height };
    const layer = ctx.ui.selection.layer;
    let now = start;
    ctx.ui.dragging = true;
    const placed = () => ({ ...it.o, ...valuesOf(it), design: it.o.design });
    const change = (snap) => {
      if (what === "box") {
        if (resizing) ed.patch.size_pct = Math.round(clamp(now.w * 100, 10, 100));
        else { delete ed.patch.anchor; delete ed.patch.x; delete ed.patch.y; Object.assign(ed.patch, snap ? snapPlace(placed(), inset, guide, now.left, now.top) : { x: Math.round(clamp(now.left, 0, 1) * 1000) / 1000, y: Math.round(clamp(now.top, 0, 1) * 1000) / 1000 }); }
      } else if (layer) {
        const r = boxRect(placed(), inset);
        ed.layers[layer] = { ...(ed.layers[layer] ?? {}), rect: snapRect({ x: (now.left - r.x) / r.w, y: (now.top - r.y) / r.h, w: now.w / r.w, h: now.h / r.h }, snap ? 0.03 : 0) };
      }
    };
    const move = (e) => {
      const dx = (e.clientX - start.x) / size.width, dy = (e.clientY - start.y) / size.height;
      now = resizing ? { ...start, w: Math.max(0.03, start.w + dx), h: Math.max(0.02, start.h + dy) } : { ...start, left: start.left + dx, top: start.top + dy };
      el.style.cssText = box({ x: now.left, y: now.top, w: now.w, h: now.h });
      change(false); draw(ctx.engine.state(), ctx);   // the picture follows the drag
    };
    const up = () => {
      window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); window.removeEventListener("pointercancel", up);
      ctx.ui.dragging = false;
      if (now === start) return;
      change(true); commit(ctx); syncCanvas(ctx.engine.state(), ctx);
    };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", up); window.addEventListener("pointercancel", up);
  });
  window.addEventListener("resize", () => { const s = ctx.engine.state(); if (s && ed.id) syncCanvas(s, ctx); });
  return canvas;
}
function paintBadge(it) {
  if (!canvas) return;
  const state = it.on ? "on" : ed.unavailable ? "none" : "off";
  const b = canvas.querySelector(".editbadge");
  if (b.dataset.state === state) return;
  b.dataset.state = state; b.classList.toggle("onair", it.on);
  b.querySelector("[data-badge]").textContent = it.on ? "On air" : ed.unavailable ? "Preview not available" : "Preview: not on air";
}
/** Ask the engine for the picture of the draft. One request at a time; the newest draft wins. */
function draw(s, ctx) {
  const it = s && current(s); if (!it || !canvas?.isConnected) return;
  const img = canvas.querySelector("[data-dpreview]");
  // On air: the program picture already contains it, so nothing is drawn a second time.
  if (it.on) { img.hidden = true; ed.lastKey = ""; ed.next = null; paintBadge(it); return; }
  if (!ctx.engine.preview) { ed.unavailable = true; img.hidden = true; paintBadge(it); return; }
  const v = valuesOf(it);
  const req = { overlay: draftOverlay(it), width: canvas.classList.contains("inpanel") ? 640 : 1280, bg: "none", safe_area: s.designer?.safe?.current ?? "off", ...momentOf(it, v) };
  const key = JSON.stringify(req); if (key === ed.lastKey) { paintBadge(it); return; }
  ed.lastKey = key; ed.next = req;
  if (!ed.busy) pump(ctx);
}
async function pump(ctx) {
  ed.busy = true;
  while (ed.next) {
    const req = ed.next, id = ed.id; ed.next = null;
    let png = null, failed = false;
    try { png = await ctx.engine.preview(req, (missing) => { ed.noFont = !!missing; }); } catch { failed = true; }
    if (ed.id !== id || !canvas) continue;
    const s = ctx.engine.state(), it = s && current(s); if (!it) continue;
    const img = canvas.querySelector("[data-dpreview]");
    ed.unavailable = failed || !png;
    if (!ed.unavailable && !it.on) { img.src = png; img.hidden = false; } else img.hidden = true;
    if (failed) ed.lastKey = "";
    paintBadge(it);
    const hint = document.querySelector("[data-dnofont]"); if (hint) hint.hidden = !ed.noFont;
  }
  ed.busy = false;
}
/** Put the one edit canvas where it belongs (or take it away), after every redraw of the page. */
export function syncCanvas(s, ctx) {
  const sel = ctx.ui.selection, it = sel.titleEdit ? itemsOf(s).find((x) => x.id === sel.titleEdit) : null;
  document.querySelectorAll(".pgmwrap.editing").forEach((w) => w.classList.remove("editing"));
  if (!it) {
    if (ed.id) { commit(ctx); resetEd(null); }
    sel.titleEdit = null; canvas?.remove();
    return;
  }
  if (ed.id !== it.id) { if (ed.id) commit(ctx); resetEd(it.id); }
  const el = canvasEl(ctx), wide = matchMedia(WIDE).matches;
  const home = wide ? document.querySelector("#stage .pgmwrap > .mon") : document.querySelector("#main");
  if (!home) { el.remove(); return; }
  if (el.classList.contains("inpanel") === wide) { el.classList.toggle("inpanel", !wide); ed.lastKey = ""; }
  if (wide) { if (el.parentElement !== home) home.append(el); home.closest(".pgmwrap")?.classList.add("editing"); }
  else if (home.firstElementChild !== el) home.prepend(el);
  // in the panel the canvas carries the program picture itself; on the stage the picture is already under it
  const live = el.querySelector("img.live");
  if (!wide && !live) { const i = document.createElement("img"); i.className = "live"; i.dataset.live = "program"; i.alt = ""; el.prepend(i); }
  if (wide && live) live.remove();
  if (!ctx.ui.dragging) {
    let boxes = "";
    if (it.design) {
      const v = valuesOf(it), { inset, guide } = insetsOf(s), r = boxRect({ ...it.o, ...v, design: it.o.design }, inset);
      const L = v.layers.find((l) => l.id === sel.layer);
      const sub = L ? { x: r.x + L.rect.x * r.w, y: r.y + L.rect.y * r.h, w: L.rect.w * r.w, h: L.rect.h * r.h } : null;
      boxes = `<div class="dsafe" style="${box({ x: guide, y: guide, w: 1 - 2 * guide, h: 1 - 2 * guide })}"></div>
        <div class="dbox" data-testid="design-box" data-ddrag="box" style="${box(r)}"><b class="dgrip" data-testid="design-grip" title="Move the title">✥</b><i data-dsize="box" aria-hidden="true"></i></div>
        ${sub ? `<div class="dsub" data-testid="design-layer-box" data-ddrag="layer" style="${box(sub)}"><i data-dsize="layer" aria-hidden="true"></i></div>` : ""}`;
    }
    const holder = el.querySelector("[data-boxes]");
    if (holder.dataset.html !== boxes) { holder.dataset.html = boxes; holder.innerHTML = boxes; }
  }
  paintBadge(it); draw(s, ctx);
}
export const editorOpen = (ctx) => !!ctx.ui.selection.titleEdit;
export function closeEditor(ctx) { if (!ctx.ui.selection.titleEdit) return false; ctx.ui.selection.titleEdit = null; ctx.rerender(); return true; }

// ---- sending ------------------------------------------------------------------------------------------
function commit(ctx) {
  clearTimeout(ed.timer); ed.timer = 0;
  const s = ctx.engine.state(), it = s && current(s);
  const p = ed.patch, layers = ed.layers; ed.patch = {}; ed.layers = {};
  if (!it) return;
  if (p.name !== undefined && !String(p.name).trim()) delete p.name;
  if (!Object.keys(p).length && !Object.keys(layers).length) return;
  const before = pending(it);
  ed.sent = { patch: join(before.patch, p), layers: { ...before.layers, ...layers }, stamp: stamp(it), until: Date.now() + 2000 };
  if (Object.keys(p).length) ctx.send(it.design ? "design_edit" : "overlay_edit", { id: it.id, ...p });
  for (const [layer, patch] of Object.entries(layers)) ctx.send("design_layer_edit", { id: it.id, layer, patch });
}
const later = (ctx) => { clearTimeout(ed.timer); ed.timer = setTimeout(() => commit(ctx), 150); };
function setPath(it, ctx, path, value) {
  const [a, b] = path.split(".");
  if (a === "layer") { const id = ctx.ui.selection.layer; if (id) ed.layers[id] = { ...(ed.layers[id] ?? {}), [b]: value }; return; }
  if (!b) { ed.patch[a] = value; return; }
  const v = valuesOf(it);
  const seed = a.startsWith("anim_") ? v[a] : a === "ticker" ? v.ticker ?? {} : a === "countdown" && (b === "duration_ms" || b === "hide_at_zero") ? { duration_ms: v.countdown?.duration_ms ?? 300000, hide_at_zero: !!v.countdown?.hide_at_zero } : {};
  ed.patch[a] = { ...seed, ...(ed.patch[a] ?? {}), [b]: value };
}
function read(i) {
  const t = i.dataset.et;
  if (i.type === "checkbox") { const c = i.checked; return t === "shadow" ? (c ? { ...SHADOW } : null) : t === "outline" ? (c ? { ...OUTLINE } : null) : t === "shrink" ? (c ? "shrink" : "none") : c; }
  const v = i.value;
  if (t === "num" || i.type === "range") return +v;
  if (t === "sec") return Math.round(Math.max(0, +v || 0) * 1000);
  if (t === "hold") return Math.round(Math.max(0, +v || 0) * 1000) || null;   // 0 is "Until hidden": the engine takes null
  if (t === "time") return seconds(v) * 1000;
  if (t === "lines") return v.split("\n").map((x) => x.trim()).filter(Boolean);
  if (t === "orNull") return v.trim() || null;
  return v;
}

// ---- what the panel shows ----------------------------------------------------------------------------
const pictures = new Map();   // preset thumbnails already drawn, so a redraw doesn't blank them
const showBtn = (it, testid) => `<button class="btn small ${it.on ? "onair" : ""}" data-tshow="${esc(it.id)}" data-testid="${testid}" aria-pressed="${it.on}" aria-description="${it.on ? "on air" : "off"}">${it.on ? "Hide" : "Show"}</button>`;

function listHtml(all, s) {
  const d = s.designer, O = s.overlays;
  const rows = all.map((it) => `<div class="trow" data-trow="${esc(it.id)}" data-testid="title-row-${esc(it.id)}"><i class="tdot ${it.on ? "on" : ""}" aria-hidden="true"></i>
      <span class="tname"><b data-no-i18n>${esc(it.name)}</b><span class="muted small">${KIND_LABEL[it.kind] ?? `<span data-no-i18n>${esc(it.kind)}</span>`}${it.o.global === false ? ` · <span data-no-i18n data-testid="title-stage-${esc(it.id)}">${esc((s.scenes ?? []).find((x) => x.id === it.o.scene)?.name ?? it.o.scene ?? "")}</span>` : ""}</span></span>
      <button class="btn small" data-tedit="${esc(it.id)}" data-testid="title-edit-${esc(it.id)}" title="Change the words, look and position">${icon("edit")}Edit</button>
      ${showBtn(it, `title-show-${esc(it.id)}`)}
      <button class="btn quiet icon" data-tmore="${esc(it.id)}" data-testid="title-more-${esc(it.id)}" aria-label="More" aria-haspopup="menu">${icon("more")}</button></div>`).join("");
  const chips = [
    ...(d?.presets ?? []).map((p) => `<span class="chipwrap"><button class="chip" data-tadd-design="${esc(p.id)}" data-testid="title-add-${esc(p.id)}"><img data-dthumb="${esc(p.id)}" alt=""${pictures.get(p.id) ? ` src="${pictures.get(p.id)}"` : ""}><span ${p.own ? "data-no-i18n" : ""}>${esc(p.name)}</span>${icon("plus")}</button>${p.own ? `<button class="btn quiet icon" data-tpreset="${esc(p.id)}" data-testid="title-preset-more-${esc(p.id)}" aria-label="More" aria-haspopup="menu">${icon("more")}</button>` : ""}</span>`),
    ...(O?.presets ?? []).map((p) => `<span class="chipwrap"><button class="chip plain" data-tadd-overlay="${esc(p.id)}" data-testid="title-add-${esc(p.id)}"><span>${esc(p.name)}</span>${icon("plus")}</button></span>`),
  ].join("");
  return `<div class="grid" data-testid="titles-list"><div class="card" data-testid="titles-in-show"><h2>In this show${all.some((x) => x.on) ? `<button class="btn quiet small" data-thideall data-testid="title-hide-all">Hide all</button>` : ""}</h2>
      ${all.length ? rows : `<p class="muted" data-testid="titles-none" style="margin:0">Nothing here yet. Add a title or an overlay below.</p>`}</div>
    <div class="card" data-testid="titles-add"><h2>Add a title or overlay</h2><div class="chips">${chips}</div></div></div>`;
}

const words = (label, path, value, extra = "") => `<label class="f">${label}<input type="text" data-e="${esc(path)}" value="${esc(value ?? "")}" data-no-i18n-value ${extra}></label>`;
function textGroup(it, v) {
  const o = it.o;
  if (it.design) return o.design.fields.length ? o.design.fields.map((f) => `<label class="f"><span ${KNOWN_FIELDS.has(f.label) ? "" : "data-no-i18n"}>${esc(f.label)}</span><input type="text" data-e="fields.${esc(f.id)}" data-dword="${esc(f.id)}" value="${esc(v.fields[f.id] ?? f.default)}" data-no-i18n-value></label>`).join("") : `<p class="muted small" style="margin:0">This title has no words to retype. Select a layer under Look to change it.</p>`;
  let more = fieldKeys({ kind: it.kind, fields: v.fields }).map((k) => words(fieldLabel(k, it.kind), "fields." + k, v.fields[k])).join("");
  if (it.kind === "ticker") more += `<label class="f">Items, one per line<textarea rows="4" data-e="ticker.items" data-et="lines">${esc((v.ticker?.items ?? []).join("\n"))}</textarea></label>`;
  if (it.kind === "countdown") more += `<label class="f">Time (minutes:seconds)<input type="text" inputmode="numeric" value="${timeText(v.countdown?.duration_ms ?? 300000)}" data-e="countdown.duration_ms" data-et="time" style="width:90px" data-no-i18n-value></label>
    <label class="f">Words shown at zero<input type="text" data-e="countdown.zero_text" data-et="orNull" value="${esc(v.countdown?.zero_text ?? "")}" data-no-i18n-value></label>`;
  return more;
}
function lookGroup(it, v, s, ctx) {
  if (it.design) {
    const L = v.layers.find((l) => l.id === ctx.ui.selection.layer) ?? null;
    return `<div class="f"><span class="muted small">Select a layer to style</span><div class="chips" data-testid="design-layer-chips">${[...v.layers].reverse().map((l) => `<button class="dchip" data-dlayer="${esc(l.id)}" aria-pressed="${l.id === L?.id}">${layerName(l)}</button>`).join("")}</div></div>${inspector({ ...it.o, design: { ...it.o.design, layers: v.layers } }, L, s.designer)}`;
  }
  if (it.kind === "image") return `<div class="row"><button class="btn small" data-opick data-testid="overlay-pick-image">Choose a picture</button><span class="small muted" data-no-i18n>${esc(String(v.image ?? "").split(/[\\/]/).pop())}</span></div>`;
  if (!STYLED.includes(it.kind)) return `<p class="muted small" style="margin:0">This overlay has no colours to change.</p>`;
  return `<div class="edgroup" data-testid="overlay-style"><div class="frow"><label class="f">Text colour <input type="color" value="${v.text_color ?? "#ffffff"}" data-e="text_color"></label>
    <label class="f">Background colour <input type="color" value="${v.bg_color ?? "#14182e"}" data-e="bg_color"></label></div>
    <label class="f">Text size <input type="range" min="0.5" max="2" step="0.05" value="${v.text_scale ?? 1}" data-e="text_scale"></label>
    <div><button class="btn small quiet" data-tlookreset data-testid="overlay-look-reset" ${v.text_color || v.bg_color || (v.text_scale ?? 1) !== 1 ? "" : "disabled"}>Reset look</button></div></div>`;
}
function positionGroup(it, v) {
  const free = v.x != null && v.y != null;
  return `<div class="f"><span class="muted small">Position</span><div class="anchors" role="radiogroup" aria-label="Position" data-testid="title-anchors">${GRID.map((a) => (a ? `<button type="button" role="radio" aria-checked="${!free && a === v.anchor}" data-anchor="${a}" aria-label="${ANCHOR_NAME[a]}" title="${ANCHOR_NAME[a]}"></button>` : "<i></i>")).join("")}</div></div>
    ${it.design ? `<p class="muted small" style="margin:0">${free ? "Placed by hand. Pick a corner to snap it back." : "Drag the title on the picture to place it anywhere."}</p>` : ""}
    <label class="f">Size <input type="range" min="${it.design ? 10 : 5}" max="100" step="1" value="${v.size_pct}" data-e="size_pct"></label>
    <label class="f">Distance from the edge <input type="range" min="0" max="20" step="0.5" value="${v.margin_pct}" data-e="margin_pct"></label>
    <label class="f">Opacity <input type="range" min="0.1" max="1" step="0.05" value="${v.opacity}" data-e="opacity"></label>
    ${switchRow("Show on every stage", v.global !== false, 'data-e="global" data-testid="title-every-stage"', { hint: "Off keeps it with the scene it was added to." })}
    <fieldset class="outs" data-testid="title-outputs"><legend class="muted small">Shows on</legend><div class="outgrid">${OUTPUTS.map(([k, l]) => switchRow(l, v.outputs?.[k] !== false, `data-e="outputs.${k}"`)).join("")}</div></fieldset>`;
}
function timingGroup(it, v, s) {
  const d = s.designer;
  const moves = it.design ? (d?.anims ?? []).map((x) => [x.id, x.label]) : MOVES;
  const secs = (ms) => Math.round((ms ?? 0) / 10) / 100;
  const anim = (title, key) => {
    const a = v[key], still = a.kind === "none" || a.kind === "cut";
    return `<fieldset class="danim" data-testid="title-${key === "anim_in" ? "in" : "out"}"><legend>${title}</legend><div class="frow"><label class="f">Movement ${sel(title, moves, a.kind, `data-e="${key}.kind"`)}</label>
      ${still ? "" : `<label class="f">Length in seconds <input type="number" min="0" max="5" step="0.05" value="${secs(a.duration_ms)}" data-e="${key}.duration_ms" data-et="sec" style="width:90px"></label>`}</div>
      ${it.design && !still ? `<div class="frow"><label class="f">Speed curve ${sel(title + " speed curve", (d?.easings ?? []).map((x) => [x.id, x.label]), a.easing ?? "ease_in_out", `data-e="${key}.easing"`)}</label>
        <label class="f">One after another <input type="number" min="0" max="2" step="0.01" value="${secs(a.stagger_ms)}" data-e="${key}.stagger_ms" data-et="sec" style="width:90px" aria-description="Seconds between one layer and the next"></label></div>` : ""}</fieldset>`;
  };
  let more = `${anim("Coming in", "anim_in")}${anim("Going out", "anim_out")}
    <label class="f">Time on air <span class="frow"><input type="number" min="0" max="3600" step="1" value="${Math.round((v.hold_ms ?? 0) / 1000)}" data-e="hold_ms" data-et="hold" style="width:90px" data-testid="title-hold" aria-description="Seconds. 0 keeps it up until you hide it."><span class="val" data-testid="title-hold-words">${v.hold_ms > 0 ? "seconds" : "Until hidden"}</span></span></label>`;
  if (it.kind === "ticker") more += `<label class="f">Speed <input type="range" min="2" max="40" step="1" value="${v.ticker?.speed_pct ?? 12}" data-e="ticker.speed_pct"></label>
    <label class="f">Direction ${sel("Direction", [["left", "Right to left"], ["right", "Left to right"]], v.ticker?.direction ?? "left", 'data-e="ticker.direction"')}</label>`;
  if (it.kind === "countdown") {
    const c = it.o.clock;
    more += `${switchRow("Hide when it reaches zero", !!v.countdown?.hide_at_zero, 'data-e="countdown.hide_at_zero" data-testid="countdown-hide-zero"')}
      ${switchRow("Start counting only when I press Start", !!v.countdown?.manual_start, 'data-e="countdown.manual_start" data-testid="countdown-manual"')}
      <div class="row" data-testid="countdown-clock"><b data-no-i18n data-testid="countdown-left">${clockText(c)}</b><span class="muted small">${c?.paused ? "Paused" : c?.at_zero ? "At zero" : c?.running ? "Running" : "Stopped"}</span>
        <button class="btn small" data-tclock="${c?.running ? "countdown_pause" : "countdown_start"}" data-testid="countdown-startpause">${c?.running ? "Pause" : "Start"}</button><button class="btn small" data-tclock="countdown_reset" data-testid="countdown-reset">Reset</button></div>
      <p class="muted small" style="margin:0">Starts counting when you show it, unless it waits for Start. Hide it to reset.</p>`;
  }
  return more;
}
function layersGroup(it, v, s, ctx) {
  const d = s.designer, cur = ctx.ui.selection.layer;
  return `<div class="stack" data-testid="design-layers">${[...v.layers].reverse().map((l) => `<div class="row between"><button class="dchip" data-dlayer="${esc(l.id)}" aria-pressed="${l.id === cur}">${layerName(l)}</button>
      <span class="row"><button class="btn quiet icon" data-dmove="${esc(l.id)}" data-by="1" aria-label="Bring forward" title="Bring forward">${icon("up")}</button><button class="btn quiet icon" data-dmove="${esc(l.id)}" data-by="-1" aria-label="Send back" title="Send back">${icon("down")}</button><button class="btn quiet icon destructive" data-ddrop="${esc(l.id)}" aria-label="Remove layer" title="Remove layer">${icon("trash")}</button></span></div>`).join("")}
    <div class="row" data-testid="design-add-part">${(d?.layerKinds ?? []).map((k) => `<button class="btn small" data-dkind="${esc(k.id)}">Add ${esc(k.label.toLowerCase())}</button>`).join("")}</div></div>`;
}

function editorHtml(it, s, ctx) {
  const sel_ = ctx.ui.selection, v = valuesOf(it), groups = groupsOf(it);
  if (!groups.some(([g]) => g === sel_.titleGroup)) sel_.titleGroup = groups[0][0];
  const g = sel_.titleGroup, t = spans(it, v);
  const body = g === "text" ? textGroup(it, v) : g === "look" ? lookGroup(it, v, s, ctx) : g === "position" ? positionGroup(it, v) : g === "timing" ? timingGroup(it, v, s) : layersGroup(it, v, s, ctx);
  return `<div class="editor" data-testid="title-editor" data-editor="${esc(it.id)}">
    <div class="edhead"><button class="btn quiet" data-tdone data-testid="title-done">${icon("back")}Done</button>
      <input type="text" maxlength="60" data-e="name" aria-label="Name" value="${esc(v.name)}" data-no-i18n-value data-testid="title-name">${showBtn(it, "title-show")}</div>
    ${it.on ? `<div class="livenote" role="status" data-testid="title-live-note"><span>On air now: changes show to viewers as you make them.</span><button class="btn small" data-tshow="${esc(it.id)}" data-testid="title-live-hide">Hide</button></div>` : ""}
    <div class="playrow"><button class="btn quiet icon" data-tplay data-testid="title-play" aria-pressed="${ed.playing}" aria-label="Play the entrance, time on air and exit" title="Play the entrance, time on air and exit">${icon(ed.playing ? "pause" : "play")}</button>
      <input type="range" min="0" max="${t.total}" step="10" value="${ed.pos == null ? t.inMs : Math.round(ed.pos)}" data-tscrub data-testid="title-scrub" aria-label="Preview position"></div>
    <p class="muted small" role="status" data-dnofont data-testid="design-no-font" ${ed.noFont ? "" : "hidden"}>This computer has no Chinese, Japanese or Korean font, so those letters stay blank. Install a font for those languages, then restart SnapEye.</p>
    <div class="edtabs" role="tablist" aria-label="Options">${groups.map(([k, l]) => `<button class="tab small" role="tab" data-tgroup="${k}" data-testid="title-group-${k}" aria-selected="${k === g}">${l}</button>`).join("")}</div>
    <div class="edgroup" role="tabpanel" data-testid="title-group">${body}</div>
    <div class="edfoot">${it.design ? `<span class="row"><input type="text" maxlength="40" data-dsavename aria-label="Preset name" placeholder="Preset name" data-no-i18n-value style="width:10rem"><button class="btn quiet" data-dsave data-testid="title-save-preset">Save as my preset</button></span>` : "<span></span>"}
      <button class="btn destructive" data-tdelete data-testid="title-editor-delete">Delete…</button></div></div>`;
}

export const titlesView = {
  render(s, ctx) {
    if (!s.designer && !s.overlays) return `<div class="card"><div class="empty">This engine has no title designer.</div></div>`;
    const sel_ = ctx.ui.selection, all = itemsOf(s);
    const it = sel_.titleEdit ? all.find((x) => x.id === sel_.titleEdit) : null;
    if (sel_.titleEdit && !it) sel_.titleEdit = null;
    if (!it) return listHtml(all, s);
    if (ed.id !== it.id) { if (ed.id) commit(ctx); resetEd(it.id); }
    return editorHtml(it, s, ctx);
  },
  mount(main, s, ctx) {
    const sel_ = ctx.ui.selection, send = ctx.send, all = itemsOf(s);
    const q = (x) => main.querySelector(x), each = (x, f) => main.querySelectorAll(x).forEach(f);
    const remove = async (it) => {
      if (!(await ctx.ask('Delete "{1}"?', it.name, it.on ? "It is on air. Deleting it takes it off air." : "", "Delete"))) return;
      if (sel_.titleEdit === it.id) { resetEd(null); sel_.titleEdit = null; }
      send(it.design ? "design_delete" : "overlay_delete", { id: it.id });
    };
    each("[data-tshow]", (b) => (b.onclick = () => { const it = all.find((x) => x.id === b.dataset.tshow); if (it) send(it.on ? "overlay_hide" : "overlay_show", { id: it.id }); }));
    const it = sel_.titleEdit ? all.find((x) => x.id === sel_.titleEdit) : null;
    if (!it) {
      each("[data-tedit]", (b) => (b.onclick = () => { sel_.titleEdit = b.dataset.tedit; sel_.titleGroup = null; sel_.layer = null; ctx.rerender(); }));
      const open = (id) => { sel_.titleEdit = id; sel_.titleGroup = null; sel_.layer = null; };
      // A copy of a designed title, with the presses there already are: its look is saved as a preset of the
      // person's own, a new title is made from that preset with the same words, place, opacity, time on air and
      // outputs, and the preset is removed again.
      const duplicate = async (x) => {
        const before = new Set(s.designer.presets.map((p) => p.id)), name = `${x.name} copy`, o = x.o;
        await send("design_save_preset", { id: x.id, name });
        const made = ctx.engine.state()?.designer?.presets.find((p) => !before.has(p.id)); if (!made) return;
        let n = 1; while (all.some((y) => y.id === "title-" + n)) n++; const id = "title-" + n;
        await send("design_add", { preset: made.id, id, name, fields: { ...(o.fields ?? {}) }, ...(o.x != null && o.y != null ? { x: o.x, y: o.y } : { anchor: o.anchor ?? "bottom_left" }), margin_pct: o.margin_pct ?? 3, size_pct: o.size_pct ?? 40,
          ...(o.opacity != null ? { opacity: o.opacity } : {}), ...(o.hold_ms != null ? { hold_ms: o.hold_ms } : {}), ...(o.outputs ? { outputs: { ...o.outputs } } : {}) });
        await send("design_delete_preset", { preset: made.id });   // the preset was only the carrier: no stray saved design is left in the Add list
        if (itemsOf(ctx.engine.state()).some((y) => y.id === id)) { open(id); ctx.rerender(); }
      };
      each("[data-tmore]", (b) => (b.onclick = () => { const x = all.find((y) => y.id === b.dataset.tmore); if (x) openMenu(b, [{ id: "edit", label: "Edit", run: () => { open(x.id); ctx.rerender(); } }, ...(x.design ? [{ id: "duplicate", label: "Duplicate", run: () => duplicate(x) }] : []), { id: "delete", label: "Delete…", destructive: true, run: () => remove(x) }]); }));
      const hide = q("[data-thideall]"); if (hide) hide.onclick = () => send("overlay_hide", {});
      each("[data-tadd-design]", (b) => (b.onclick = async () => { let n = 1; while (all.some((x) => x.id === "title-" + n)) n++; const id = "title-" + n; await send("design_add", { preset: b.dataset.taddDesign, id }); if (itemsOf(ctx.engine.state()).some((x) => x.id === id)) { open(id); ctx.rerender(); } }));
      each("[data-tadd-overlay]", (b) => (b.onclick = async () => { const preset = b.dataset.taddOverlay; let n = 1; while (all.some((x) => x.id === `${preset}-${n}`)) n++; const id = `${preset}-${n}`; await send("overlay_add", { preset, id }); if (itemsOf(ctx.engine.state()).some((x) => x.id === id)) { open(id); ctx.rerender(); } }));
      each("[data-tpreset]", (b) => (b.onclick = () => { const p = s.designer.presets.find((x) => x.id === b.dataset.tpreset); if (p) openMenu(b, [{ id: "delete-preset", label: "Delete this preset", destructive: true, run: async () => { if (await ctx.ask('Delete "{1}"?', p.name, "", "Delete")) send("design_delete_preset", { preset: p.id }); } }]); }));
      each("[data-dthumb]", (img) => {
        const id = img.dataset.dthumb; if (pictures.has(id)) return;
        pictures.set(id, "");   // asked for once
        const p = s.designer.presets.find((x) => x.id === id);
        Promise.resolve(ctx.engine.preview?.(p?.thumbnail ?? { preset: id, width: 320 })).then((png) => { if (!png) return pictures.delete(id); pictures.set(id, png); document.querySelectorAll(`img[data-dthumb="${CSS.escape(id)}"]`).forEach((i) => { i.src = png; }); }, () => pictures.delete(id));
      });
      return;
    }
    // ---- the editor
    const redraw = () => draw(ctx.engine.state(), ctx);
    q("[data-tdone]").onclick = () => { commit(ctx); sel_.titleEdit = null; ctx.rerender(); };
    q("[data-tdelete]").onclick = () => remove(it);
    each("[data-tgroup]", (b) => (b.onclick = () => { sel_.titleGroup = b.dataset.tgroup; ctx.rerender(); }));
    each("[data-e]", (i) => {
      const typed = i.tagName === "TEXTAREA" || (i.tagName === "INPUT" && (i.type === "text" || i.type === "number"));
      const apply = () => { const now = current(ctx.engine.state()); if (!now) return false; setPath(now, ctx, i.dataset.e, read(i)); redraw(); return true; };
      if (typed) {
        i.oninput = () => { if (apply()) later(ctx); };
        i.onchange = () => { if (apply()) commit(ctx); };
        if (i.tagName === "INPUT") i.onkeydown = (e) => { if (e.key === "Enter") { e.preventDefault(); if (apply()) commit(ctx); } };
      } else if (i.type === "range" || i.type === "color") { i.oninput = apply; i.onchange = () => { if (apply()) commit(ctx); }; }
      else i.onchange = () => { if (apply()) { commit(ctx); ctx.rerender(); } };
    });
    each("[data-anchor]", (b) => (b.onclick = () => { delete ed.patch.x; delete ed.patch.y; ed.patch.anchor = b.dataset.anchor; commit(ctx); ctx.rerender(); }));
    const reset = q("[data-tlookreset]"); if (reset) reset.onclick = () => { Object.assign(ed.patch, { text_color: null, bg_color: null, text_scale: null }); commit(ctx); ctx.rerender(); };
    each("[data-tclock]", (b) => (b.onclick = () => send(b.dataset.tclock, { id: it.id })));
    const pick = q("[data-opick]"); if (pick) pick.onclick = async () => { try { const [p] = (await chooseFile("image")) ?? []; if (p) { ed.patch.image = p; commit(ctx); ctx.rerender(); } } catch (e) { ctx.fail(e); } };
    // play and scrub: they move the edit canvas only
    const stop = () => { clearTimeout(ed.tick); ed.playing = false; ed.pos = null; };
    q("[data-tscrub]").oninput = (e) => { clearTimeout(ed.tick); ed.playing = false; ed.pos = +e.target.value; redraw(); };
    q("[data-tplay]").onclick = () => {
      if (ed.playing) { stop(); ctx.rerender(); return; }
      const now = current(ctx.engine.state()); if (!now) return;
      const total = spans(now, valuesOf(now)).total, t0 = performance.now(), id = ed.id;
      ed.playing = true; ed.pos = 0;
      const step = () => {
        if (!ed.playing || ed.id !== id) return;
        ed.pos = Math.min(total, performance.now() - t0);
        const bar = document.querySelector("[data-tscrub]"); if (bar) bar.value = String(Math.round(ed.pos));
        redraw();
        if (ed.pos >= total) { stop(); ctx.rerender(); } else ed.tick = setTimeout(step, 66);
      };
      ctx.rerender(); step();
    };
    if (!it.design) return;
    // ---- designed titles: layers, their look, and "save as my preset"
    const d = s.designer, o = it.o;
    each("[data-dlayer]", (b) => (b.onclick = () => { commit(ctx); sel_.layer = sel_.layer === b.dataset.dlayer && sel_.titleGroup !== "layers" ? null : b.dataset.dlayer; if (sel_.titleGroup === "layers") sel_.titleGroup = "look"; ctx.rerender(); }));
    const layer = () => valuesOf(current(ctx.engine.state()) ?? it).layers.find((l) => l.id === sel_.layer);
    const patch = (p) => { if (!sel_.layer) return; ed.layers[sel_.layer] = { ...(ed.layers[sel_.layer] ?? {}), ...p }; redraw(); };
    const colors = () => [...main.querySelectorAll("[data-dcolor]")].map((i) => i.value);
    const fillOf = () => { const c = colors(), L = layer(); return L?.fill?.kind === "gradient" ? { kind: "gradient", angle: L.fill.angle ?? 90, stops: [[0, c[0]], [1, c[1] ?? c[0]]] } : { kind: "solid", color: c[0] }; };
    const fill = q("[data-dfill]"); if (fill) fill.onchange = () => { const c = colors(); patch({ fill: fill.value === "solid" ? { kind: "solid", color: c[0] } : { kind: "gradient", angle: 90, stops: [[0, c[0]], [1, c[1] ?? "#2dd4bf"]] } }); commit(ctx); ctx.rerender(); };
    each("[data-dcolor]", (i) => { i.oninput = () => patch({ fill: fillOf() }); i.onchange = () => { patch({ fill: fillOf() }); commit(ctx); }; });
    const image = q("[data-dpickimage]"); if (image) image.onclick = async () => { try { const paths = await chooseFile("image"); if (paths?.length) { patch({ path: paths[0] }); commit(ctx); ctx.rerender(); } } catch (e) { ctx.fail(e); } };
    each("[data-dkind]", (b) => (b.onclick = async () => {
      const k = d.layerKinds.find((x) => x.id === b.dataset.dkind), L = structuredClone(k.layer);
      try { if (L.type === "image") { const paths = await chooseFile("image"); if (!paths?.length) return; L.path = paths[0]; } } catch (e) { return ctx.fail(e); }
      const before = new Set(o.design.layers.map((x) => x.id));
      await send("design_layer_add", { id: o.id, layer: L });
      const now = ctx.engine.state()?.designer?.designs.find((x) => x.id === o.id);
      const added = now?.design.layers.find((x) => !before.has(x.id)); if (added) { sel_.layer = added.id; ctx.rerender(); }
    }));
    each("[data-dmove]", (b) => (b.onclick = () => { const at = o.design.layers.findIndex((l) => l.id === b.dataset.dmove); send("design_layer_move", { id: o.id, layer: b.dataset.dmove, to: clamp(at + +b.dataset.by, 0, o.design.layers.length - 1) }); }));
    each("[data-ddrop]", (b) => (b.onclick = () => { if (sel_.layer === b.dataset.ddrop) sel_.layer = null; delete ed.layers[b.dataset.ddrop]; send("design_layer_delete", { id: o.id, layer: b.dataset.ddrop }); }));
    const save = q("[data-dsave]"); if (save) save.onclick = () => { const name = q("[data-dsavename]").value.trim(); if (name) { send("design_save_preset", { id: o.id, name }); q("[data-dsavename]").value = ""; } else q("[data-dsavename]").focus(); };
  },
};
