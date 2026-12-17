// Picture: turn, mirror and crop one camera (or any video source) before it is placed in a scene.
// It follows the source into every scene, layout, preview and recording (design/STUDIO-PROTOCOL.md
// "Turning, mirroring and cropping a source"). The preview is a test card drawn with the same turn,
// mirror and crop, so every change shows at once.
import { esc, sel, colorOf, switchRow } from "./ui-lib.js";

const SIDES = [["left", "Left"], ["top", "Top"], ["right", "Right"], ["bottom", "Bottom"]];
const pct = (v) => Math.round((v ?? 0) * 100);

function card(o) {
  const c = o.crop, w = 100 - pct(c.left) - pct(c.right), h = 100 - pct(c.top) - pct(c.bottom);
  // Crop is applied to the source's own picture, then the whole is turned and mirrored.
  return `<div class="pic-stage" data-testid="picture-preview" data-turn="${o.turn}" data-mirror="${o.mirror}" data-crop="${pct(c.left)},${pct(c.top)},${pct(c.right)},${pct(c.bottom)}">
    <div class="pic-frame" style="transform:rotate(${o.turn}deg) scaleX(${o.mirror ? -1 : 1})">
      <div class="pic-card" style="background:${colorOf(o.id)};clip-path:inset(${pct(c.top)}% ${pct(c.right)}% ${pct(c.bottom)}% ${pct(c.left)}%)"><b>F</b><i>Top</i></div></div></div>
    <p class="muted small" style="margin:6px 0 0">Showing ${w} by ${h} percent of the picture, turned ${((o.turn % 360) + 360) % 360}°${o.mirror ? ", mirrored" : ""}.</p>`;
}

function cropper(o) {
  const c = o.crop, p = (k) => pct(c[k]);
  return `<div class="crop-stage" data-testid="crop-stage" data-cropbox style="--cl:${p("left")}%;--ct:${p("top")}%;--cr:${p("right")}%;--cb:${p("bottom")}%">
    <div class="pic-card crop-src" style="background:${colorOf(o.id)}"><b>F</b><i>Top</i></div>
    <div class="crop-keep" data-testid="crop-keep">${["left", "top", "right", "bottom"].map((k) => `<span class="crop-h crop-${k}" data-chandle="${k}" role="slider" tabindex="0" aria-label="Crop ${k} edge" aria-valuemin="0" aria-valuemax="90" aria-valuenow="${p(k)}"></span>`).join("")}</div></div>`;
}

export const pictureView = {
  render(s, ctx) {
    const P = s.pictures;
    if (!P?.length) return `<div class="card"><div class="empty" data-testid="picture-none">There is no video source to adjust yet.</div></div>`;
    const id = P.some((p) => p.id === ctx.ui.selection.picture) ? ctx.ui.selection.picture : P[0].id; ctx.ui.selection.picture = id;
    const o = P.find((p) => p.id === id);
    return `<div class="grid"><div class="card" data-testid="picture"><h2>Rotate and crop a source <span class="row">${sel("Source", P.map((p) => [p.id, p.name, true]), id, "data-picpick")}</span></h2>
      <p class="muted small">Turn, mirror or crop this source. It applies wherever the source is used and is saved with the project.</p>
      <div class="row wrap"><button class="btn" data-pturn="-90" data-testid="picture-left">Rotate left</button><button class="btn" data-pturn="90" data-testid="picture-right">Rotate right</button>
        </div>
      ${switchRow("Mirror", !!o.mirror, 'data-pmirror data-testid="picture-mirror"')}
      <label class="f">Angle <input type="range" min="-180" max="180" step="1" value="${((o.turn + 540) % 360) - 180}" data-pangle aria-label="Angle in degrees"> <b data-no-i18n>${Math.round(o.turn)}°</b></label>
      <div class="row wrap">${SIDES.map(([k, l]) => `<label class="f">Crop ${l.toLowerCase()} (%) <input type="number" min="0" max="90" step="1" value="${pct(o.crop[k])}" data-pcrop="${k}" style="width:70px" aria-label="Crop ${l.toLowerCase()} in percent" data-no-i18n-value></label>`).join("")}</div>
      <div class="row"><button class="btn" data-preset data-testid="picture-reset">Reset rotation and crop</button></div></div>
      <div class="card"><h2>How it will be turned</h2>${card(o)}</div>
      <div class="card"><h2>Crop</h2><p class="muted small">Drag the edges to crop the picture as the camera sends it.</p>${cropper(o)}</div></div>`;
  },
  mount(main, s, ctx) {
    const P = s.pictures; if (!P?.length) return;
    const id = ctx.ui.selection.picture, o = P.find((p) => p.id === id), send = (a) => ctx.send("source_orient", { source: id, ...a });
    main.querySelector("[data-picpick]").onchange = (e) => { ctx.ui.selection.picture = e.target.value; ctx.rerender(); };
    main.querySelectorAll("[data-pturn]").forEach((b) => (b.onclick = () => send({ turn_by: +b.dataset.pturn })));
    main.querySelector("[data-pmirror]").onchange = () => Promise.resolve(send({ mirror: "toggle" })).finally(() => ctx.rerender());
    main.querySelector("[data-pangle]").onchange = (e) => send({ turn_deg: ((+e.target.value % 360) + 360) % 360 });
    main.querySelectorAll("[data-pcrop]").forEach((i) => (i.onchange = () => send({ crop: { [i.dataset.pcrop]: Math.min(90, Math.max(0, +i.value || 0)) / 100 } })));
    const box = main.querySelector("[data-cropbox]");
    const SIDE = { left: ["x", 1], right: ["x", -1], top: ["y", 1], bottom: ["y", -1] };
    main.querySelectorAll("[data-chandle]").forEach((h) => {
      const k = h.dataset.chandle, [axis, dir] = SIDE[k], cur = { ...o.crop };
      const other = { left: "right", right: "left", top: "bottom", bottom: "top" }[k];
      const apply = (v) => { cur[k] = Math.min(0.9 - cur[other], Math.max(0, v)); box.style.setProperty(`--c${k[0]}`, `${Math.round(cur[k] * 100)}%`); h.setAttribute("aria-valuenow", Math.round(cur[k] * 100)); };
      h.addEventListener("pointerdown", (e) => {
        e.preventDefault(); h.setPointerCapture(e.pointerId);
        const r = box.getBoundingClientRect(), size = axis === "x" ? r.width : r.height, start = axis === "x" ? e.clientX : e.clientY, from = cur[k];
        const move = (m) => apply(from + (dir * ((axis === "x" ? m.clientX : m.clientY) - start)) / size);
        const up = () => { h.removeEventListener("pointermove", move); h.removeEventListener("pointerup", up); send({ crop: { [k]: Math.round(cur[k] * 100) / 100 } }); };
        h.addEventListener("pointermove", move); h.addEventListener("pointerup", up);
      });
      h.addEventListener("keydown", (e) => { const d = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[e.key]; if (!d) return; e.preventDefault(); apply(cur[k] + d * 0.01 * (e.shiftKey ? 5 : 1) * (k === "left" || k === "top" ? 1 : 1)); send({ crop: { [k]: Math.round(cur[k] * 100) / 100 } }); });
    });
    main.querySelector("[data-preset]").onclick = () => send({ reset: true });
  },
};
