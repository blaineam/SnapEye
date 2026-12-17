// A brand mark (the "bug"): a small logo in a corner of the program, with its own fade, outputs and
// opacity. The card sets it up, shows where it will sit, and puts it up or down with its fade.
import { esc, chooseFile, canChoose, switchRow } from "./ui-lib.js";

export const ANCHORS = [["top_left", "Top left"], ["top_center", "Top centre"], ["top_right", "Top right"], null, null, null, ["bottom_left", "Bottom left"], ["bottom_center", "Bottom centre"], ["bottom_right", "Bottom right"]];
const OUTPUTS = [["stream", "Stream"], ["recording", "Recording"], ["virtual_camera", "Virtual camera"], ["ndi", "Network video"], ["srt", "SRT"], ["preview", "Preview"]];

/** Where a mark sits in a picture, as CSS percentages (size is of the width; the mark is square for the preview). */
export function markBox(m, safe = 0) {
  const margin = (m.margin_pct ?? 2) + safe * 100, size = m.size_pct ?? 10, aspect = 16 / 9;
  const h = size * aspect, [v, hz] = [m.anchor.startsWith("top") ? "top" : "bottom", m.anchor.endsWith("left") ? "left" : m.anchor.endsWith("right") ? "right" : "center"];
  const css = [`width:${size}%`, `height:${size}%`, v === "top" ? `top:${margin * aspect}%` : `bottom:${margin * aspect}%`];
  css.push(hz === "left" ? `left:${margin}%` : hz === "right" ? `right:${margin}%` : "left:50%;transform:translateX(-50%)");
  void h;
  return css.join(";");
}
const SAFE = { off: 0, action: 0.035, title: 0.05 };
/** The mark itself: its picture when the engine could read it, else a coloured square. */
export const markEl = (m, safe, opacity, testid) => m.thumb
  ? `<img class="bugmark pic" ${testid ? `data-testid="${testid}"` : ""} src="${esc(m.thumb)}" alt="" style="${markBox(m, safe)};opacity:${(+opacity).toFixed(2)}">`
  : `<span class="bugmark" ${testid ? `data-testid="${testid}"` : ""} style="${markBox(m, safe)};opacity:${(+opacity).toFixed(2)}" aria-hidden="true"></span>`;
export const safeOf = (b) => SAFE[b?.safeArea] ?? 0;

/** The mark drawn over a program tile, so the operator sees it where it will be. */
export function bugOverlay(s) {
  const B = s.bug; if (!B) return "";
  return B.marks.filter((m) => m.visible).map((m) => markEl(m, safeOf(B), m.alpha * m.opacity, "bug-on-air")).join("");
}

export function brandCard(s, ctx) {
  const B = s.bug; if (!B || ctx.remote) return "";
  const sel = ctx.ui.selection, m = B.marks.find((x) => x.id === sel.mark) ?? B.marks[0];
  if (m) sel.mark = m.id;
  return `<div class="card" data-testid="brand-card"><h2>Brand mark <span class="pill ${m?.visible ? "onair" : ""}" data-testid="bug-state"><i></i>${!m ? "None" : m.visible ? (m.enabled ? "On" : "Fading out") : m.enabled ? "Waiting" : "Off"}</span></h2><div class="stack">
    <p class="muted small" style="margin:0">A small logo in a corner of the picture. It stays when scenes change, and each output can show it or not.</p>
    ${B.marks.length > 1 ? `<div class="seg" role="radiogroup" aria-label="Which mark">${B.marks.map((x) => `<button role="radio" aria-checked="${x.id === m.id}" data-bugpick="${esc(x.id)}">${esc(x.id)}</button>`).join("")}</div>` : ""}
    <div class="row"><input type="text" data-bugimage placeholder="C:\\Brand\\logo.png (PNG, SVG or WebP)" value="${esc(m?.image ?? "")}" aria-label="Path of the logo picture" style="flex:1">${canChoose() ? `<button class="btn" data-bugchoose data-testid="bug-choose">Choose…</button>` : ""}<button class="btn" data-bugimagego data-testid="bug-image-go">${m ? "Use this picture" : "Add the mark"}</button></div>
    ${m ? `<div class="bugrow"><div><div class="muted small">Corner</div><div class="anchors" role="radiogroup" aria-label="Corner">${ANCHORS.map((a) => a ? `<button role="radio" aria-checked="${m.anchor === a[0]}" aria-label="${a[1]}" data-anchor="${a[0]}" data-testid="anchor-${a[0]}" title="${a[1]}"></button>` : `<i></i>`).join("")}</div></div>
      <div class="bugpreview" data-testid="bug-preview" aria-label="Where the mark sits">${markEl(m, safeOf(B), m.opacity, "bug-preview-mark")}</div></div>
    <label class="f">Size <span data-testid="bug-size-val">${m.size_pct}%</span><input type="range" min="1" max="50" step="1" value="${m.size_pct}" data-bugnum="size_pct" aria-label="Size, percent of the picture width"></label>
    <label class="f">Distance from the edge <span>${m.margin_pct}%</span><input type="range" min="0" max="20" step="0.5" value="${m.margin_pct}" data-bugnum="margin_pct" aria-label="Distance from the edge"></label>
    <label class="f">Opacity <span>${Math.round(m.opacity * 100)}%</span><input type="range" min="0" max="1" step="0.05" value="${m.opacity}" data-bugnum="opacity" aria-label="Opacity"></label>
    <div class="row"><label class="f small">Fade in (ms)<input type="number" min="0" max="5000" step="100" value="${m.fade_in_ms}" data-bugnum="fade_in_ms" style="width:90px"></label><label class="f small">Fade out (ms)<input type="number" min="0" max="5000" step="100" value="${m.fade_out_ms}" data-bugnum="fade_out_ms" style="width:90px"></label></div>
    <fieldset class="outs"><legend class="muted small">Show it on</legend><div class="row">${OUTPUTS.map(([k, l]) => `<label class="row small"><input type="checkbox" data-bugout="${k}" ${m.outputs?.[k] !== false ? "checked" : ""}> ${l}</label>`).join("")}</div></fieldset>
    <label class="row"><input type="checkbox" data-bugnum="only_while_live" ${m.only_while_live ? "checked" : ""}> Only while the stream is live ${B.live ? '<span class="pill small ok"><i></i>live now</span>' : ""}</label>
    <div data-testid="bug-live-row"><div class="small muted">Until Studio streams by itself, say when you are live:</div>${switchRow("We are live", !!B.live, 'data-buglive data-testid="bug-live"')}</div>
    <label class="f">Keep clear of the screen edges<select data-bugsafe aria-label="Safe area">${[["off", "No"], ["action", "Action safe (3.5%)"], ["title", "Title safe (5%)"]].map(([v, l]) => `<option value="${v}" ${B.safeArea === v ? "selected" : ""}>${l}</option>`).join("")}</select></label>
    <div class="row between"><button class="btn ${m.enabled ? "onair" : ""}" data-bugtoggle data-testid="bug-toggle" aria-pressed="${!!m.enabled}">${m.enabled ? "Hide" : "Show"}</button><button class="btn destructive" data-bugclear data-testid="bug-clear">Remove this mark</button></div>` : ""}
  </div></div>`;
}

export function mountBrand(main, s, ctx) {
  const B = s.bug; if (!B) return;
  const m = B.marks.find((x) => x.id === ctx.ui.selection.mark) ?? B.marks[0], send = ctx.send;
  main.querySelectorAll("[data-bugpick]").forEach((b) => b.addEventListener("click", () => { ctx.ui.selection.mark = b.dataset.bugpick; ctx.rerender(); }));
  main.querySelector("[data-bugchoose]")?.addEventListener("click", async () => {
    try { const [p] = (await chooseFile("image")) ?? []; if (p) { main.querySelector("[data-bugimage]").value = p; send("bug_set", { ...(m ? { mark: m.id } : {}), image: p }); } }
    catch (e) { ctx.fail(e); }
  });
  main.querySelector("[data-bugimagego]")?.addEventListener("click", () => { const v = main.querySelector("[data-bugimage]").value.trim(); if (v) send("bug_set", { ...(m ? { mark: m.id } : {}), image: v }); });
  if (!m) return;
  main.querySelectorAll("[data-anchor]").forEach((b) => b.addEventListener("click", () => send("bug_set", { mark: m.id, anchor: b.dataset.anchor })));
  main.querySelectorAll("[data-bugnum]").forEach((e) => e.addEventListener("change", () => send("bug_set", { mark: m.id, [e.dataset.bugnum]: e.type === "checkbox" ? e.checked : +e.value })));
  main.querySelectorAll("[data-bugout]").forEach((e) => e.addEventListener("change", () => send("bug_set", { mark: m.id, outputs: { [e.dataset.bugout]: e.checked } })));
  main.querySelector("[data-buglive]")?.addEventListener("change", (e) => Promise.resolve(send("live", { on: e.target.checked })).finally(() => ctx.rerender()));
  main.querySelector("[data-bugsafe]")?.addEventListener("change", (e) => send("bug_set", { mark: m.id, safe_area: e.target.value }));
  main.querySelector("[data-bugtoggle]")?.addEventListener("click", () => send("bug_enable", { mark: m.id, on: !m.enabled }));
  main.querySelector("[data-bugclear]")?.addEventListener("click", async () => { if (!(await ctx.ask("Remove this mark?", String(m.image ?? m.id).split(/[\\/]/).pop(), "", "Remove this mark"))) return; send("bug_clear", { mark: m.id }); ctx.ui.selection.mark = null; });
}
