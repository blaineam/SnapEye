// Multi-view layouts: a picker for one-click and hotkey switching, a drag-and-resize editor with
// snapping, safe areas and per-tile style, slot assignment, motion, and auto layout.
import { esc, srcName, sceneName, colorOf, layoutTiles, switchRow, wordOf } from "./ui-lib.js";

const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const EASE = [["linear", "Linear"], ["ease_in_out", "Ease in and out"], ["ease_out", "Ease out"]];
const SLOTS = ["content", "cam1", "cam2", "cam3", "cam4", "cam5", "cam6", "cam7", "cam8"];
const sel = (name, options, value, attrs = "") => `<select ${attrs} aria-label="${esc(name)}">${options.map(([v, l, u]) => `<option value="${esc(v)}" ${v === value ? "selected" : ""}${u ? " data-no-i18n" : ""}>${esc(l)}</option>`).join("")}</select>`;
const thumbTiles = (L, cls = "") => L.tiles.map((tl) => `<div class="lt ${tl.slot === "content" ? "content" : ""}" style="left:${tl.rect.x * 100}%;top:${tl.rect.y * 100}%;width:${tl.rect.w * 100}%;height:${tl.rect.h * 100}%;z-index:${tl.z}"><span>${esc(wordOf(tl.slot))}</span></div>`).join("");

export function snapTo(v, step) { return step ? Math.round(v / step) * step : v; }
/** Snap a rectangle to the grid and, when asked, to the safe area edges. */
export function snapRect(r, { step, safe, near = 0.015 }) {
  let { x, y, w, h } = r;
  x = snapTo(x, step); y = snapTo(y, step); w = Math.max(0.02, snapTo(w, step)); h = Math.max(0.02, snapTo(h, step));
  if (safe) { const m = safe, edge = (v, t) => (Math.abs(v - t) <= near ? t : v);
    x = edge(x, m); y = edge(y, m); const r2 = edge(x + w, 1 - m); w = r2 - x; const b2 = edge(y + h, 1 - m); h = b2 - y; }
  return { x: clamp(x, 0, 1 - 0.02), y: clamp(y, 0, 1 - 0.02), w: clamp(w, 0.02, 1), h: clamp(h, 0.02, 1) };
}

export const layoutsView = {
  render(s, ctx) {
    const si = ctx.ui.selection, active = s.layout.active, remote = ctx.remote;
    const AL = s.autoLayout;
    const picker = `<div class="card"><h2>Layouts <span class="muted small">click to switch · <kbd>Shift</kbd>+<kbd>1</kbd>–<kbd>9</kbd></span></h2><div class="layouts-grid" role="group" aria-label="Layouts" data-testid="layout-picker">
      <button class="lay ${active ? "" : "on"}" data-lay="" aria-pressed="${!active}" data-testid="lay-none"><div class="laythumb"><div class="lt" style="left:0;top:0;width:100%;height:100%"><span>Scene as built</span></div></div><b>No layout (scene as built)</b></button>
      ${s.layouts.map((l, i) => `<button class="lay ${l.id === active ? "on" : ""}" data-lay="${esc(l.id)}" aria-pressed="${l.id === active}" data-testid="lay-${esc(l.id)}"><div class="laythumb">${thumbTiles(l)}</div><b${l.custom ? " data-no-i18n" : ""}>${esc(l.name)}</b>${i < 9 ? `<kbd>⇧${i + 1}</kbd>` : ""}${l.custom ? '<span class="pill small"><i></i>custom</span>' : ""}</button>`).join("")}</div>
      <div class="row" style="margin-top:12px"><label class="row small muted">Motion <input type="number" min="0" max="3000" step="100" value="${s.layout.ms}" data-lms style="width:90px" aria-label="Layout motion in milliseconds"> ms</label>${sel("Easing", EASE, s.layout.easing, "data-leasing")}<span class="pill ${s.layout.progress != null ? "info" : ""}" data-testid="lay-moving"><i></i>${s.layout.progress != null ? "moving" : active ? "in place" : "off"}</span></div></div>`;
    const auto = `<div class="card" data-testid="autolayout"><div class="stack">${switchRow("<b>Auto layout</b>", !!AL.armed, 'data-alswitch data-testid="al-switch"')}
      <p class="muted small" style="margin:0">Switches to picture in picture when a video or deck plays and back when it ends, makes a gallery when several cameras are live, and never changes more than once every 3 seconds. A layout you pick by hand holds it off.</p>
      <div class="pill ${AL.armed ? (AL.overridden ? "onair" : "info") : ""}" data-testid="al-status"><i></i>${!AL.armed ? "Off" : AL.overridden ? "Paused: you chose a layout" : "Watching"}</div>
      ${AL.armed && AL.overridden ? `<div class="banner info" style="margin:0" data-testid="al-hold"><span class="grow">You chose a layout, so auto layout is paused.</span><button class="btn small" data-act="auto_layout_resume">Resume auto layout</button></div>` : ""}</div></div>`;
    if (remote) return `<div class="grid">${picker}${auto}</div>`;
    // slot assignment for the chosen scene
    const sceneId = si.laysc && s.scenes.some((x) => x.id === si.laysc) ? si.laysc : s.program; si.laysc = sceneId;
    const layId = si.assignlay || active || s.layouts[0]?.id; const L = s.layouts.find((l) => l.id === layId) || s.layouts[0];
    const slots = s.sceneLayouts[sceneId]?.slots ?? {};
    const assign = `<div class="card" data-testid="assign"><h2>Who goes where <span class="row">${sel("Scene", s.scenes.map((x) => [x.id, x.name, 1]), sceneId, "data-laysc")}</span></h2><div class="stack">
      <div class="row small muted">Layout ${sel("Layout to assign", s.layouts.map((l) => [l.id, l.name, l.custom]), L.id, "data-assignlay")}</div>
      ${L.tiles.map((tl) => `<label class="row"><span style="width:120px"><b>${esc(wordOf(tl.slot))}</b></span>${sel("Source for this tile", [["", "— nothing —"], ...s.sources.map((x) => [x.id, x.name, 1])], slots[tl.slot] ?? "", `data-slotsrc="${esc(tl.slot)}"`)}</label>`).join("")}
      <p class="muted small" style="margin:0">Each layout is a template over named slots, so it works with whichever feeds you assign.</p></div></div>`;
    // editor
    if (!si.draft || si.draftFor !== (si.editlay ?? L.id)) { const src = s.layouts.find((l) => l.id === (si.editlay ?? L.id)) || L; si.draftFor = src.id; si.draft = { id: src.custom ? src.id : null, name: src.custom ? src.name : `${src.name} (copy)`, tiles: JSON.parse(JSON.stringify(src.tiles)) }; si.tile = 0; }
    const d = si.draft, t = d.tiles[clamp(si.tile ?? 0, 0, d.tiles.length - 1)]; si.tile = d.tiles.indexOf(t);
    const st = t?.style ?? {}, step = si.gridstep ?? 0.05, safe = si.safe ?? 0.05;
    const editor = `<div class="card" data-testid="lay-editor"><h2>Layout editor ${sel("Layout to edit", s.layouts.map((l) => [l.id, l.name, l.custom]), si.draftFor, "data-editlay")}</h2><div class="grid split"><div class="stack">
      <div class="layedit" id="layedit" data-testid="lay-canvas">${si.showsafe !== false ? `<div class="safe" style="inset:${safe * 100}%" data-testid="safe-area"></div>` : ""}${d.tiles.map((tl, i) => `<div class="lt drag ${i === si.tile ? "sel" : ""}" data-tile="${i}" tabindex="0" role="button" aria-label="Tile" aria-description="Arrow keys move, Alt plus arrows resize" style="left:${tl.rect.x * 100}%;top:${tl.rect.y * 100}%;width:${tl.rect.w * 100}%;height:${tl.rect.h * 100}%;z-index:${tl.z};border-radius:${(tl.style?.corner_radius ?? 0) * 100}cqw;${tl.style?.border ? `border:${Math.max(1, tl.style.border.width * 300)}px solid ${esc(tl.style.border.color || "#fff")};` : ""}${tl.style?.shadow ? "box-shadow:0 .6cqw 1.6cqw rgba(0,0,0,.6);" : ""}"><span>${esc(wordOf(tl.slot))}</span>${i === si.tile ? '<i class="hnd" data-handle="1"></i>' : ""}</div>`).join("")}</div>
      <div class="row"><label class="row small muted">Snap to ${sel("Grid", [["0", "no grid"], ["0.01", "1%"], ["0.025", "2.5%"], ["0.05", "5%"], ["0.1", "10%"]], String(step), "data-gridstep")}</label><label class="row small muted">Safe area ${sel("Safe area", [["0", "off"], ["0.03", "3%"], ["0.05", "5% (title safe)"], ["0.1", "10%"]], String(safe), "data-safe")}</label><label class="row small"><input type="checkbox" data-showsafe ${si.showsafe !== false ? "checked" : ""}> show guides</label></div>
      <div class="row"><label class="row small muted">Add a tile ${sel("Slot", SLOTS.filter((x) => !d.tiles.some((tl) => tl.slot === x)).map((x) => [x, wordOf(x)]), "", "data-addslot")}</label><button class="btn small" data-addtile data-testid="add-tile">Add</button><button class="btn small quiet" data-deltile ${d.tiles.length > 1 ? "" : "disabled"}>Remove this tile</button></div></div>
      <div class="stack" data-testid="tile-style"><h3 class="h3">${esc(wordOf(t.slot))}</h3>
        <label class="row small"><input type="checkbox" data-tst="border" ${st.border ? "checked" : ""}> Border</label>${st.border ? `<div class="row"><label class="f" style="flex:1">Width <input type="range" min="0.002" max="0.03" step="0.002" value="${st.border.width}" data-tstn="borderw" aria-label="Border width"></label><input type="color" data-tstc="border" value="${esc(st.border.color || "#ffffff")}" aria-label="Border colour"></div>` : ""}
        <label class="f">Rounded corners <input type="range" min="0" max="0.08" step="0.005" value="${st.corner_radius || 0}" data-tstn="corner_radius" aria-label="Corner radius"></label>
        ${["shadow", "label", "highlight_speaking", "mirror"].map((k) => `<label class="row small"><input type="checkbox" data-tst="${k}" ${st[k] ? "checked" : ""}> ${{ shadow: "Shadow", label: "Name label", highlight_speaking: "Highlight whoever is speaking", mirror: "Mirror" }[k]}</label>`).join("")}
        <label class="f">Zoom <span>${(st.zoom || 1).toFixed(2)}x</span><input type="range" min="1" max="3" step="0.05" value="${st.zoom || 1}" data-tstn="zoom" aria-label="Zoom"></label>
        <div class="nums">${["left", "top", "right", "bottom"].map((k, i) => `<label class="f">Crop ${k} %<input type="number" min="0" max="45" step="1" value="${Math.round((st.crop?.[i] || 0) * 100)}" data-crop="${i}"></label>`).join("")}</div></div></div>
      <div class="row" style="margin-top:10px"><label class="f" style="flex:1">Name <input type="text" data-layname value="${esc(d.name)}"></label><button class="btn" data-laysave data-testid="lay-save">${d.id ? "Save changes" : "Save as a new layout"}</button><button class="btn" data-laysavenew ${d.id ? "" : "hidden"}>Save as copy</button><button class="btn destructive" data-laydel ${d.id ? "" : "hidden"} data-testid="lay-delete">Delete…</button></div></div>`;
    return `<div class="grid">${picker}<div class="grid cols2">${auto}${assign}</div>${editor}</div>`;
  },
  mount(main, s, ctx) {
    const si = ctx.ui.selection, send = ctx.send, on = (q, ev, fn) => main.querySelectorAll(q).forEach((e) => e.addEventListener(ev, (x) => fn(e, x)));
    on("[data-lay]", "click", (e) => send(e.dataset.lay ? "layout:" + e.dataset.lay : "layout_clear", e.dataset.lay ? undefined : { scene: si.laysc || s.program }));
    main.querySelector("[data-lms]")?.addEventListener("change", (e) => ctx.engine.setOption("layout_ms", +e.target.value).catch((x) => { ctx.ui.error = x.message; }));
    main.querySelector("[data-leasing]")?.addEventListener("change", (e) => ctx.engine.setOption("layout_easing", e.target.value));
    if (ctx.remote) return;
    main.querySelector("[data-laysc]")?.addEventListener("change", (e) => { si.laysc = e.target.value; ctx.rerender(); });
    main.querySelector("[data-assignlay]")?.addEventListener("change", (e) => { si.assignlay = e.target.value; ctx.rerender(); });
    on("[data-slotsrc]", "change", (e) => send("layout_assign", { scene: si.laysc, slot: e.dataset.slotsrc, source: e.value || null }));
    main.querySelector("[data-editlay]")?.addEventListener("change", (e) => { si.editlay = e.target.value; ctx.rerender(); });
    const d = si.draft; if (!d) return;
    main.querySelector("[data-gridstep]").addEventListener("change", (e) => { si.gridstep = +e.target.value; ctx.rerender(); });
    main.querySelector("[data-safe]").addEventListener("change", (e) => { si.safe = +e.target.value; ctx.rerender(); });
    main.querySelector("[data-showsafe]").addEventListener("change", (e) => { si.showsafe = e.target.checked; ctx.rerender(); });
    main.querySelector("[data-addtile]").addEventListener("click", () => { const slot = main.querySelector("[data-addslot]").value; if (!slot) return; d.tiles.push({ slot, z: d.tiles.length, rect: { x: 0.3, y: 0.3, w: 0.3, h: 0.3 }, style: { border: null, corner_radius: 0, shadow: false, label: false, highlight_speaking: false, mirror: false, crop: [0, 0, 0, 0], zoom: 1 } }); si.tile = d.tiles.length - 1; ctx.rerender(); });
    main.querySelector("[data-deltile]").addEventListener("click", () => { d.tiles.splice(si.tile, 1); si.tile = 0; ctx.rerender(); });
    const t = d.tiles[si.tile], st = t.style ??= {};
    on("[data-tst]", "change", (e) => { const k = e.dataset.tst; if (k === "border") st.border = e.checked ? { width: 0.006, color: "#ffffff" } : null; else st[k] = e.checked; ctx.rerender(); });
    on("[data-tstn]", "input", (e) => { const k = e.dataset.tstn; if (k === "borderw") st.border.width = +e.value; else st[k] = +e.value; });
    on("[data-tstn]", "change", () => ctx.rerender());
    main.querySelector("[data-tstc]")?.addEventListener("input", (e) => (st.border.color = e.target.value));
    on("[data-crop]", "change", (e) => { st.crop = st.crop || [0, 0, 0, 0]; st.crop[+e.dataset.crop] = clamp(+e.value, 0, 45) / 100; ctx.rerender(); });
    main.querySelector("[data-layname]").addEventListener("input", (e) => (d.name = e.target.value));
    const payload = (asNew) => ({ id: asNew ? null : d.id, name: d.name, tiles: d.tiles });
    const after = () => { ctx.ui.error = null; };
    main.querySelector("[data-laysave]").addEventListener("click", () => { after(); send("layout_save", payload(false)).then(() => { if (!ctx.ui.error) { const L = ctx.engine.state().layouts; if (!d.id) { si.editlay = L.at(-1).id; si.draftFor = null; } ctx.rerender(); } }); });
    main.querySelector("[data-laysavenew]")?.addEventListener("click", () => { after(); send("layout_save", payload(true)).then(() => { if (!ctx.ui.error) { si.editlay = ctx.engine.state().layouts.at(-1).id; si.draftFor = null; ctx.rerender(); } }); });
    main.querySelector("[data-alswitch]")?.addEventListener("change", (e) => Promise.resolve(send("auto_layout", e.target.checked)).finally(() => ctx.rerender()));
    main.querySelector("[data-laydel]")?.addEventListener("click", async () => (await ctx.ask('Delete "{1}"?', d.name, "", "Delete")) && send("layout_delete", d.id).then(() => { si.editlay = null; si.draftFor = null; ctx.rerender(); }));
    // canvas: drag, resize, keyboard, with snapping
    const cv = main.querySelector("#layedit"), step = si.gridstep ?? 0.05, safe = si.safe ?? 0.05;
    cv.querySelectorAll(".lt.drag").forEach((el) => {
      const i = +el.dataset.tile;
      el.addEventListener("pointerdown", (e) => {
        e.preventDefault(); si.tile = i; const handle = e.target.dataset.handle, box = cv.getBoundingClientRect(), r0 = { ...d.tiles[i].rect }; let r = r0; ctx.ui.dragging = true; el.setPointerCapture(e.pointerId);
        cv.querySelectorAll(".lt.drag").forEach((x) => x.classList.toggle("sel", x === el));
        const move = (m) => { const dx = (m.clientX - e.clientX) / box.width, dy = (m.clientY - e.clientY) / box.height;
          r = snapRect(handle ? { ...r0, w: r0.w + dx, h: r0.h + dy } : { ...r0, x: r0.x + dx, y: r0.y + dy }, { step, safe });
          Object.assign(el.style, { left: r.x * 100 + "%", top: r.y * 100 + "%", width: r.w * 100 + "%", height: r.h * 100 + "%" }); };
        const up = () => { el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); ctx.ui.dragging = false; d.tiles[i].rect = r; ctx.rerender(); };
        el.addEventListener("pointermove", move); el.addEventListener("pointerup", up);
      });
      el.addEventListener("keydown", (e) => {
        const dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!dir) return; e.preventDefault();
        const k = (e.shiftKey ? 5 : 1) * (step || 0.01), r = { ...d.tiles[i].rect }; if (e.altKey) { r.w += dir[0] * k; r.h += dir[1] * k; } else { r.x += dir[0] * k; r.y += dir[1] * k; }
        d.tiles[i].rect = { x: clamp(r.x, 0, 0.98), y: clamp(r.y, 0, 0.98), w: clamp(r.w, 0.02, 1), h: clamp(r.h, 0.02, 1) }; si.tile = i; ctx.rerender(); main.querySelector(`.lt.drag[data-tile="${i}"]`)?.focus();
      });
    });
  },
};
