// The title designer (design/STUDIO-PROTOCOL.md "Designed titles"): preset gallery, the person's
// titles, a canvas with the engine's own picture of the title where it will sit, drag and resize with
// snapping, an inspector for the parts, named fields, entrance and exit, and "save as my preset".
import { esc, sel, chooseFile } from "./ui-lib.js";

export const ANCHORS = [["top_left", "Top left"], ["top_center", "Top centre"], ["top_right", "Top right"], ["center", "Centre"], ["bottom_left", "Bottom left"], ["bottom_center", "Bottom centre"], ["bottom_right", "Bottom right"]];
const W = 16, H = 9;
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

/** Where the title's box sits, in fractions of the picture: the engine's own rule (anchor, a margin in
 *  percent of the width, width in percent of the picture, height from the design's shape). */
export function boxRect(o, inset = 0) {
  const w = clamp(o.size_pct / 100, 0.01, 1), h = clamp((w * W * (o.design.aspect || 0.2)) / H, 0.01, 1);
  const mx = o.margin_pct / 100, my = (mx * W) / H;
  const left = inset + mx, top = inset + my, right = 1 - inset - mx - w, bottom = 1 - inset - my - h;
  if (o.x != null && o.y != null) return { x: clamp(o.x, 0, 1 - w), y: clamp(o.y, 0, 1 - h), w, h };   // placed freely
  const a = o.anchor || "bottom_left";
  const x = a.endsWith("left") ? left : a.endsWith("right") ? right : (1 - w) / 2;
  const y = a.startsWith("top") ? top : a.startsWith("bottom") ? bottom : (1 - h) / 2;
  return { x: clamp(x, 0, 1 - w), y: clamp(y, 0, 1 - h), w, h };
}

/** Where a title dropped with its top left at (x, y) goes: an anchor when it is close to that anchor's
 *  place, else freely there, caught on the safe margins (and kept inside the frame). */
export function snapPlace(o, inset, guide, x, y) {
  const r = boxRect(o, inset);
  const anchors = o.place_box?.anchors ?? ANCHORS.map(([anchor]) => ({ anchor, ...boxRect({ ...o, x: null, y: null, anchor }, inset) }));
  const near = anchors.find((a) => Math.abs(a.x - x) < 0.025 && Math.abs(a.y - y) < 0.035);
  if (near) return { anchor: near.anchor };
  const catchOn = (v, len) => { for (const edge of [guide, 1 - guide - len, (1 - len) / 2]) if (Math.abs(v - edge) < 0.015) return edge; return clamp(v, 0, 1 - len); };
  const round = (v) => Math.round(v * 1000) / 1000;
  return { x: round(catchOn(x, r.w)), y: round(catchOn(y, r.h)) };
}

/** A part's edges and centre snap to the box's edges and centre. */
export function snapRect(r, grid = 0.03) {
  const snap = (pos, len) => {
    for (const [at, off] of [[0, 0], [1, len], [0.5, len / 2]]) if (Math.abs(pos + off - at) < grid) return at - off;
    return pos;
  };
  const w = clamp(r.w, 0.02, 1), h = clamp(r.h, 0.02, 1);
  const round = (v) => Math.round(v * 1000) / 1000;
  return { x: round(clamp(snap(r.x, w), 0, 1 - w)), y: round(clamp(snap(r.y, h), 0, 1 - h)), w: round(w), h: round(h) };
}

const pct = (v) => (v * 100).toFixed(2) + "%";
const box = (r) => `left:${pct(r.x)};top:${pct(r.y)};width:${pct(r.w)};height:${pct(r.h)}`;
const color6 = (c) => (/^#[0-9a-f]{6}/i.test(c || "") ? c.slice(0, 7) : /^#[0-9a-f]{3}$/i.test(c || "") ? "#" + [...c.slice(1)].map((x) => x + x).join("") : "#ffffff");
const LAYER_NAMES = { text: "Text", shape: "Background shape", image: "Picture" };
const SHAPE_NAMES = { rect: "Box", circle: "Circle", ellipse: "Oval", line: "Line" };
const layerName = (l) => (l.type === "shape" && l.shape && SHAPE_NAMES[l.shape] && l.shape !== "rect" ? SHAPE_NAMES[l.shape] : LAYER_NAMES[l.type]);
const newLayer = (type) => ({
  id: type + "-" + Math.random().toString(36).slice(2, 7), rect: { x: 0.1, y: 0.25, w: 0.8, h: 0.5 },
  ...(type === "text" ? { type, text: "New text", family: "Inter", size: 0.3, color: "#ffffff" } : type === "shape" ? { type, fill: { kind: "solid", color: "#0e142ecc" }, radius: 0.1 } : { type, path: "", fit: "contain" }),
});

function inspector(o, L, d) {
  if (!L) return `<p class="muted small">Choose a part to change it.</p>`;
  let more = "";
  if (L.type === "text") {
    more = `<label class="f">Words come from ${sel("Words come from", [["", "Typed here"], ...o.design.fields.map((f) => [f.id, f.label, true])], L.field ?? "", "data-dfield")}</label>
      ${L.field ? "" : `<label class="f">Words <input type="text" data-dpatch="text" value="${esc(L.text)}" data-no-i18n></label>`}
      <label class="f">Font ${sel("Font", d.fonts.map((f) => [f.family, f.family, true]), L.family, 'data-dpatch="family"')}</label>
      <div class="row"><label class="row small"><input type="checkbox" data-dpatch="bold" ${L.bold ? "checked" : ""}> Bold</label><label class="row small"><input type="checkbox" data-dpatch="italic" ${L.italic ? "checked" : ""}> Italic</label><label class="row small"><input type="checkbox" data-dpatch="uppercase" ${L.uppercase ? "checked" : ""}> Capitals</label></div>
      <label class="f">Text size <input type="range" min="0.05" max="1" step="0.01" value="${L.size}" data-dpatch="size"></label>
      <label class="f">Text colour <input type="color" value="${color6(L.color)}" data-dpatch="color"></label>
      <label class="f">Alignment ${sel("Alignment", [["left", "Left"], ["center", "Centre"], ["right", "Right"]], L.align ?? "left", 'data-dpatch="align"')}</label>`;
  } else if (L.type === "shape") {
    const g = L.fill?.kind === "gradient";
    more = `<label class="f">Fill ${sel("Fill", [["solid", "One colour"], ["gradient", "Two colours"]], g ? "gradient" : "solid", "data-dfill")}</label>
      <label class="f">Colour <input type="color" value="${color6(g ? L.fill.stops[0]?.[1] : L.fill?.color)}" data-dcolor="0"></label>
      ${g ? `<label class="f">Second colour <input type="color" value="${color6(L.fill.stops.at(-1)?.[1])}" data-dcolor="1"></label>` : ""}
      ${d.layerKinds?.length ? `<label class="f">Shape ${sel("Shape", Object.entries(SHAPE_NAMES), L.shape ?? "rect", 'data-dpatch="shape"')}</label>` : ""}
      <label class="f">Rounded corners <input type="range" min="0" max="0.5" step="0.02" value="${L.radius ?? 0}" data-dpatch="radius"></label>`;
  } else {
    more = `<div class="row"><button class="btn small" data-dpick>Choose a picture</button><span class="small muted" data-no-i18n>${esc(L.path.split(/[\\/]/).pop())}</span></div>
      <label class="f">Picture fit ${sel("Picture fit", [["contain", "Show all of it"], ["cover", "Fill the space"]], L.fit ?? "contain", 'data-dpatch="fit"')}</label>`;
  }
  return `<div class="stack">${more}<label class="f">Opacity <input type="range" min="0" max="1" step="0.05" value="${L.opacity ?? 1}" data-dpatch="opacity"></label></div>`;
}

const animRow = (title, key, a, d) => `<fieldset class="danim"><legend>${title}</legend>
  <label class="f">Movement ${sel(title + " movement", d.anims.map((x) => [x.id, x.label]), a.kind, `data-danim="${key}" data-k="kind"`)}</label>
  <label class="f">Speed curve ${sel(title + " speed curve", d.easings.map((x) => [x.id, x.label]), a.easing ?? "ease_in_out", `data-danim="${key}" data-k="easing"`)}</label>
  <label class="f">Length in milliseconds <input type="number" min="0" max="5000" step="50" value="${a.duration_ms}" data-danim="${key}" data-k="duration_ms"></label>
  <button class="btn small" data-dplay="${key === "anim_in" ? "in" : "out"}">Play</button></fieldset>`;

// Pictures already drawn, so a redraw of the page doesn't blank them while they are asked for again.
const pictures = new Map();

export const designerView = {
  render(s, ctx) {
    const d = s.designer; const ui = ctx.ui.selection;
    if (!d) return `<div class="card"><div class="empty">This engine has no title designer.</div></div>`;
    const o = d.designs.find((x) => x.id === ui.design) ?? d.designs[0]; ui.design = o?.id;
    const gallery = `<div class="card"><h2>Presets</h2><div class="dgallery" data-testid="design-gallery">${d.presets.map((p) => `<button class="dpreset" data-dpick="${esc(p.id)}" aria-pressed="${ui.preset === p.id}"${p.own ? "" : ` title="${esc(p.name)}"`}><img data-dthumb="${esc(p.id)}" alt=""${pictures.has(p.id) ? ` src="${pictures.get(p.id)}"` : ""}><span ${p.own ? "data-no-i18n" : ""}>${esc(p.name)}</span></button>${p.own ? `<button class="btn small quiet" data-dunsave="${esc(p.id)}" aria-label="Delete preset ${esc(p.name)}">✕</button>` : ""}`).join("")}</div></div>${ui.preset && d.presets.some((p) => p.id === ui.preset) ? `<div class="card" data-testid="design-preview"><h2>Preview</h2><img class="dbig" data-dbig="${esc(ui.preset)}" alt="" ${pictures.has("big:" + ui.preset) ? `src="${pictures.get("big:" + ui.preset)}"` : ""}><div class="row"><b ${d.presets.find((p) => p.id === ui.preset).own ? "data-no-i18n" : ""}>${esc(d.presets.find((p) => p.id === ui.preset).name)}</b><button class="btn primary" data-dadd="${esc(ui.preset)}" data-testid="design-add">Add this title</button></div><p class="muted small">Add it, then change the words, colours and movement.</p></div>` : ""}`;
    if (!o) return `<div class="grid">${gallery}<div class="card"><div class="empty" data-testid="design-none">Choose a preset to make your first title.</div></div></div>`;
    const L = o.design.layers.find((l) => l.id === ui.layer) ?? null;
    const inset = (d.safe.options.find((x) => x.id === d.safe.current)?.inset_pct ?? 0) / 100;
    const guide = (d.safe.options.find((x) => x.id === "title")?.inset_pct ?? 5) / 100;
    const r = boxRect(o, inset);
    const sub = L ? { x: r.x + L.rect.x * r.w, y: r.y + L.rect.y * r.h, w: L.rect.w * r.w, h: L.rect.h * r.h } : null;
    return `<div class="grid">${gallery}
      <div class="card"><h2>My titles</h2><div class="row wrap">${d.designs.map((x) => `<button class="btn small ${x.id === o.id ? "primary" : ""}" data-dsel="${esc(x.id)}" aria-pressed="${x.id === o.id}" data-no-i18n>${esc(x.name)}</button>`).join("")}</div>
        <div class="dcanvas" data-testid="design-canvas"><img class="live" data-live="program" alt=""><img data-dpreview alt=""><div class="dsafe" style="${box({ x: guide, y: guide, w: 1 - 2 * guide, h: 1 - 2 * guide })}"></div>
          <div class="dbox" data-testid="design-box" data-ddrag="box" style="${box(r)}"><b class="dgrip" data-testid="design-grip" title="Move the title">✥</b><i data-dsize="box" aria-hidden="true"></i></div>
          ${sub ? `<div class="dsub" data-testid="design-layer-box" data-ddrag="layer" style="${box(sub)}"><i data-dsize="layer" aria-hidden="true"></i></div>` : ""}</div>
        <p class="muted small" role="status" data-dnofont data-testid="design-no-font" hidden>This computer has no Chinese, Japanese or Korean font, so those letters stay blank. Install Noto Sans CJK, then restart SnapEye.</p>
        <div class="row wrap"><button class="btn primary" data-dshow data-testid="design-show">${o.on ? "Take off air" : "Show on air"}</button>
          <label class="f">Place ${sel("Place", o.x != null ? [["", "Where you put it"], ...ANCHORS] : ANCHORS, o.x != null ? "" : o.anchor, "data-dplace")}</label>
          <label class="f">Width <input type="range" min="10" max="100" step="1" value="${o.size_pct}" data-dwidth></label>
          <button class="btn small quiet" data-ddelete>Delete title</button></div></div>
      <div class="card"><h2>Words</h2><div class="stack">${o.design.fields.map((f) => `<label class="f"><span data-no-i18n>${esc(f.label)}</span> <input type="text" data-dword="${esc(f.id)}" value="${esc(o.fields?.[f.id] ?? f.default)}" data-no-i18n></label>`).join("")}</div></div>
      <div class="card"><h2>Parts</h2><div class="stack" data-testid="design-layers">${[...o.design.layers].reverse().map((l) => `<div class="row between"><button class="btn small ${l.id === L?.id ? "primary" : "quiet"}" data-dlayer="${esc(l.id)}" aria-pressed="${l.id === L?.id}">${layerName(l)}</button>
          <span class="row"><button class="btn small quiet" data-dmove="${esc(l.id)}" data-by="1" aria-label="Bring forward">↑</button><button class="btn small quiet" data-dmove="${esc(l.id)}" data-by="-1" aria-label="Send back">↓</button><button class="btn small quiet" data-ddrop="${esc(l.id)}" aria-label="Remove part">✕</button></span></div>`).join("")}
          <div class="row wrap" data-testid="design-add-part">${d.layerKinds?.length ? d.layerKinds.map((k) => `<button class="btn small" data-dkind="${esc(k.id)}">Add ${esc(k.label.toLowerCase())}</button>`).join("") : ""}</div>
          ${inspector(o, L, d)}</div></div>
      <div class="card"><h2>Entrance and exit</h2><div class="row wrap">${animRow("Entrance", "anim_in", o.design.anim_in, d)}${animRow("Exit", "anim_out", o.design.anim_out, d)}</div></div>
      <div class="card"><h2>Save as my preset</h2><div class="row"><input type="text" maxlength="40" data-dsavename aria-label="Preset name" placeholder="Preset name" data-no-i18n-value><button class="btn" data-dsave>Save preset</button></div></div></div>`;
  },
  mount(main, s, ctx) {
    const d = s.designer; if (!d) return;
    const ui = ctx.ui.selection, o = d.designs.find((x) => x.id === ui.design);
    const send = (id, arg) => ctx.send(id, arg);
    const $ = (q) => main.querySelector(q), all = (q) => main.querySelectorAll(q);
    all("[data-dpick]").forEach((b) => (b.onclick = () => { ui.preset = b.dataset.dpick; ctx.rerender(); }));
    all("[data-dbig]").forEach((img) => {
      const id = img.dataset.dbig, key = "big:" + id; if (pictures.has(key)) return;
      pictures.set(key, "");
      const p = d.presets.find((x) => x.id === id);
      ctx.engine.preview?.({ ...(p?.thumbnail ?? { preset: id }), width: 640 }).then((png) => { pictures.set(key, png); document.querySelectorAll(`img[data-dbig="${CSS.escape(id)}"]`).forEach((i) => { i.src = png; }); }, () => pictures.delete(key));
    });
    all("[data-dadd]").forEach((b) => (b.onclick = () => { ui.preset = null; let n = 1; while (d.designs.some((x) => x.id === "title-" + n)) n++; ui.design = "title-" + n; ui.layer = null; send("design_add", { preset: b.dataset.dadd, id: ui.design }); }));
    all("[data-dthumb]").forEach((img) => {
      const id = img.dataset.dthumb; if (pictures.has(id)) return;
      pictures.set(id, "");   // asked for once
      ctx.engine.preview?.(d.presets.find((p) => p.id === id).thumbnail ?? { preset: id, width: 320 }).then((png) => {
        pictures.set(id, png); document.querySelectorAll(`img[data-dthumb="${CSS.escape(id)}"]`).forEach((i) => { i.src = png; });
      }, () => pictures.delete(id));
    });
    all("[data-dunsave]").forEach((b) => (b.onclick = () => send("design_delete_preset", { preset: b.dataset.dunsave })));
    if (!o) return;
    const draw = (extra = {}) => ctx.engine.preview?.({ overlay: o.raw ?? o, width: 960, bg: "none", safe_area: d.safe.current, ...extra }, (missing) => { const p = $("[data-dnofont]"); if (p) p.hidden = !missing; }).then((png) => { const im = $("[data-dpreview]"); if (im) im.src = png; }, (e) => ctx.fail(e));
    draw();
    all("[data-dsel]").forEach((b) => (b.onclick = () => { ui.design = b.dataset.dsel; ui.layer = null; ctx.rerender(); }));
    all("[data-dlayer]").forEach((b) => (b.onclick = () => { ui.layer = b.dataset.dlayer; ctx.rerender(); }));
    $("[data-dshow]").onclick = () => send(o.on ? "design_hide" : "design_show", { id: o.id });
    $("[data-ddelete]").onclick = () => { ui.design = null; send("design_delete", { id: o.id }); };
    $("[data-dplace]").onchange = (e) => e.target.value && send("design_edit", { id: o.id, anchor: e.target.value });
    $("[data-dwidth]").onchange = (e) => send("design_edit", { id: o.id, size_pct: +e.target.value });
    all("[data-dword]").forEach((i) => (i.onchange = () => send("design_edit", { id: o.id, fields: { [i.dataset.dword]: i.value } })));
    const layer = () => o.design.layers.find((l) => l.id === ui.layer);
    const patch = (p) => send("design_layer_edit", { id: o.id, layer: ui.layer, patch: p });
    all("[data-dpatch]").forEach((i) => (i.onchange = () => patch({ [i.dataset.dpatch]: i.type === "checkbox" ? i.checked : i.type === "range" ? +i.value : i.value })));
    const f = $("[data-dfield]"); if (f) f.onchange = () => patch({ field: f.value || null });
    const colors = () => [...all("[data-dcolor]")].map((i) => i.value);
    const fill = $("[data-dfill]"); if (fill) fill.onchange = () => { const c = colors(); patch({ fill: fill.value === "solid" ? { kind: "solid", color: c[0] } : { kind: "gradient", angle: 90, stops: [[0, c[0]], [1, c[1] ?? "#1eaaaa"]] } }); };
    all("[data-dcolor]").forEach((i) => (i.onchange = () => { const c = colors(), L = layer(); patch({ fill: L.fill.kind === "gradient" ? { kind: "gradient", angle: L.fill.angle, stops: [[0, c[0]], [1, c[1]]] } : { kind: "solid", color: c[0] } }); }));
    const pick = $("[data-dpick]"); if (pick) pick.onclick = async () => { const paths = await chooseFile("image"); if (paths?.length) patch({ path: paths[0] }); };
    all("[data-dnew]").forEach((b) => (b.onclick = async () => {
      const L = newLayer(b.dataset.dnew);
      if (L.type === "image") { const paths = await chooseFile("image"); if (!paths?.length) return; L.path = paths[0]; }
      ui.layer = L.id; send("design_layer_add", { id: o.id, layer: L });
    }));
    all("[data-dkind]").forEach((b) => (b.onclick = async () => {
      const k = d.layerKinds.find((x) => x.id === b.dataset.dkind), L = structuredClone(k.layer);
      if (L.type === "image") { const paths = await chooseFile("image"); if (!paths?.length) return; L.path = paths[0]; }
      const before = new Set(o.design.layers.map((x) => x.id));
      await send("design_layer_add", { id: o.id, layer: L });
      const now = ctx.engine.state()?.designer?.designs.find((x) => x.id === o.id);
      const added = now?.design.layers.find((x) => !before.has(x.id)); if (added) { ui.layer = added.id; ctx.rerender(); }
    }));
    all("[data-dmove]").forEach((b) => (b.onclick = () => { const at = o.design.layers.findIndex((l) => l.id === b.dataset.dmove); send("design_layer_move", { id: o.id, layer: b.dataset.dmove, to: clamp(at + +b.dataset.by, 0, o.design.layers.length - 1) }); }));
    all("[data-ddrop]").forEach((b) => (b.onclick = () => send("design_layer_delete", { id: o.id, layer: b.dataset.ddrop })));
    all("[data-danim]").forEach((i) => (i.onchange = () => { const key = i.dataset.danim, a = { ...o.design[key], [i.dataset.k]: i.type === "number" ? +i.value : i.value }; send("design_edit", { id: o.id, [key]: { kind: a.kind, easing: a.easing, duration_ms: a.duration_ms, stagger_ms: a.stagger_ms ?? 0 } }); }));
    all("[data-dplay]").forEach((b) => (b.onclick = async () => {
      const moment = b.dataset.dplay, a = o.design[moment === "in" ? "anim_in" : "anim_out"];
      const total = a.duration_ms + (a.stagger_ms ?? 0) * 3;
      for (let i = 0; i <= 8 && $("[data-dpreview]"); i++) await draw({ moment, at_ms: Math.round((total * i) / 8), width: 640 });
      draw();
    }));
    $("[data-dsave]").onclick = () => { const name = $("[data-dsavename]").value.trim(); if (name) send("design_save_preset", { id: o.id, name }); };

    // Drag to move, the corner to resize. The title snaps to the nearest place; a part snaps to the box.
    const canvas = $(".dcanvas");
    const inset = (d.safe.options.find((x) => x.id === d.safe.current)?.inset_pct ?? 0) / 100;
    const guide = (d.safe.options.find((x) => x.id === "title")?.inset_pct ?? 5) / 100;
    all("[data-ddrag]").forEach((el) => (el.onpointerdown = (ev) => {
      ev.preventDefault();
      const what = el.dataset.ddrag, resizing = !!ev.target.dataset.dsize, size = canvas.getBoundingClientRect();
      const start = { x: ev.clientX, y: ev.clientY, left: el.offsetLeft / size.width, top: el.offsetTop / size.height, w: el.offsetWidth / size.width, h: el.offsetHeight / size.height };
      let now = start;
      ctx.ui.dragging = true;
      const move = (e) => {
        const dx = (e.clientX - start.x) / size.width, dy = (e.clientY - start.y) / size.height;
        now = resizing ? { ...start, w: Math.max(0.03, start.w + dx), h: Math.max(0.02, start.h + dy) } : { ...start, left: start.left + dx, top: start.top + dy };
        el.style.cssText = box({ x: now.left, y: now.top, w: now.w, h: now.h });
      };
      const up = () => {
        window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up);
        ctx.ui.dragging = false;
        if (now === start) return;
        if (what === "box") {
          if (resizing) send("design_edit", { id: o.id, size_pct: Math.round(clamp(now.w * 100, 10, 100)) });
          else send("design_edit", { id: o.id, ...snapPlace(o, inset, guide, now.left, now.top) });
        } else {
          const r = boxRect(o, inset);
          patch({ rect: snapRect({ x: (now.left - r.x) / r.w, y: (now.top - r.y) / r.h, w: now.w / r.w, h: now.h / r.h }) });
        }
      };
      window.addEventListener("pointermove", move); window.addEventListener("pointerup", up);
    }));
  },
};
