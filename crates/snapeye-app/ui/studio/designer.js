// Designed titles (design/STUDIO-PROTOCOL.md "Designed titles"): where a title's box sits, how a drag
// snaps, and the options of one layer. The list, the editor and the edit canvas are in titles.js.
import { esc, sel, switchRow } from "./ui-lib.js";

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

/** A layer's edges and centre snap to the box's edges and centre. */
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
export const box = (r) => `left:${pct(r.x)};top:${pct(r.y)};width:${pct(r.w)};height:${pct(r.h)}`;
export const color6 = (c) => (/^#[0-9a-f]{6}/i.test(c || "") ? c.slice(0, 7) : /^#[0-9a-f]{3}$/i.test(c || "") ? "#" + [...c.slice(1)].map((x) => x + x).join("") : "#ffffff");
const LAYER_NAMES = { text: "Text", shape: "Background shape", image: "Picture" };
const SHAPE_NAMES = { rect: "Box", circle: "Circle", ellipse: "Oval", line: "Line" };
export const layerName = (l) => (l.type === "shape" && l.shape && SHAPE_NAMES[l.shape] && l.shape !== "rect" ? SHAPE_NAMES[l.shape] : LAYER_NAMES[l.type]);
export const SHADOW = { dx: 0.04, dy: 0.04, blur: 0.08, color: "#000000aa" };
export const OUTLINE = { width: 0.04, color: "#000000" };

/** The options of one layer (the Look group of a designed title). Every control names what it changes
 *  with data-e="layer.<key>"; titles.js draws the change first and then sends it. */
export function inspector(o, L, d) {
  if (!L) return "";
  let more = "";
  if (L.type === "text") {
    more = `<label class="f">Words come from ${sel("Words come from", [["", "Typed here"], ...o.design.fields.map((f) => [f.id, f.label, true])], L.field ?? "", 'data-e="layer.field" data-et="orNull" data-dfield')}</label>
      ${L.field ? "" : `<label class="f">Words <input type="text" data-e="layer.text" value="${esc(L.text)}" data-no-i18n-value></label>`}
      <label class="f">Font ${sel("Font", d.fonts.map((f) => [f.family, f.family, true]), L.family, 'data-e="layer.family"')}</label>
      <div class="row wrap"><label class="row small"><input type="checkbox" data-e="layer.bold" ${L.bold ? "checked" : ""}> Bold</label><label class="row small"><input type="checkbox" data-e="layer.italic" ${L.italic ? "checked" : ""}> Italic</label><label class="row small"><input type="checkbox" data-e="layer.uppercase" ${L.uppercase ? "checked" : ""}> Capitals</label></div>
      <label class="f">Text size <input type="range" min="0.05" max="1" step="0.01" value="${L.size}" data-e="layer.size" data-et="num"></label>
      <label class="f">Text colour <input type="color" value="${color6(L.color)}" data-e="layer.color"></label>
      <label class="f">Alignment ${sel("Alignment", [["left", "Left"], ["center", "Centre"], ["right", "Right"]], L.align ?? "left", 'data-e="layer.align"')}</label>
      <label class="f">Letter spacing <input type="range" min="-0.05" max="0.5" step="0.01" value="${L.letter_spacing ?? 0}" data-e="layer.letter_spacing" data-et="num"></label>
      ${switchRow("Shadow", !!L.shadow, 'data-e="layer.shadow" data-et="shadow" data-testid="layer-shadow"')}
      ${switchRow("Outline", !!L.outline, 'data-e="layer.outline" data-et="outline" data-testid="layer-outline"')}
      ${switchRow("Shrink to fit", L.fit === "shrink", 'data-e="layer.fit" data-et="shrink" data-testid="layer-fit"')}`;
  } else if (L.type === "shape") {
    const g = L.fill?.kind === "gradient";
    more = `<label class="f">Fill ${sel("Fill", [["solid", "One colour"], ["gradient", "Two colours"]], g ? "gradient" : "solid", "data-dfill")}</label>
      <label class="f">Colour <input type="color" value="${color6(g ? L.fill.stops[0]?.[1] : L.fill?.color)}" data-dcolor="0"></label>
      ${g ? `<label class="f">Second colour <input type="color" value="${color6(L.fill.stops.at(-1)?.[1])}" data-dcolor="1"></label>` : ""}
      ${d.layerKinds?.length ? `<label class="f">Shape ${sel("Shape", Object.entries(SHAPE_NAMES), L.shape ?? "rect", 'data-e="layer.shape"')}</label>` : ""}
      <label class="f">Rounded corners <input type="range" min="0" max="0.5" step="0.02" value="${L.radius ?? 0}" data-e="layer.radius" data-et="num"></label>`;
  } else {
    more = `<div class="row"><button class="btn small" data-dpickimage data-testid="layer-pick-image">Choose a picture</button><span class="small muted" data-no-i18n>${esc(String(L.path ?? "").split(/[\\/]/).pop())}</span></div>
      <label class="f">Picture fit ${sel("Picture fit", [["contain", "Show all of it"], ["cover", "Fill the space"]], L.fit ?? "contain", 'data-e="layer.fit"')}</label>`;
  }
  return `<div class="stack" data-testid="layer-options">${more}<label class="f">Opacity <input type="range" min="0" max="1" step="0.05" value="${L.opacity ?? 1}" data-e="layer.opacity" data-et="num"></label></div>`;
}
