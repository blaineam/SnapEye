// The Effects panel's maths, pure and shared: the Swift twin is apple/SnapEyeKit/Sources/SnapEyeKit/
// StudioEffectsMaths.swift and both are tested against web-tests/studio/picture-vectors.json
// (design/STUDIO-EFFECTS.md section 3). Angles are degrees clockwise; a crop is the fraction cut from
// each side of the source's own picture, before it is mirrored and turned (STUDIO-PROTOCOL.md).
// The picture is drawn mirrored first, then turned: seen = turn(mirror(source)).

export const SIDES = ["left", "top", "right", "bottom"];
export const CORNERS = ["tl", "tr", "bl", "br"];
const MAX = 0.9; // the engine's rule: each side at most 0.9, and at least a tenth of each axis kept
const r6 = (v) => { const x = Math.round(v * 1e6) / 1e6; return Object.is(x, -0) ? 0 : x; };
const norm = (deg) => { const d = r6(((deg % 360) + 360) % 360); return d === 360 ? 0 : d; };
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

/** A turn as a quarter (0, 90, 180, 270) and a fine angle in (-45, 45]. */
export function splitTurn(deg) {
  const d = norm(deg), q = (((Math.ceil(d / 90 - 0.5) * 90) % 360) + 360) % 360;
  let fine = r6(d - q); if (fine > 180) fine = r6(fine - 360); if (fine <= -180) fine = r6(fine + 360);
  return { quarter: q, fine };
}
/** The engine's turn for a quarter and a fine angle, in [0, 360). */
export const joinTurn = (quarter, fine) => norm(quarter + fine);

/** Each side in 0...0.9, and left + right, top + bottom at most 0.9 (the later side gives way). */
export function clamped(b) {
  const l = clamp(+b.left || 0, 0, MAX), t = clamp(+b.top || 0, 0, MAX);
  return { left: r6(l), top: r6(t), right: r6(clamp(+b.right || 0, 0, MAX - l)), bottom: r6(clamp(+b.bottom || 0, 0, MAX - t)) };
}

/** The box after a handle moved by (dx, dy), fractions of the source picture in its own directions.
 *  handle: a side, a corner (tl tr bl br) or "box" (slides all four, keeps the size). The moving side
 *  stops at the opposite one; nothing leaves the picture. */
export function moved(box, handle, d) {
  const b = clamped(box), dx = +d.dx || 0, dy = +d.dy || 0;
  if (handle === "box") {
    const mx = clamp(dx, -b.left, b.right), my = clamp(dy, -b.top, b.bottom);
    return { left: r6(b.left + mx), top: r6(b.top + my), right: r6(b.right - mx), bottom: r6(b.bottom - my) };
  }
  const has = (s) => handle === s || (handle.length === 2 && handle.includes(s[0]));
  if (has("left")) b.left = clamp(b.left + dx, 0, MAX - b.right);
  if (has("right")) b.right = clamp(b.right - dx, 0, MAX - b.left);
  if (has("top")) b.top = clamp(b.top + dy, 0, MAX - b.bottom);
  if (has("bottom")) b.bottom = clamp(b.bottom - dy, 0, MAX - b.top);
  return { left: r6(b.left), top: r6(b.top), right: r6(b.right), bottom: r6(b.bottom) };
}

/** A drag seen on screen (px) as a move on the source picture (fractions): undo the turn, then the
 *  mirror, then divide by the size the unturned picture is shown at. */
export function toSource(dxView, dyView, turnDeg, mirror, shown) {
  const a = (turnDeg * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a);
  let x = dxView * c + dyView * s; const y = -dxView * s + dyView * c;
  if (mirror) x = -x;
  return { dx: r6(x / shown.w), dy: r6(y / shown.h) };
}

const CW = { left: "top", top: "right", right: "bottom", bottom: "left" };
const FLIP = { left: "right", right: "left", top: "top", bottom: "bottom" };
/** Where a side of the source is seen after the mirror and a quarter turn. */
export function seenSide(side, quarter, mirror) {
  let s = mirror ? FLIP[side] : side;
  for (let i = 0; i < (((quarter / 90) % 4) + 4) % 4; i++) s = CW[s];
  return s;
}
/** The side of the source that is seen at `seen` (the inverse of seenSide). */
export const sourceSide = (seen, quarter, mirror) => SIDES.find((s) => seenSide(s, quarter, mirror) === seen);
const CORNER_SIDES = { tl: ["top", "left"], tr: ["top", "right"], bl: ["bottom", "left"], br: ["bottom", "right"] };
/** A corner of the source named as seen (tl tr bl br). */
export function seenCorner(corner, quarter, mirror) {
  const seen = CORNER_SIDES[corner].map((s) => seenSide(s, quarter, mirror));
  return (seen.includes("top") ? "t" : "b") + (seen.includes("left") ? "l" : "r");
}

/** The size to draw the unturned picture at so that, turned, it fits the stage with `inset` to spare. */
export function fit(sourceAspect, turnDeg, stage, inset = 14) {
  const a = (turnDeg * Math.PI) / 180, c = Math.abs(Math.cos(a)), s = Math.abs(Math.sin(a));
  const W = Math.max(1, stage.w - 2 * inset), H = Math.max(1, stage.h - 2 * inset);
  const h = Math.min(W / (sourceAspect * c + s), H / (sourceAspect * s + c));
  return { w: r6(h * sourceAspect), h: r6(h) };
}

/** Whether a source_orient item may be framed: the engine says so; an older engine does not, and then
 *  everything but its own holding card and audio picture is offered. */
export const adjustable = (item) => (typeof item.adjustable === "boolean" ? item.adjustable : !["pause_card", "visualizer"].includes(item.id));
/** The source the panel opens on: the first adjustable one picked next, else on air, else the first. */
export function defaultSource(items) {
  const A = items.filter(adjustable);
  return (A.find((i) => i.next) ?? A.find((i) => i.on_air ?? i.onAir) ?? A[0])?.id ?? null;
}

/** Percent of the source's width and height kept by a crop. */
export function keptPercent(box) {
  const b = clamped(box);
  return { w: Math.round((1 - b.left - b.right) * 100), h: Math.round((1 - b.top - b.bottom) * 100) };
}
/** The same, as seen: a quarter or three-quarter turn swaps width and height. */
export function seenKept(box, turnDeg) {
  const k = keptPercent(box), q = splitTurn(turnDeg).quarter;
  return q === 90 || q === 270 ? { w: k.h, h: k.w } : k;
}
/** An angle with at most one decimal ("90", "90.5"). */
export const angleText = (deg) => String(Math.round(norm(deg) * 10) / 10);
/** The fine angle as the dial shows it: "0°", "+2.5°", "-7°". */
export const fineText = (fine) => { const v = Math.round(fine * 10) / 10; return (v > 0 ? "+" : v < 0 ? "-" : "") + String(Math.abs(v)) + "°"; };
/** The accessibility summary, from the engine's state (never a draft). */
export function summary(item) {
  const k = keptPercent(item.crop ?? {}), turn = item.turn_deg ?? item.turn ?? 0;
  return `Showing ${k.w} by ${k.h} percent of the picture, turned ${angleText(turn)}°${item.mirror ? ", mirrored" : ""}.`;
}
/** Whether a source is as it arrives (nothing to reset). */
export const atDefaults = (item) => { const t = item.turn_deg ?? item.turn ?? 0, c = item.crop ?? {}; return norm(t) === 0 && !item.mirror && SIDES.every((s) => !c[s]); };
