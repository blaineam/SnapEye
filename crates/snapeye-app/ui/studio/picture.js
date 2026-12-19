// Effects › Picture: frame one source on its own live picture (design/STUDIO-EFFECTS.md). Three zones,
// the same on every platform: the sources as picture tiles, a stage with the picture and a crop box drawn
// on it (the picture is the control), and the tools (Rotate left, Rotate right, Mirror, Original, the
// Straighten dial, "Used in" and Reset). A turn, mirror or crop follows the source into every scene,
// preview and recording (STUDIO-PROTOCOL.md "Turning, mirroring and cropping a source").
// The handles sit on the sides of the source and are named as they are seen; a drag is mapped back
// through the turn and the mirror (picture-maths.js), so the handle under the finger moves with it.
import { esc } from "./ui-lib.js";
import * as M from "./picture-maths.js";

const svg = (d) => `<svg class="ic" viewBox="0 0 24 24" aria-hidden="true">${d}</svg>`;
const G = {
  left: '<path d="M4 4v5h5"/><path d="M4.6 9A8 8 0 1 1 6 16.5"/>',
  right: '<path d="M20 4v5h-5"/><path d="M19.4 9A8 8 0 1 0 18 16.5"/>',
  mirror: '<path d="M12 3v18" stroke-dasharray="2 2"/><path d="M9 7L3 17h6z"/><path d="M15 7l6 10h-6z"/>',
  eye: '<path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
  reset: '<path d="M4 4v5h5"/><path d="M4.6 9A8 8 0 1 1 4 13"/>',
  framed: '<path d="M7 3v14h14"/><path d="M3 7h14v14"/>',
  none: '<path d="M3 3l18 18"/><path d="M15 15v1a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h1m4 0h3a2 2 0 0 1 2 2v3l5-3v10"/>',
  camera: '<rect x="3" y="6" width="13" height="12" rx="2"/><path d="M16 10l5-3v10l-5-3"/>',
  phone: '<rect x="7" y="3" width="10" height="18" rx="2"/><path d="M11 18h2"/>',
  ndi: '<circle cx="12" cy="12" r="2"/><path d="M8 8a5.6 5.6 0 0 0 0 8M16 8a5.6 5.6 0 0 1 0 8M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14"/>',
  screen: '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>',
  window: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18"/>',
  image: '<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="M21 17l-5-5-9 8"/>',
  media: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 4v16M17 4v16M3 9h4M3 15h4M17 9h4M17 15h4"/>',
};
const glyph = (kind) => svg(G[kind] ?? G.camera);
const pct = (v) => Math.round((v ?? 0) * 100);
const r4 = (v) => Math.round(v * 10000) / 10000;
const OPP = { left: "right", right: "left", top: "bottom", bottom: "top" };

// What the panel remembers between redraws (there is one such panel on the page).
let draft = null;               // {id, turn, mirror, crop, until}: what the stage shows until the engine agrees
let live = null;                // a drag of a handle or of the dial is under way
let original = null;            // the source id while Original is on
let gone = null;                // {name, until}: the chosen source went away
const shownAngle = new Map();   // id -> the angle last drawn, unwrapped, so a turn animates the short way
const aspects = new Map();      // id -> width / height of the source's own picture
let ticker = 0, observer = null;
// A drag's presses: at most one in flight, the newest value next (about ten a second). One queue for the
// page, so a value still waiting from a drag is dropped when a button is pressed or the source changes
// (it would otherwise land after the press and undo it).
let busy = false, queued = null;
function pump() {
  if (busy || !queued) return;
  busy = true; const { ctx, arg } = queued; queued = null;
  Promise.all([ctx.send("source_orient", arg), new Promise((r) => setTimeout(r, 100))]).finally(() => { busy = false; pump(); });
}

const turnGap = (a, b) => Math.abs(((((a - b) % 360) + 540) % 360) - 180);
const agrees = (d, o) => turnGap(d.turn, o.turn) < 1e-3 && !!d.mirror === !!o.mirror && M.SIDES.every((k) => Math.abs((d.crop[k] ?? 0) - (o.crop[k] ?? 0)) < 5e-4);
/** The engine's item, or the draft while the engine has not caught up with it (at most a second). */
function effective(o) {
  if (draft?.id !== o.id) return o;
  if (!live && (agrees(draft, o) || Date.now() > draft.until)) { draft = null; return o; }
  return { ...o, turn: draft.turn, mirror: draft.mirror, crop: { ...draft.crop } };
}
const thumbKey = (p) => (typeof p.adjustable === "boolean" ? "source:" : "") + p.id;  // an older engine has only the bare id
const uriOf = (ctx, p) => ctx.engine.thumb?.(thumbKey(p)) ?? null;
const vars = (c) => ({ "--cl": c.left, "--ct": c.top, "--cr": c.right, "--cb": c.bottom });
const varText = (c) => Object.entries(vars(c)).map(([k, v]) => `${k}:${(v * 100).toFixed(3)}%`).join(";");
const readout = (o) => { const k = M.seenKept(o.crop, o.turn); return `Keeps ${k.w}% wide, ${k.h}% high`; };

/** "Used in Wide, Close-up and Side" (at most three names, then "and N more"), or "Not in any scene yet". */
function usedIn(o) {
  const names = (o.scenes ?? []).map((x) => x.name);
  if (!names.length) return `<span class="fx-used muted" data-testid="picture-used">Not in any scene yet</span>`;
  let list = names.slice(0, 3).join(", ");
  try { if (names.length <= 3) list = new Intl.ListFormat(document.documentElement.lang || "en", { type: "conjunction" }).format(names); } catch { /* an old browser: commas */ }
  return names.length <= 3
    ? `<span class="fx-used muted" data-testid="picture-used">Used in <span data-no-i18n>${esc(list)}</span></span>`
    : `<span class="fx-used muted" data-testid="picture-used">Used in <span data-no-i18n>${esc(list)}</span> and <span data-no-i18n>${names.length - 3}</span> more</span>`;
}

function tile(p, chosen, ctx) {
  const uri = uriOf(ctx, p), framed = !M.atDefaults(p);
  return `<button class="fx-tile" role="radio" aria-checked="${p.id === chosen}" tabindex="${p.id === chosen ? 0 : -1}" data-picsrc="${esc(p.id)}" data-testid="picture-source-${esc(p.id)}">`
    + `<span class="fx-thumb ${uri ? "has-pic" : ""}">${glyph(p.kind)}<img data-thumb="${esc(thumbKey(p))}" alt=""${uri ? ` src="${uri}"` : ""}>`
    + `${p.onAir ? `<span class="fx-tally live" aria-hidden="true">On air</span>` : p.next ? `<span class="fx-tally next" aria-hidden="true">Next</span>` : ""}${framed ? `<span class="fx-adj">${svg(G.framed)}</span>` : ""}</span>`
    + `<span class="nm" data-no-i18n>${esc(p.name)}</span>${p.onAir ? `<span class="sr-only">on air</span>` : ""}${p.next ? `<span class="sr-only">next</span>` : ""}${framed ? `<span class="sr-only">adjusted</span>` : ""}${uri ? "" : `<span class="sr-only">no picture yet</span>`}</button>`;
}

/** The crop box on the source's own picture: four edges (named as they are seen) and four corners. */
function cropBox(o, q) {
  const c = o.crop;
  const edges = M.SIDES.map((k) => { const seen = M.seenSide(k, q, o.mirror); return `<span class="fx-h fx-e fx-${k}" data-side="${k}" data-chandle="${seen}" role="slider" tabindex="0" aria-label="Crop ${seen} edge" aria-orientation="${seen === "left" || seen === "right" ? "horizontal" : "vertical"}" aria-valuemin="0" aria-valuemax="90" aria-valuenow="${pct(c[k])}" data-testid="picture-edge-${seen}"></span>`; }).join("");
  const corners = M.CORNERS.map((k) => `<span class="fx-h fx-c fx-${k}" data-side="${k}" data-ccorner="${M.seenCorner(k, q, o.mirror)}" aria-hidden="true"></span>`).join("");
  return `<div class="fx-shade" aria-hidden="true"><i></i></div><div class="crop-keep ${M.SIDES.some((k) => c[k] > 0) ? "cropped" : ""}" data-testid="crop-keep" data-cropbox>${corners}${edges}</div>`;
}

export const pictureView = {
  render(s, ctx) {
    const P = s.pictures ?? [], A = P.filter(M.adjustable), sel = ctx.ui.selection;
    // The chosen source went away: nothing more is sent, the choice falls back, and the stage says so for a moment.
    if (sel.picture && !A.some((p) => p.id === sel.picture)) { gone = { name: sel.pictureName ?? sel.picture, until: Date.now() + 4000 }; live = null; draft = null; queued = null; ctx.ui.dragging = false; sel.picture = null; }
    if (!A.length) return `<div class="card fx fx-none"><div class="fx-empty">${svg(G.none)}<p data-testid="picture-none">There is no video source to adjust yet.</p><button class="btn" data-testid="picture-open-scenes" data-fxscenes>Open Scenes</button></div></div>`;
    const id = sel.picture ?? M.defaultSource(P); sel.picture = id;
    const eng = A.find((p) => p.id === id); sel.pictureName = eng.name;
    if (original && original !== id) original = null;
    const o = effective(eng), { quarter: q, fine } = M.splitTurn(o.turn), orig = original === id, uri = uriOf(ctx, eng);
    const prev = shownAngle.get(id), ang = prev === undefined ? o.turn : prev + (((((o.turn - prev) % 360) + 540) % 360) - 180);
    const cropped = M.SIDES.some((k) => o.crop[k] > 0);
    const badge = orig ? `<span class="fx-badge glass" data-testid="picture-badge">Original</span>`
      : eng.onAir ? `<span class="fx-badge glass onair" data-testid="picture-badge"><i class="fx-dot live" aria-hidden="true"></i>On air: changes land when you let go</span>`
      : eng.next ? `<span class="fx-badge glass" data-testid="picture-badge"><i class="fx-dot next" aria-hidden="true"></i>Next</span>` : "";
    return `<div class="card fx" data-testid="picture"><div class="fx-grid">
      <div class="fx-sources" role="radiogroup" aria-label="Source" data-testid="picture-sources">${A.map((p) => tile(p, id, ctx)).join("")}</div>
      <div class="fx-stage${orig ? " original" : ""}" data-testid="picture-preview" role="group" aria-label="Picture of ${esc(eng.name)}" data-turn="${M.angleText(o.turn)}" data-mirror="${!!o.mirror}" data-crop="${pct(o.crop.left)},${pct(o.crop.top)},${pct(o.crop.right)},${pct(o.crop.bottom)}" data-original="${orig}" data-source="${esc(id)}">
        <div class="fx-frame" data-testid="crop-stage" data-angle="${ang}" style="${varText(o.crop)};transform:translate(-50%,-50%) rotate(${orig ? 0 : prev ?? ang}deg) scaleX(${!orig && o.mirror ? -1 : 1})">
          <img class="fx-pic" data-thumb="${esc(thumbKey(eng))}" alt=""${uri ? ` src="${uri}"` : ""}>
          <div class="fx-nopic"${uri ? " hidden" : ""}>${glyph(eng.kind)}<span>No picture from this source yet</span></div>
          ${orig ? "" : cropBox(o, q)}</div>
        ${badge}
        <span class="fx-hint glass" data-testid="picture-hint" aria-hidden="true"${cropped || orig ? " hidden" : ""}>Drag the corners to crop</span>
        <span class="fx-readout glass" data-testid="picture-readout"${cropped && !orig ? "" : " hidden"}>${readout(o)}</span>
        ${gone && Date.now() < gone.until ? `<span class="fx-gone glass" data-testid="picture-gone" role="status"><span data-no-i18n>${esc(gone.name)}</span> is no longer available.</span>` : ""}
        <span class="sr-only" data-testid="picture-summary">${M.summary(eng)}</span></div>
      <div class="fx-tools" role="group" aria-label="Picture">
        <button class="btn" data-pturn="-90" data-testid="picture-left">${svg(G.left)}<span>Rotate left</span></button>
        <button class="btn" data-pturn="90" data-testid="picture-right">${svg(G.right)}<span>Rotate right</span></button>
        <button class="btn" data-pmirror aria-pressed="${!!o.mirror}" data-testid="picture-mirror">${svg(G.mirror)}<span>Mirror</span></button>
        <button class="btn" data-porig aria-pressed="${orig}" data-testid="picture-original">${svg(G.eye)}<span>Original</span></button></div>
      <div class="fx-str"><label for="fx-straighten">Straighten</label>
        <span class="fx-ruler"><input id="fx-straighten" type="range" min="-45" max="45" step="0.5" value="${fine}" data-pangle data-testid="picture-straighten"></span>
        <b class="fx-val" data-no-i18n data-testid="picture-straighten-value">${M.fineText(fine)}</b></div>
      <div class="fx-foot">${usedIn(eng)}<button class="btn quiet" data-preset data-testid="picture-reset" aria-label="Reset rotation and crop"${M.atDefaults(eng) ? " disabled" : ""}>${svg(G.reset)}<span>Reset</span></button></div>
    </div></div>`;
  },

  mount(main, s, ctx) {
    clearInterval(ticker); observer?.disconnect();
    const A = (s.pictures ?? []).filter(M.adjustable), sel = ctx.ui.selection;
    // The raw pictures of the offered sources (the chosen one first), only while this panel is open.
    ctx.engine.watchSources?.(A.filter((p) => thumbKey(p) !== p.id).map((p) => p.id).sort((a, b) => (b === sel.picture) - (a === sel.picture)));
    const stop = () => { clearInterval(ticker); observer?.disconnect(); ctx.engine.watchSources?.([]); };
    main.querySelector("[data-fxscenes]")?.addEventListener("click", () => ctx.tabTo("scenes"));
    const stage = main.querySelector(".fx-stage");
    if (!stage) { ticker = setInterval(() => { if (!main.querySelector(".fx-none")) stop(); }, 1000); return; }
    const id = sel.picture, eng = A.find((p) => p.id === id), onAir = !!eng.onAir, orig = original === id;
    const frame = stage.querySelector(".fx-frame"), keep = stage.querySelector(".crop-keep"), img = stage.querySelector(".fx-pic");
    let o = effective(eng);
    const send = (a) => ctx.send("source_orient", { source: id, ...a });
    const stream = (a) => { queued = { ctx, arg: { source: id, ...a } }; pump(); };
    const cropArg = (c) => ({ crop: { left: r4(c.left), top: r4(c.top), right: r4(c.right), bottom: r4(c.bottom) } });

    // The picture's size on the stage: turned, it fits with room for the handles.
    let shown = null;
    const layout = () => {
      const w = stage.clientWidth, h = stage.clientHeight; if (!w || !h) return;
      shown = M.fit(aspects.get(id) ?? 16 / 9, orig ? 0 : o.turn, { w, h }, 18);
      frame.style.width = shown.w + "px"; frame.style.height = shown.h + "px";
    };
    const turnTo = (angle, animate) => { frame.classList.toggle("still", !animate); frame.style.transform = `translate(-50%,-50%) rotate(${orig ? 0 : angle}deg) scaleX(${!orig && o.mirror ? -1 : 1})`; };
    layout();
    const target = +frame.dataset.angle; shownAngle.set(id, target);
    if (target !== (+/rotate\((-?[\d.e+-]+)deg\)/.exec(frame.style.transform)?.[1] || 0)) requestAnimationFrame(() => turnTo(target, true));
    observer = new ResizeObserver(layout); observer.observe(stage);
    img.addEventListener("load", () => { const a = img.naturalWidth / img.naturalHeight; if (a > 0 && Math.abs((aspects.get(id) ?? 0) - a) > 0.01) { aspects.set(id, a); layout(); } });

    // Pictures arrive after the page: put them in as they come, with no redraw.
    ticker = setInterval(() => {
      if (!document.contains(stage)) return stop();
      main.querySelectorAll("img[data-thumb]").forEach((im) => {
        const uri = ctx.engine.thumb?.(im.dataset.thumb); if (!uri) return;
        if (im.getAttribute("src") !== uri) im.src = uri;
        im.closest(".fx-thumb")?.classList.add("has-pic"); if (im === img) stage.querySelector(".fx-nopic")?.setAttribute("hidden", "");
      });
    }, 400);

    // The tiles are a radio group: a click or the arrow keys choose.
    const tiles = [...main.querySelectorAll("[data-picsrc]")];
    const pick = (t) => { const k = t.dataset.picsrc; if (k === sel.picture) return; original = null; draft = null; sel.picture = k; ctx.rerender(); main.querySelector(`[data-picsrc="${CSS.escape(k)}"]`)?.focus(); };
    tiles.forEach((t, i) => {
      t.onclick = () => pick(t);
      t.onkeydown = (e) => { const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key]; if (!d) return; e.preventDefault(); pick(tiles[(i + d + tiles.length) % tiles.length]); };
    });
    // keep the chosen tile in view (the row only scrolls sideways when the tiles do not fit)
    { const t = main.querySelector('.fx-tile[aria-checked="true"]'), row = t?.parentElement;
      if (t && row.scrollWidth > row.clientWidth) { const a = t.getBoundingClientRect(), b = row.getBoundingClientRect(); if (a.left < b.left || a.right > b.right) row.scrollLeft += a.left - b.left - (b.width - a.width) / 2; } }

    // Single presses go at once, and end Original.
    const press = (a) => { original = null; draft = null; if (queued?.arg.source === id) queued = null; return send(a); };
    main.querySelectorAll("[data-pturn]").forEach((b) => (b.onclick = () => press({ turn_by: +b.dataset.pturn })));
    main.querySelector("[data-pmirror]").onclick = () => press({ mirror: "toggle" });
    main.querySelector("[data-preset]").onclick = () => press({ reset: true });
    main.querySelector("[data-porig]").onclick = () => { original = orig ? null : id; ctx.rerender(); };

    // The draft is drawn at once and kept until the engine agrees (or a second passes).
    const show = (next) => {
      o = { ...o, ...next }; draft = { id, turn: o.turn, mirror: o.mirror, crop: { ...o.crop }, until: Date.now() + 1000 };
      for (const [k, v] of Object.entries(vars(o.crop))) frame.style.setProperty(k, (v * 100).toFixed(3) + "%");
      keep?.classList.toggle("cropped", M.SIDES.some((k) => o.crop[k] > 0));
      keep?.querySelectorAll("[data-chandle]").forEach((h) => h.setAttribute("aria-valuenow", pct(o.crop[h.dataset.side])));
      const ro = stage.querySelector(".fx-readout"); ro.textContent = readout(o); ro.hidden = !(live || M.SIDES.some((k) => o.crop[k] > 0)); const hint = stage.querySelector(".fx-hint"); if (hint) hint.hidden = !ro.hidden;
      stage.dataset.crop = `${pct(o.crop.left)},${pct(o.crop.top)},${pct(o.crop.right)},${pct(o.crop.bottom)}`; stage.dataset.turn = M.angleText(o.turn);
    };
    const begin = () => { live = { id }; ctx.ui.dragging = true; stage.classList.add("dragging"); };
    const finish = () => { live = null; ctx.ui.dragging = false; stage.classList.remove("dragging"); if (draft) draft.until = Date.now() + 1000; };
    const end = (final) => { finish(); stream(final); setTimeout(() => ctx.rerender(), 0); };

    let keyTimer = 0;
    // Handles and the box: mouse, pen and touch; the edges also take the arrow keys (Shift: 5%).
    keep?.querySelectorAll(".fx-h").forEach((h) => {
      const side = h.dataset.side;
      h.addEventListener("pointerdown", (e) => { e.preventDefault(); e.stopPropagation(); drag(e, side, h); });
      if (!h.matches("[data-chandle]")) return;
      h.addEventListener("keydown", (e) => {
        if (e.key === " ") { e.preventDefault(); e.stopPropagation(); return; }   // not the page's Next step
        const d = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10 }[e.key]; if (!d) return;
        e.preventDefault();
        const c = { ...o.crop };
        c[side] = Math.min(r4(0.9 - c[OPP[side]]), Math.max(0, Math.round((c[side] + d * 0.01 * (e.shiftKey ? 5 : 1)) * 100) / 100));
        // Like a drag: shown at once, sent through the queue (about ten a second); on air, only when the keys rest.
        show({ crop: c }); clearTimeout(keyTimer);
        if (onAir) keyTimer = setTimeout(() => stream(cropArg(c)), 500); else stream(cropArg(c));
      });
    });
    keep?.addEventListener("pointerdown", (e) => { if (e.target !== keep || !M.SIDES.some((k) => o.crop[k] > 0)) return; e.preventDefault(); drag(e, "box", keep); });
    function drag(e, handle, el) {
      el.setPointerCapture?.(e.pointerId);
      const x0 = e.clientX, y0 = e.clientY, from = { ...o.crop }, size = shown ?? { w: frame.clientWidth, h: frame.clientHeight };
      begin(); show({});
      const move = (m) => { show({ crop: M.moved(from, handle, M.toSource(m.clientX - x0, m.clientY - y0, o.turn, o.mirror, size)) }); if (!onAir) stream(cropArg(o.crop)); };
      const up = () => { el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); el.removeEventListener("pointercancel", up); end(cropArg(o.crop)); };
      el.addEventListener("pointermove", move); el.addEventListener("pointerup", up); el.addEventListener("pointercancel", up);
    }

    // Straighten: -45 to +45 in halves, snaps to 0 within a degree; a double-click puts it back to 0.
    const dial = main.querySelector("[data-pangle]"), val = main.querySelector(".fx-val"), q = M.splitTurn(o.turn).quarter;
    const setFine = (v, final) => {
      let f = Math.max(-45, Math.min(45, Math.round(v * 2) / 2)); if (Math.abs(f) < 1) f = 0;
      if (+dial.value !== f) dial.value = f;
      val.textContent = M.fineText(f); original = null;
      const turn = M.joinTurn(q, f); show({ turn }); shownAngle.set(id, turn); turnTo(turn, false); layout();
      if (final) end({ turn_deg: turn }); else if (!onAir) stream({ turn_deg: turn });
    };
    dial.addEventListener("pointerdown", begin);
    dial.addEventListener("pointerup", () => setTimeout(() => { if (live) { finish(); ctx.rerender(); } }, 0));
    dial.addEventListener("input", () => { if (!live) begin(); setFine(+dial.value, false); });
    dial.addEventListener("change", () => setFine(+dial.value, true));
    dial.addEventListener("dblclick", () => { if (!live) begin(); setFine(0, true); });
  },
};
