// Presentation mode: slides, songs and scripture, outputs, stage display, looks and a phone clicker.
// Optional: the tab exists only when it has been turned on in Setup.
import { esc, fmtTime } from "./ui-lib.js";

const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const KINDS = { announce: "Announcement", song: "Song", scripture: "Scripture", deck: "Deck", media: "Media" };
const FONTS = { serif: "Georgia, 'Times New Roman', serif", sans: "system-ui, 'Segoe UI', sans-serif", mono: "ui-monospace, monospace" };
const OUT_KIND = { display: "Screen", browser: "Any browser or TV", ndi: "NDI", cast: "Chromecast", airplay: "AirPlay" };
const CONTENT = [["slides", "Slides"], ["stage", "Stage display"], ["key", "Key (lower third)"]];
const SUBS = [["run", "Run"], ["songs", "Songs and scripture"], ["outputs", "Outputs"], ["stage", "Stage display"], ["looks", "Looks"]];

const look = (P) => P.looks.find((l) => l.id === P.look) || P.looks[0];
const liveSlide = (P) => { const it = P.playlist.find((x) => x.id === P.live.item); return it ? { item: it, slide: it.slides[P.live.slide] } : null; };
function nextSlide(P) {
  const flat = P.playlist.flatMap((it) => it.slides.map((sl, i) => ({ item: it, slide: sl, i })));
  const k = flat.findIndex((f) => f.item.id === P.live.item && f.i === P.live.slide);
  return flat[k + 1] || (P.live.item === null ? flat[0] : null);
}
/** A slide drawn at any size (container query units). */
export function thumb(P, slide, opts = {}) {
  const L = look(P), c = P.live.cleared;
  const text = slide && !(opts.live && c.text) ? slide.text : "";
  const black = opts.live && P.live.black;
  return `<div class="slide ${opts.cls || ""}" style="background:${black ? "#000" : opts.key ? "transparent" : L.bg};color:${L.color};font-family:${FONTS[L.font] || FONTS.serif}" ${opts.testid ? `data-testid="${opts.testid}"` : ""}>${opts.key ? '<span class="keytag">key</span>' : ""}<div class="slide-text">${esc(black ? "" : text).replace(/\n/g, "<br>")}</div></div>`;
}
function stageThumb(P) {
  const cur = liveSlide(P), nx = nextSlide(P);
  return `<div class="stagebox">${P.stage.elements.map((e) => `<div class="stel ${e.kind}" style="left:${e.rect[0] * 100}%;top:${e.rect[1] * 100}%;width:${e.rect[2] * 100}%;height:${e.rect[3] * 100}%"><b>${e.kind}</b><span>${esc({ current: cur?.slide.text ?? "", next: nx?.slide.text ?? "(end)", notes: cur?.slide.notes ?? "", clock: "10:42", timer: P.countdownLeft != null ? fmtTime(P.countdownLeft) : "0:00" }[e.kind] ?? "")}</span></div>`).join("")}</div>`;
}

function runView(s, ctx) {
  const P = s.presentation, cur = liveSlide(P), nx = nextSlide(P), sel = P.playlist.find((x) => x.id === ctx.ui.selection.pitem) || P.playlist[0];
  if (sel) ctx.ui.selection.pitem = sel.id;
  const remote = ctx.remote;
  if (remote) return `<div class="clicker" data-testid="clicker"><div class="grid cols2"><div><div class="mon-head pgm"><span>On screen</span></div>${thumb(P, cur?.slide, { live: true, testid: "live-slide" })}</div><div><div class="mon-head"><span>Next</span></div>${thumb(P, nx?.slide)}</div></div>
    <div class="takebar"><button class="btn big" data-pstep="-1" data-testid="clk-prev">Back</button><button class="btn primary big" data-pstep="1" data-testid="clk-next">Next</button></div>
    <div class="row" style="justify-content:center"><button class="btn" data-pclear="text">Clear text</button><button class="btn" data-pclear="black" aria-pressed="${P.live.black}">Black</button><button class="btn" data-pclear="all">Clear all</button></div>
    <div class="row" style="justify-content:center">${P.triggers.map((t) => `<button class="btn small" data-ptrig="${t.id}">${esc(t.label)}</button>`).join("")}</div></div>`;
  return `<div class="grid"><div class="card"><div class="row between"><div class="row" data-testid="trigger-bar" role="group" aria-label="Quick triggers">${P.triggers.map((t) => `<button class="btn small" data-ptrig="${t.id}">${esc(t.label)}</button>`).join("")}</div>
      <div class="row"><span class="muted small">Livestream</span><button class="btn small ${P.program.on ? "primary" : ""}" data-pprog="toggle" aria-pressed="${P.program.on}" data-testid="prog-toggle">${P.program.on ? "On the stream" : "Not on the stream"}</button>${sel2("Stream mode", [["lower", "Lower third"], ["luma", "Luma key"], ["full", "Full screen"]], P.program.mode, "data-pprogmode")}</div></div></div>
    <div class="grid cols2"><div class="mon-wrap"><div class="mon-head pgm"><span>On screen</span><span class="muted small" data-testid="live-where">${cur ? esc(cur.item.name) + " · " + (P.live.slide + 1) : "nothing"}</span></div>${thumb(P, cur?.slide, { live: true, testid: "live-slide" })}
      <div class="row"><button class="btn" data-pstep="-1" data-testid="prev">Previous</button><button class="btn primary" data-pstep="1" data-testid="next">Next slide <kbd>→</kbd></button>
        <span class="muted small">Clear</span><button class="btn small" data-pclear="text" aria-pressed="${P.live.cleared.text}">Text</button><button class="btn small" data-pclear="media" aria-pressed="${P.live.cleared.media}">Media</button><button class="btn small" data-pclear="props" aria-pressed="${P.live.cleared.props}">Props</button><button class="btn small" data-pclear="all" data-testid="clear-all">All</button><button class="btn small" data-pclear="black" aria-pressed="${P.live.black}" data-testid="black">Black</button></div></div>
      <div class="mon-wrap"><div class="mon-head"><span>Next</span></div>${thumb(P, nx?.slide, { testid: "next-slide" })}
        <div class="row"><input type="number" min="1" value="300" data-cdsec style="width:90px" aria-label="Countdown seconds"><button class="btn small" data-pcount>Countdown</button><span class="pill ${P.countdownLeft != null ? "onair" : ""}" data-testid="countdown"><i></i>${P.countdownLeft != null ? fmtTime(P.countdownLeft) : "no countdown"}</span></div></div></div>
    <div class="grid split"><div class="card"><h2>${esc(sel?.name ?? "Playlist is empty")} <span class="muted small">${sel ? KINDS[sel.kind] : ""}</span></h2>
      ${sel ? `<div class="slidegrid" data-testid="slide-grid">${sel.slides.map((sl, i) => `<div class="slidecell ${P.live.item === sel.id && P.live.slide === i ? "live" : ""}"><button class="slidebtn" data-pgo="${sel.id}:${i}" aria-label="Show slide ${i + 1}: ${esc(sl.text.slice(0, 40))}">${thumb(P, sl)}</button>
        <textarea class="slide-edit hide-remote" data-pedit="${sel.id}:${i}" aria-label="Edit slide ${i + 1}" rows="2">${esc(sl.text)}</textarea></div>`).join("")}</div>` : `<div class="empty">Add a song, scripture, an announcement or a deck.</div>`}</div>
      <div class="card"><h2>Playlist</h2><div class="stack" data-testid="playlist">${P.playlist.map((it, i) => `<div class="layerrow" role="option" aria-selected="${it.id === sel?.id}" data-pitem="${it.id}"><span class="pill small"><i></i>${KINDS[it.kind]}</span><span class="grow">${esc(it.name)}</span><button class="btn small quiet" data-pmove="${i}:-1" aria-label="Move up">↑</button><button class="btn small quiet" data-pmove="${i}:1" aria-label="Move down">↓</button><button class="btn small quiet" data-prem="${it.id}" aria-label="Remove ${esc(it.name)}">✕</button></div>`).join("") || `<div class="empty">Nothing yet.</div>`}
        <div class="row"><input type="text" data-announce placeholder="Type an announcement" aria-label="Announcement text" style="flex:1"><button class="btn small" data-announceadd>Add</button></div>
        <label class="btn small" style="cursor:pointer">Import a deck<input type="file" accept=".pptx,.pdf,.key" data-import hidden></label><span class="muted small">PowerPoint or PDF. Keynote and Google Slides: export to PowerPoint or PDF first.</span></div></div></div></div>`;
}
const sel2 = (name, options, value, attrs = "") => `<select ${attrs} aria-label="${esc(name)}">${options.map(([v, l]) => `<option value="${esc(v)}" ${v === value ? "selected" : ""}>${esc(l)}</option>`).join("")}</select>`;

function songsView(s, ctx) {
  const P = s.presentation, si = ctx.ui.selection;
  const song = P.songs.find((x) => x.id === si.song) || null;
  const key = song?.id ?? "new";
  if (si.draftFor !== key) { si.draftFor = key; si.draft = JSON.parse(JSON.stringify(song || { id: "", title: "", author: "", ccli: "", sections: [{ id: "n1", name: "Verse 1", text: "" }], arrangement: ["n1"] })); }
  const draft = si.draft;
  return `<div class="grid cols2"><div class="card"><h2>Songs <button class="btn small" data-songnew data-testid="song-new">New song</button></h2><div class="stack">${P.songs.map((x) => `<div class="layerrow" role="option" aria-selected="${x.id === song?.id}" data-song="${x.id}"><span class="grow"><b>${esc(x.title)}</b> <span class="muted small">${esc(x.author)}${x.ccli ? " · CCLI " + esc(x.ccli) : ""}</span></span><button class="btn small" data-songadd="${x.id}">Add to playlist</button></div>`).join("") || '<div class="empty">No songs yet.</div>'}</div>
      <h2 style="margin-top:16px">Scripture</h2><div class="stack"><div class="row"><input type="text" data-ref placeholder="John 3:16" aria-label="Scripture reference" style="flex:1">${sel2("Translation", P.translations.map((t) => [t.id, t.name]), P.translations[0]?.id, "data-trans")}<button class="btn small primary" data-scradd data-testid="scr-add">Add</button></div><p class="muted small" style="margin:0">Public-domain translations are built in. Add a licensed translation you own from its file; Studio holds no licence for you.</p></div>
      <h2 style="margin-top:16px">Usage log <span class="muted small">for your CCLI report</span></h2><div class="small" data-testid="usage">${P.usage.map((u) => `<div>${esc(u.title)} <span class="muted">${fmtTime(u.at)}</span></div>`).join("") || '<span class="muted">Songs appear here once they are shown.</span>'}</div></div>
    <div class="card" data-testid="song-editor"><h2>${song ? "Edit song" : "New song"}</h2><div class="stack">
      <label class="f">Title<input type="text" data-sf="title" value="${esc(draft.title)}"></label><div class="row"><label class="f" style="flex:1">Author<input type="text" data-sf="author" value="${esc(draft.author)}"></label><label class="f" style="width:120px">CCLI number<input type="text" data-sf="ccli" value="${esc(draft.ccli)}"></label></div>
      ${draft.sections.map((x, i) => `<div class="stack" data-sec="${esc(x.id)}"><div class="row"><input type="text" data-secname value="${esc(x.name)}" aria-label="Section ${i + 1} name" style="width:140px"><button class="btn small quiet" data-secadd="${esc(x.id)}">Add to the order</button><button class="btn small quiet" data-secdel="${esc(x.id)}" aria-label="Delete section ${esc(x.name)}">✕</button></div><textarea data-sectext rows="3" aria-label="Lyrics of ${esc(x.name)}">${esc(x.text)}</textarea></div>`).join("")}
      <div class="row"><button class="btn small" data-secnew>Add a section</button></div>
      <div><div class="muted small">Order (verse and chorus order)</div><div class="row" data-testid="arrangement">${draft.arrangement.map((a, i) => `<span class="pill"><i></i>${esc(draft.sections.find((x) => x.id === a)?.name ?? a)} <button class="btn small quiet" data-arrdel="${i}" aria-label="Remove from the order">✕</button></span>`).join("") || '<span class="muted small">Empty</span>'}</div></div>
      <div class="row"><button class="btn primary" data-songsave data-testid="song-save">Save song</button></div></div></div></div>`;
}

function outputsView(s) {
  const P = s.presentation;
  return `<div class="grid"><p class="muted" style="margin:0">Choose where each output goes. Only outputs this computer can do are listed. Turn one on to see it live.</p>
    <div class="grid cols2" data-testid="outputs">${P.outputs.map((o) => `<div class="card" data-out="${o.id}"><h2>${esc(o.name)} <span class="pill ${o.on ? "ok" : ""}" data-testid="out-state-${o.id}"><i></i>${o.on ? "On" : "Off"}</span></h2><div class="stack">
      <div class="muted small">${OUT_KIND[o.kind] ?? o.kind}${o.address ? ` · <code>${esc(o.address)}</code>` : ""}</div>
      ${o.content === "stage" ? stageThumb(P) : thumb(P, liveSlide(P)?.slide, { live: true, key: o.content === "key" })}
      <div class="row"><label class="row"><input type="checkbox" data-outon="${o.id}" ${o.on ? "checked" : ""}> Show on this output</label>${sel2("What it shows", CONTENT, o.content, `data-outcontent="${o.id}"`)}${o.kind === "display" ? `<button class="btn small" data-ident="${o.id}" data-testid="ident-${o.id}">Identify</button>` : ""}</div>
      ${o.identify ? `<div class="banner info" style="margin:0" data-testid="ident-banner" role="status">The number ${esc(o.id.replace("o", ""))} is on that screen for a moment.</div>` : ""}</div></div>`).join("")}</div></div>`;
}

function stageView(s, ctx) {
  const P = s.presentation;
  return `<div class="grid split"><div class="card"><h2>Stage display <span class="muted small">what the people on stage see</span></h2><div class="stagecv" id="stagecv" data-testid="stage-canvas">${P.stage.elements.map((e, i) => `<div class="stel ${e.kind} drag" data-sel="${i}" tabindex="0" role="button" aria-label="${e.kind}. Arrow keys move, Alt plus arrows resize" style="left:${e.rect[0] * 100}%;top:${e.rect[1] * 100}%;width:${e.rect[2] * 100}%;height:${e.rect[3] * 100}%"><b>${e.kind}</b></div>`).join("")}</div>
    <p class="muted small">Drag an element to move it, or use the arrow keys; <kbd>Alt</kbd>+arrows resize.</p></div>
    <div class="card"><h2>Elements</h2><div class="stack">${["current", "next", "notes", "clock", "timer"].map((k) => `<label class="row"><input type="checkbox" data-stel="${k}" ${P.stage.elements.some((e) => e.kind === k) ? "checked" : ""}> ${k[0].toUpperCase() + k.slice(1)}</label>`).join("")}</div>
    <h2 style="margin-top:14px">Preview</h2>${stageThumb(P)}</div></div>`;
}

function looksView(s, ctx) {
  const P = s.presentation, cur = look(P), d = ctx.ui.selection.lookdraft || { font: cur.font, bg: cur.bg, color: cur.color };
  const sample = { id: "x", text: "Amazing grace, how sweet the sound" };
  return `<div class="grid cols2"><div class="card"><h2>Looks <span class="muted small">backgrounds, fonts, colours</span></h2><div class="stack">${P.looks.map((l) => `<div class="layerrow" role="option" aria-selected="${l.id === P.look}" data-look="${l.id}"><span class="swatch" style="background:${l.bg}"></span><span class="grow">${esc(l.name)}</span><span class="muted small">${esc(l.font)}</span>${l.id === P.look ? '<span class="pill ok"><i></i>in use</span>' : ""}</div>`).join("")}</div>
    <h2 style="margin-top:14px">Save a new look</h2><div class="stack"><label class="f">Name<input type="text" data-lkname placeholder="Christmas"></label><div class="row">${sel2("Font", [["serif", "Serif"], ["sans", "Sans"], ["mono", "Mono"]], d.font, "data-lkfont")}<label class="row small">Background <input type="color" data-lkbg value="${esc(d.bg)}"></label><label class="row small">Text <input type="color" data-lkcolor value="${esc(d.color)}"></label></div><button class="btn primary" data-looksave data-testid="look-save">Save look</button></div></div>
    <div class="mon-wrap"><div class="mon-head"><span>Preview</span></div><div class="slide" style="background:${esc(d.bg)};color:${esc(d.color)};font-family:${FONTS[d.font]}" data-testid="look-preview"><div class="slide-text">${esc(sample.text)}</div></div></div></div>`;
}

export const presentationView = {
  render(s, ctx) {
    const P = s.presentation; if (!P?.enabled) return `<div class="card"><div class="empty">Presentations are off. Turn them on in Setup.</div></div>`;
    const sub = ctx.remote ? "run" : (ctx.ui.selection.psub || "run");
    const nav = ctx.remote ? "" : `<div class="seg" role="radiogroup" aria-label="Presentation sections" style="margin-bottom:14px">${SUBS.map(([k, l]) => `<button role="radio" aria-checked="${sub === k}" data-psub="${k}">${l}</button>`).join("")}</div>`;
    return nav + { run: runView, songs: songsView, outputs: outputsView, stage: stageView, looks: looksView }[sub](s, ctx);
  },
  mount(main, s, ctx) {
    const P = s.presentation, si = ctx.ui.selection, send = ctx.send; if (!P?.enabled) return;
    const on = (sel, ev, fn) => main.querySelectorAll(sel).forEach((e) => e.addEventListener(ev, (x) => fn(e, x)));
    on("[data-psub]", "click", (e) => { si.psub = e.dataset.psub; ctx.rerender(); });
    on("[data-pgo]", "click", (e) => { const [item, i] = e.dataset.pgo.split(":"); send("pres_goto", { item, slide: +i }); });
    on("[data-pstep]", "click", (e) => send("pres_step", +e.dataset.pstep));
    on("[data-pclear]", "click", (e) => send("pres_clear", e.dataset.pclear));
    on("[data-ptrig]", "click", (e) => send("pres_trigger", e.dataset.ptrig));
    on("[data-pitem]", "click", (e, ev) => { if (ev.target.closest("button")) return; si.pitem = e.dataset.pitem; ctx.rerender(); });
    on("[data-pmove]", "click", (e) => { const [index, by] = e.dataset.pmove.split(":").map(Number); send("pres_item_move", { index, by }); });
    on("[data-prem]", "click", (e) => send("pres_item_remove", e.dataset.prem));
    on("[data-pedit]", "change", (e) => { const [item, i] = e.dataset.pedit.split(":"); send("pres_slide_edit", { item, slide: +i, text: e.value }); });
    main.querySelector("[data-pcount]")?.addEventListener("click", () => send("pres_countdown", +main.querySelector("[data-cdsec]").value));
    main.querySelector("[data-announceadd]")?.addEventListener("click", () => { const i = main.querySelector("[data-announce]"); ctx.ui.error = null; send("pres_announce_add", i.value).then(() => { if (!ctx.ui.error) i.value = ""; }); });
    main.querySelector("[data-import]")?.addEventListener("change", (e) => { const f = e.target.files[0]; if (f) send("pres_import", { name: f.name, size: f.size }); });
    main.querySelector("[data-pprog]")?.addEventListener("click", () => send("pres_program", { on: !P.program.on }));
    main.querySelector("[data-pprogmode]")?.addEventListener("change", (e) => send("pres_program", { mode: e.target.value }));
    // songs and scripture
    on("[data-song]", "click", (e, ev) => { if (ev.target.closest("button")) return; si.song = e.dataset.song; ctx.rerender(); });
    on("[data-songadd]", "click", (e) => send("pres_song_add", e.dataset.songadd));
    main.querySelector("[data-songnew]")?.addEventListener("click", () => { si.song = null; si.draftFor = null; ctx.rerender(); });
    main.querySelector("[data-scradd]")?.addEventListener("click", () => send("pres_scripture_add", { ref: main.querySelector("[data-ref]").value, translation: main.querySelector("[data-trans]").value }));
    const ed = main.querySelector('[data-testid="song-editor"]');
    if (ed) {
      const d = si.draft;
      ed.querySelectorAll("[data-sf]").forEach((e) => e.addEventListener("input", () => (d[e.dataset.sf] = e.value)));
      ed.querySelectorAll("[data-sec]").forEach((b) => {
        const sec = d.sections.find((x) => x.id === b.dataset.sec);
        b.querySelector("[data-secname]").addEventListener("input", (e) => (sec.name = e.target.value));
        b.querySelector("[data-sectext]").addEventListener("input", (e) => (sec.text = e.target.value));
      });
      ed.querySelectorAll("[data-secadd]").forEach((b) => b.addEventListener("click", () => { d.arrangement.push(b.dataset.secadd); ctx.rerender(); }));
      ed.querySelectorAll("[data-arrdel]").forEach((b) => b.addEventListener("click", () => { d.arrangement.splice(+b.dataset.arrdel, 1); ctx.rerender(); }));
      ed.querySelector("[data-secnew]").addEventListener("click", () => { const id = "n" + (d.sections.length + 1) + Date.now() % 1000; d.sections.push({ id, name: `Section ${d.sections.length + 1}`, text: "" }); d.arrangement.push(id); ctx.rerender(); });
      ed.querySelectorAll("[data-secdel]").forEach((b) => b.addEventListener("click", () => { d.sections = d.sections.filter((x) => x.id !== b.dataset.secdel); d.arrangement = d.arrangement.filter((a) => a !== b.dataset.secdel); ctx.rerender(); }));
      ed.querySelector("[data-songsave]").addEventListener("click", () => { const wasNew = !d.id; ctx.ui.error = null; send("pres_song_save", d).then(() => { if (wasNew && !ctx.ui.error) { si.song = ctx.engine.state().presentation.songs.at(-1)?.id; si.draftFor = null; } ctx.rerender(); }); });
    }
    // outputs
    on("[data-outon]", "change", (e) => send("pres_output", { id: e.dataset.outon, on: e.checked }));
    on("[data-outcontent]", "change", (e) => send("pres_output", { id: e.dataset.outcontent, content: e.value }));
    on("[data-ident]", "click", (e) => { send("pres_identify", e.dataset.ident); setTimeout(() => send("pres_identify_stop"), 3000); });
    // looks
    on("[data-look]", "click", (e) => send("pres_look_apply", e.dataset.look));
    const dr = () => (si.lookdraft = { font: main.querySelector("[data-lkfont]").value, bg: main.querySelector("[data-lkbg]").value, color: main.querySelector("[data-lkcolor]").value });
    ["font", "bg", "color"].forEach((k) => main.querySelector(`[data-lk${k}]`)?.addEventListener("input", () => { dr(); const p = main.querySelector('[data-testid="look-preview"]'); const d = si.lookdraft; Object.assign(p.style, { background: d.bg, color: d.color, fontFamily: FONTS[d.font] }); }));
    main.querySelector("[data-looksave]")?.addEventListener("click", () => send("pres_look_save", { name: main.querySelector("[data-lkname]").value, ...dr() }).then(() => { si.lookdraft = null; }));
    // stage layout
    const cv = main.querySelector("#stagecv");
    if (cv) {
      const els = () => P.stage.elements.map((e) => ({ ...e, rect: [...e.rect] }));
      on("[data-stel]", "change", (e) => { const l = els(); const k = e.dataset.stel; if (e.checked) l.push({ id: "e" + Date.now(), kind: k, rect: [0.1, 0.1, 0.3, 0.3] }); else l.splice(l.findIndex((x) => x.kind === k), 1); send("pres_stage_set", l); });
      cv.querySelectorAll(".stel").forEach((el) => {
        const i = +el.dataset.sel;
        el.addEventListener("pointerdown", (e) => {
          e.preventDefault(); const box = cv.getBoundingClientRect(), r0 = [...P.stage.elements[i].rect]; let r = r0; ctx.ui.dragging = true; el.setPointerCapture(e.pointerId);
          const move = (m) => { const dx = (m.clientX - e.clientX) / box.width, dy = (m.clientY - e.clientY) / box.height; r = [clamp(r0[0] + dx, 0, 1 - r0[2]), clamp(r0[1] + dy, 0, 1 - r0[3]), r0[2], r0[3]]; Object.assign(el.style, { left: r[0] * 100 + "%", top: r[1] * 100 + "%" }); };
          const up = () => { el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); ctx.ui.dragging = false; const l = els(); l[i].rect = r; send("pres_stage_set", l).then(() => ctx.rerender()); };
          el.addEventListener("pointermove", move); el.addEventListener("pointerup", up);
        });
        el.addEventListener("keydown", (e) => {
          const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!d) return; e.preventDefault();
          const st = e.shiftKey ? 0.05 : 0.01, l = els(), r = l[i].rect; if (e.altKey) { r[2] = clamp(r[2] + d[0] * st, 0.05, 1); r[3] = clamp(r[3] + d[1] * st, 0.05, 1); } else { r[0] = clamp(r[0] + d[0] * st, 0, 1 - r[2]); r[1] = clamp(r[1] + d[1] * st, 0, 1 - r[3]); }
          send("pres_stage_set", l).then(() => main.querySelector(`.stel[data-sel="${i}"]`)?.focus());
        });
      });
    }
  },
};
