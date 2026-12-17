// Presentation mode: slides, songs and reference text, outputs, presenter screen, looks and a phone clicker.
// Optional: the tab exists only when it has been turned on in Setup.
import { esc, fmtTime, switchRow } from "./ui-lib.js";
import { lockMark } from "./plan.js";
import { outputName, outputNote, outputProblem, listedOutputs } from "./neutral.js";

const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const KINDS = { announce: "Announcement", song: "Song", scripture: "Reference text", deck: "Deck", media: "Media" };
const FONTS = { serif: "Georgia, 'Times New Roman', serif", sans: "system-ui, 'Segoe UI', sans-serif", mono: "ui-monospace, monospace" };
/** A picked file as base64 (the engine takes the bytes in the press). */
const fileData = (f) => new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(String(r.result).split(",")[1] ?? ""); r.onerror = () => no(r.error); r.readAsDataURL(f); });
const OUT_KIND = { display: "Screen", browser: "Browser on this computer", ndi: "Network video", cast: "Cast device", airplay: "Wireless display" };
const CONTENT = [["slides", "Slides"], ["stage", "Presenter screen"], ["key", "Key (lower third)"]];
const SUBS = [["run", "Run"], ["autopilot", "Follow speech"], ["songs", "Songs and reference text"], ["outputs", "Outputs"], ["stage", "Presenter screen"], ["looks", "Looks"]];
const SENS = [["lyrics", "Following the performers"], ["scripture", "Reference quotes"], ["points", "Key points of a talk"]];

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
  return `<div class="slide ${opts.cls || ""}" style="background:${black ? "#000" : opts.key ? "transparent" : L.bg};color:${L.color};font-family:${FONTS[L.font] || FONTS.serif}" ${opts.testid ? `data-testid="${opts.testid}"` : ""}>${opts.key ? '<span class="keytag">key</span>' : ""}<div class="slide-text" data-no-i18n>${esc(black ? "" : text).replace(/\n/g, "<br>")}</div></div>`;
}
const roleOf = (P, id) => P.roles.find((r) => r.id === id) || P.roles[0];
/** What one role sees: the current slide with the position marked, and what's coming before the audience gets it. */
function stageThumb(P, role) {
  const R = roleOf(P, role), cur = liveSlide(P), flat = P.playlist.flatMap((it) => it.slides.map((sl, i) => ({ item: it, slide: sl, i })));
  const k = flat.findIndex((f) => f.item.id === P.live.item && f.i === P.live.slide);
  const ahead = k < 0 ? flat.slice(0, R.lead.slides) : flat.slice(k + 1, k + 1 + R.lead.slides);
  const lines = (ahead[0]?.slide.text ?? "").split("\n").slice(0, R.lead.lines);
  const nextText = ahead.map((a) => a.slide.text.replace(/\n/g, " / ")).join("  ›  ") + (R.lead.lines && lines.length ? "" : "");
  return `<div class="stagebox" data-stagerole="${R.id}">${R.elements.map((e) => `<div class="stel ${e.kind}" style="left:${e.rect[0] * 100}%;top:${e.rect[1] * 100}%;width:${e.rect[2] * 100}%;height:${e.rect[3] * 100}%"><b>${e.kind === "next" ? "coming up" : e.kind}</b><span ${e.kind === "current" ? 'data-testid="stage-current"' : e.kind === "next" ? 'data-testid="stage-next"' : ""}>${e.kind === "current" ? `<i class="marker" data-testid="stage-marker">▶ you are here</i> ` : ""}${e.kind === "next" && !nextText && R.lead.slides ? "(end)" : `<span data-no-i18n>${esc({ current: cur?.slide.text ?? "", next: nextText, notes: cur?.slide.notes ?? "", clock: "10:42", timer: P.countdownLeft != null ? fmtTime(P.countdownLeft) : "0:00" }[e.kind] ?? "")}</span>`}</span></div>`).join("")}</div>`;
}

function runView(s, ctx) {
  const P = s.presentation, AP = s.presentation.autopilot, cur = liveSlide(P), nx = nextSlide(P), sel = P.playlist.find((x) => x.id === ctx.ui.selection.pitem) || P.playlist[0];
  if (sel) ctx.ui.selection.pitem = sel.id;
  const remote = ctx.remote;
  if (remote) return `<div class="clicker" data-testid="clicker"><div class="grid cols2"><div><div class="mon-head pgm"><span>On screen</span></div>${thumb(P, cur?.slide, { live: true, testid: "live-slide" })}</div><div><div class="mon-head"><span>Next</span></div>${thumb(P, nx?.slide)}</div></div>
    <div class="takebar"><button class="btn big" data-pstep="-1" data-testid="clk-prev">Back</button><button class="btn primary big" data-pstep="1" data-testid="clk-next">Next</button></div>
    <div class="row" style="justify-content:center"><button class="btn" data-pclear="text">Clear text</button><button class="btn" data-pclear="black" aria-pressed="${P.live.black}">Black</button><button class="btn" data-pclear="all">Clear all</button></div>
    <div class="row" style="justify-content:center">${P.triggers.map((t) => `<button class="btn small" data-ptrig="${t.id}">${esc(t.label)}</button>`).join("")}</div></div>`;
  const IR = P.importReport, SEV = { Preserved: "ok", Approximated: "info", Dropped: "onair", Unknown: "" };
  const report = IR ? `<div class="card" data-testid="import-report"><h2>Import report: <span data-no-i18n>${esc(IR.name)}</span> <span class="row"><button class="btn small" data-repsave>Save the report</button><button class="btn small" data-repclose data-testid="report-close">Done</button></span></h2><div class="stack">
    <div class="row">${Object.entries(IR.counts).map(([k, n]) => `<span class="pill ${SEV[k]}" data-testid="rep-${k}"><i></i>${k}: ${n}</span>`).join("")}</div>
    <p class="muted small" style="margin:0">What came across as it was, what was approximated, what had no equivalent, and what wasn't understood. Nothing is changed in your original file.</p>
    ${["Dropped", "Unknown", "Approximated", "Preserved"].map((k) => { const it = IR.items.filter((x) => x.severity === k); return it.length ? `<details ${k === "Dropped" || k === "Unknown" ? "open" : ""}><summary><b>${k}</b> (${it.length})</summary>${it.map((x) => `<div class="small" style="padding:2px 0" data-no-i18n><b>${esc(x.area)}</b>: ${esc(x.detail)} <span class="muted">${x.count > 1 ? `×${x.count} ` : ""}${esc(x.source)}</span></div>`).join("")}</details>` : ""; }).join("")}</div></div>` : "";
  return `<div class="grid">${report}<div class="card"><div class="row between"><div class="row" data-testid="trigger-bar" role="group" aria-label="Quick triggers">${P.triggers.map((t) => `<button class="btn small" data-ptrig="${t.id}">${esc(t.label)}</button>`).join("")}</div>
      <div class="row">${switchRow("Show slides on the stream", !!P.program.on, 'data-pprog="toggle" data-testid="prog-toggle"')}${sel2("Stream mode", [["lower", "Lower third"], ["luma", "Luma key"], ["full", "Full screen"]], P.program.mode, "data-pprogmode")}</div></div></div>
    <div class="grid cols2"><div class="mon-wrap"><div class="mon-head pgm"><span>On screen</span><span class="muted small" data-testid="live-where">${cur ? `<span data-no-i18n>${esc(cur.item.name)}</span> · ${P.live.slide + 1}` : "nothing"}</span></div>${thumb(P, cur?.slide, { live: true, testid: "live-slide" })}
      <div class="row"><button class="btn" data-pstep="-1" data-testid="prev">Previous</button><button class="btn primary" data-pstep="1" data-testid="next">Next slide <kbd>→</kbd></button>
        <span class="muted small">Clear</span><button class="btn small" data-pclear="text" aria-pressed="${P.live.cleared.text}">Text</button><button class="btn small" data-pclear="media" aria-pressed="${P.live.cleared.media}">Media</button><button class="btn small" data-pclear="props" aria-pressed="${P.live.cleared.props}">Props</button><button class="btn small" data-pclear="all" data-testid="clear-all">All</button><button class="btn small" data-pclear="black" aria-pressed="${P.live.black}" data-testid="black">Black</button></div></div>
      <div class="mon-wrap"><div class="mon-head"><span>Next</span></div>${thumb(P, nx?.slide, { testid: "next-slide" })}
        <div class="row"><input type="number" min="1" value="300" data-cdsec style="width:90px" aria-label="Countdown seconds"><button class="btn small" data-pcount>Countdown</button><span class="pill ${P.countdownLeft != null ? "onair" : ""}" data-testid="countdown"><i></i>${P.countdownLeft != null ? fmtTime(P.countdownLeft) : "no countdown"}</span></div></div></div>
    <div class="grid split"><div class="card"><h2>${sel ? `<span data-no-i18n>${esc(sel.name)}</span>` : "Playlist is empty"} <span class="muted small">${sel ? (sel.kindLabel ?? KINDS[sel.kind]) : ""}</span></h2>
      ${sel ? `<div class="slidegrid" data-testid="slide-grid">${sel.slides.map((sl, i) => `<div class="slidecell ${P.live.item === sel.id && P.live.slide === i ? "live" : ""}">${AP.armed && AP.position?.item === sel.id && AP.position.slide === i ? `<span class="pill info small" data-testid="ap-here"><i></i>Follow speech is here · ${Math.round(AP.position.confidence * 100)}%</span>` : ""}<button class="slidebtn" data-pgo="${sel.id}:${i}" aria-label="Show slide ${i + 1}: ${esc(sl.text.slice(0, 40))}">${thumb(P, sl)}</button>
        <textarea class="slide-edit hide-remote" data-pedit="${sel.id}:${i}" aria-label="Edit slide ${i + 1}" rows="2">${esc(sl.text)}</textarea></div>`).join("")}</div>` : `<div class="empty">Add a song, reference text, an announcement or a deck.</div>`}</div>
      <div class="card"><h2>Playlist</h2><div class="stack" data-testid="playlist">${P.playlist.map((it, i) => `<div class="layerrow" role="option" aria-selected="${it.id === sel?.id}" data-pitem="${it.id}"><span class="pill small"><i></i>${(it.kindLabel ?? KINDS[it.kind])}</span><span class="grow" data-no-i18n>${esc(it.name)}</span><button class="btn small quiet" data-pmove="${i}:-1" aria-label="Move up">↑</button><button class="btn small quiet" data-pmove="${i}:1" aria-label="Move down">↓</button><button class="btn small quiet" data-prem="${it.id}" aria-label="Remove ${esc(it.name)}">✕</button></div>`).join("") || `<div class="empty">Nothing yet.</div>`}
        <div class="row"><input type="text" data-announce placeholder="Type an announcement" aria-label="Announcement text" style="flex:1"><button class="btn small" data-announceadd>Add</button></div>
        <label class="btn small" style="cursor:pointer">Import a deck<input type="file" accept=".pptx,.pdf,.pro,.pro6,.probundle,.proplaylist,.txt,.lyrics,.xml" data-import hidden></label><span class="muted small">A slide deck (.pptx), a PDF, a presentation file (.pro, .pro6, .probundle, .proplaylist), or song words (.txt, .lyrics, .xml). From other slide apps, export to .pptx or PDF first.</span></div></div></div></div>`;
}
const sel2 = (name, options, value, attrs = "", data = false) => `<select ${attrs} aria-label="${esc(name)}">${options.map(([v, l]) => `<option value="${esc(v)}" ${v === value ? "selected" : ""} ${data ? "data-no-i18n" : ""}>${esc(l)}</option>`).join("")}</select>`;

function songsView(s, ctx) {
  const P = s.presentation, si = ctx.ui.selection;
  const song = P.songs.find((x) => x.id === si.song) || null;
  const key = song?.id ?? "new";
  if (si.draftFor !== key) { si.draftFor = key; si.draft = JSON.parse(JSON.stringify(song || { id: "", title: "", author: "", ccli: "", sections: [{ id: "n1", name: "Verse 1", text: "" }], arrangement: ["n1"] })); }
  const draft = si.draft;
  return `<div class="grid cols2"><div class="card"><h2>Songs <button class="btn small" data-songnew data-testid="song-new">New song</button></h2><div class="stack">${P.songs.map((x) => `<div class="layerrow" role="option" aria-selected="${x.id === song?.id}" data-song="${x.id}"><span class="grow"><b data-no-i18n>${esc(x.title)}</b> <span class="muted small"><span data-no-i18n>${esc(x.author)}</span>${x.ccli ? ` · Licence no. <span data-no-i18n>${esc(x.ccli)}</span>` : ""}</span></span><button class="btn small" data-songadd="${x.id}">Add to playlist</button></div>`).join("") || '<div class="empty">No songs yet.</div>'}</div>
      <h2 style="margin-top:16px">Reference text</h2><div class="stack"><div class="row"><input type="text" data-ref placeholder="Chapter 3:16" aria-label="Reference" style="flex:1">${P.translations.length ? sel2("Translation", P.translations.map((t) => [t.id, t.name]), P.translations[0]?.id, "data-trans", true) : ""}<button class="btn small" data-scradd data-testid="scr-add">Add</button></div><p class="muted small" style="margin:0">Nothing is bundled: songs, lyrics and verses come from the decks you import. To look up reference text, add a reference file you own or that is free to use. Studio holds no licence for you.</p>
        <div class="stack small" data-testid="resources">${P.resources.map((r) => `<div class="row between"><span><b data-no-i18n>${esc(r.name)}</b> <span class="muted">${esc(r.kind)}</span></span><button class="btn small quiet" data-resdel="${r.id}" aria-label="Remove ${esc(r.name)}">✕</button></div>`).join("") || '<span class="muted">No reference or songbook file added.</span>'}<label class="btn small" style="cursor:pointer;justify-self:start">Add a reference or songbook file<input type="file" data-resadd hidden></label></div></div>
      <h2 style="margin-top:16px">Usage log <span class="muted small">for your licensing report</span></h2><div class="small" data-testid="usage">${P.usage.map((u) => `<div><span data-no-i18n>${esc(u.title)}</span> <span class="muted">${fmtTime(u.at)}</span></div>`).join("") || '<span class="muted">Songs appear here once they are shown.</span>'}</div></div>
    <div class="card" data-testid="song-editor"><h2>${song ? "Edit song" : "New song"}</h2><div class="stack">
      <label class="f">Title<input type="text" data-sf="title" value="${esc(draft.title)}"></label><div class="row"><label class="f" style="flex:1">Author<input type="text" data-sf="author" value="${esc(draft.author)}"></label><label class="f" style="width:120px">Licence no. number<input type="text" data-sf="ccli" value="${esc(draft.ccli)}"></label></div>
      ${draft.sections.map((x, i) => `<div class="stack" data-sec="${esc(x.id)}"><div class="row"><input type="text" data-secname value="${esc(x.name)}" aria-label="Section ${i + 1} name" style="width:140px"><button class="btn small quiet" data-secadd="${esc(x.id)}">Add to the order</button><button class="btn small quiet" data-secdel="${esc(x.id)}" aria-label="Delete section ${esc(x.name)}">✕</button></div><textarea data-sectext rows="3" aria-label="Lyrics of ${esc(x.name)}">${esc(x.text)}</textarea></div>`).join("")}
      <div class="row"><button class="btn small" data-secnew>Add a section</button></div>
      <div><div class="muted small">Order (verse and chorus order)</div><div class="row" data-testid="arrangement">${draft.arrangement.map((a, i) => `<span class="pill"><i></i><span data-no-i18n>${esc(draft.sections.find((x) => x.id === a)?.name ?? a)}</span> <button class="btn small quiet" data-arrdel="${i}" aria-label="Remove from the order">✕</button></span>`).join("") || '<span class="muted small">Empty</span>'}</div></div>
      <div class="row"><button class="btn" data-songsave data-testid="song-save">Save song</button></div></div></div></div>`;
}

function outputsView(s) {
  const P = s.presentation;
  return `<div class="grid"><div class="row between"><p class="muted" style="margin:0">Choose where each output goes. Only outputs this computer can do are listed. Turn one on to see it live.</p><button class="btn small" data-castscan data-testid="cast-scan">Find cast devices</button></div>
    <div class="grid cols2" data-testid="outputs">${listedOutputs(P.outputs).map((o) => `<div class="card" data-out="${o.id}"><h2><span ${o.kind === "display" ? "data-no-i18n" : ""}>${esc(outputName(o))}</span> <span class="pill ${o.on ? "ok" : ""}" data-testid="out-state-${o.id}"><i></i>${o.on ? "On" : "Off"}</span></h2><div class="stack">
      <div class="muted small"><span>${OUT_KIND[o.kind] ?? o.kind}</span>${o.address ? ` · <code>${esc(o.address)}</code>` : ""}</div>
      ${o.content === "stage" ? stageThumb(P, o.role) : thumb(P, liveSlide(P)?.slide, { live: true, key: o.content === "key" })}
      <div class="row"><label class="row"><input type="checkbox" data-outon="${o.id}" ${o.on ? "checked" : ""}> Show on this output${lockMark(s, "live")}</label>${sel2("What it shows", CONTENT, o.content, `data-outcontent="${o.id}"`)}${o.content === "stage" ? sel2("Role", P.roles.map((r) => [r.id, r.roleLabel ?? r.name]), o.role, `data-outrole="${o.id}"`) : ""}${o.kind === "display" ? `<button class="btn small" data-ident="${o.id}" data-testid="ident-${o.id}">Identify</button>` : ""}</div>
      ${o.note ? `<div class="muted small" data-testid="out-note-${o.id}">${esc(outputNote(o))}</div>` : ""}${o.problem ? `<div class="banner warn" style="margin:0" role="status" data-testid="out-problem-${o.id}">${esc(outputProblem(o))}</div>` : ""}
      ${o.identify ? `<div class="banner info" style="margin:0" data-testid="ident-banner" role="status">The number ${esc(o.id.replace("o", ""))} is on that screen for a moment.</div>` : ""}</div></div>`).join("")}</div></div>`;
}

function stageView(s, ctx) {
  const P = s.presentation, R = roleOf(P, ctx.ui.selection.role); ctx.ui.selection.role = R.id;
  return `<div class="grid split"><div class="card"><h2>Presenter screen ${sel2("Role", P.roles.map((r) => [r.id, r.roleLabel ?? r.name]), R.id, "data-role")}</h2><div class="stagecv" id="stagecv" data-testid="stage-canvas">${R.elements.map((e, i) => `<div class="stel ${e.kind} drag" data-sel="${i}" tabindex="0" role="button" aria-label="${e.kind}. Arrow keys move, Alt plus arrows resize" style="left:${e.rect[0] * 100}%;top:${e.rect[1] * 100}%;width:${e.rect[2] * 100}%;height:${e.rect[3] * 100}%"><b>${e.kind}</b></div>`).join("")}</div>
    <p class="muted small">Each role has its own layout. Drag an element to move it, or use the arrow keys; <kbd data-no-i18n>Alt</kbd>+arrows resize.</p></div>
    <div class="card"><h2>${esc(R.name)}</h2><div class="stack"><div class="muted small">Shows ahead of the audience</div>
      <div class="row"><label class="row small">Next slides <input type="number" min="0" max="3" value="${R.lead.slides}" data-leadslides style="width:70px" aria-label="Slides shown ahead"></label><label class="row small">Lines ahead <input type="number" min="0" max="6" value="${R.lead.lines}" data-leadlines style="width:70px" aria-label="Lines shown ahead"></label></div>
      ${["current", "next", "notes", "clock", "timer"].map((k) => `<label class="row"><input type="checkbox" data-stel="${k}" ${R.elements.some((e) => e.kind === k) ? "checked" : ""}> ${k[0].toUpperCase() + k.slice(1)}</label>`).join("")}</div>
    <h2 style="margin-top:14px">What ${esc(R.name)} sees now</h2>${stageThumb(P, R.id)}</div></div>`;
}

function autopilotView(s, ctx) {
  const P = s.presentation, A = P.autopilot, cur = liveSlide(P), pos = A.position, nameOf = (p) => { const it = P.playlist.find((x) => x.id === p?.item); return it ? `<span data-no-i18n>${esc(it.name)}</span>, slide <span data-no-i18n>${p.slide + 1}</span>` : "nowhere yet"; };
  const state = { disarmed: "Off", waiting: "Waiting for a slide", listening: "Listening", paused: "Paused: you took over" }[A.status] || A.status;
  return `<div class="grid cols2"><div class="card" data-testid="autopilot"><div class="stack">${switchRow("<b>Advance slides as the words are spoken</b>", !!A.armed, 'data-aarm data-testid="ap-switch"')}
      <p class="muted small" style="margin:0">The slides follow who is on. Everything is recognised on this computer. You can take over at any moment; it then pauses and picks up from where you put it.</p>
      <div class="pill ${A.armed ? "info" : ""}" data-testid="ap-status"><i></i>${state}</div>
      <div class="ap-where" data-testid="ap-where"><div class="muted small">Where I think we are</div><b>${nameOf(pos ?? { item: P.live.item, slide: P.live.slide })}</b>
        ${pos ? `<div class="row"><div class="bar" style="flex:1" role="meter" aria-label="Confidence" aria-valuenow="${Math.round(pos.confidence * 100)}" aria-valuemin="0" aria-valuemax="100"><i style="width:${Math.round(pos.confidence * 100)}%"></i></div><b data-testid="ap-conf">${Math.round(pos.confidence * 100)}%</b></div><div class="small" data-testid="ap-why">Why: ${esc(pos.why)} <span class="muted">(<span>${esc(pos.source)}</span>)</span></div>` : '<div class="muted small">Not following yet</div>'}</div>
      ${A.notice ? `<div class="banner" style="margin:0" data-testid="ap-notice" role="status"><span class="grow">${esc(A.notice)}</span></div>` : ""}
      ${A.armed && A.holdMs !== 0 ? `<div class="banner info" style="margin:0" data-testid="ap-hold"><span class="grow">${A.holdMs < 0 ? "Held where you put it until you continue." : `You took over. Follow speech resumes in <b data-count="aphold" data-no-i18n></b>.`}</span><button class="btn small" data-ares>${A.holdMs < 0 ? "Continue" : "Resume now"}</button></div>` : ""}
      ${A.undo ? `<div class="banner info" style="margin:0" data-testid="ap-undo"><span class="grow"><span>Moved on.</span> <span>${esc(A.undo.why)}</span> <span>Undo for <b data-count="aundo" data-no-i18n></b>.</span></span><button class="btn small" data-aundo>Undo</button></div>` : ""}
      <div class="row"><button class="btn" data-pstep="-1">Back one</button><button class="btn" data-pstep="1">Next slide</button>${A.armed && A.holdMs === 0 ? `<button class="btn" data-ahold data-testid="ap-holdbtn" title="Stay on this slide until you continue">Hold here</button>` : ""}</div>${/speech model/i.test(A.notice ?? "") && s.follow ? `<button class="btn" data-ainstall data-testid="ap-install">Install the speech engine</button>` : ""}</div></div>
    <div class="grid"><div class="card"><h2>Sensitivity <span class="muted small">how sure it must be to move</span></h2><div class="stack">${SENS.map(([k, l]) => `<label class="f">${l} <span data-testid="sens-${k}-val">${Math.round(A.sensitivity[k] * 100)}%</span><input type="range" min="0" max="1" step="0.05" value="${A.sensitivity[k]}" data-asens="${k}" aria-label="${l} sensitivity"></label>`).join("")}<p class="muted small" style="margin:0">Higher moves sooner and may guess; lower waits for clearer evidence. When it is not sure it stays where it is.</p></div></div>
      <div class="card" data-testid="ap-test"><h2>Test with a past recording</h2><div class="stack"><p class="muted small" style="margin:0">Runs a recording through the tracker and marks where it would have moved. Nothing goes to the screens.</p>
        <label class="f">Paste what was said <textarea data-atext rows="3" aria-label="Words to rehearse with" placeholder="Paste the words from a past recording">${esc(ctx.ui.selection.atext ?? "")}</textarea></label>
        <div class="row"><label class="btn small" style="cursor:pointer">Or choose a recording (WAV)<input type="file" accept=".wav,audio/wav" data-awav hidden></label><span class="muted small" data-awavname></span><button class="btn" data-atest data-testid="ap-run-test" ${(ctx.ui.selection.atext ?? "").trim() ? "" : "disabled"}>Replay it</button></div>
        ${A.test ? `<div class="tl" data-testid="ap-results"><div class="muted small">${A.test.advances} moves in ${fmtTime(A.test.results.at(-1).at)} at these settings</div>${A.test.results.map((r) => `<div class="tlrow"><span class="pill small"><i></i>${fmtTime(r.at)}</span><span class="pill small ${r.advanced ? "ok" : ""}"><i></i>${r.advanced ? "would move" : "would stay"}</span><span class="small">${Math.round(r.confidence * 100)}% · <span>${esc(r.why)}</span></span></div>`).join("")}</div>` : ""}</div></div></div></div>`;
}

function looksView(s, ctx) {
  const P = s.presentation, cur = look(P), d = ctx.ui.selection.lookdraft || { font: cur.font, bg: cur.bg, color: cur.color };
  const sample = { id: "x", text: "Twinkle, twinkle, little star" };
  return `<div class="grid cols2"><div class="card"><h2>Looks <span class="muted small">backgrounds, fonts, colours</span></h2><div class="stack">${P.looks.map((l) => `<div class="layerrow" role="option" aria-selected="${l.id === P.look}" data-look="${l.id}"><span class="swatch" style="background:${l.bg}"></span><span class="grow">${esc(l.name)}</span><span class="muted small">${esc(l.font)}</span>${l.id === P.look ? '<span class="pill ok"><i></i>in use</span>' : ""}</div>`).join("")}</div>
    <h2 style="margin-top:14px">Save a new look</h2><div class="stack"><label class="f">Name<input type="text" data-lkname placeholder="Winter show"></label><div class="row">${sel2("Font", [["serif", "Serif"], ["sans", "Sans"], ["mono", "Mono"]], d.font, "data-lkfont")}<label class="row small">Background <input type="color" data-lkbg value="${esc(d.bg)}"></label><label class="row small">Text <input type="color" data-lkcolor value="${esc(d.color)}"></label></div><button class="btn" data-looksave data-testid="look-save">Save look</button></div></div>
    <div class="mon-wrap"><div class="mon-head"><span>Preview</span></div><div class="slide" style="background:${esc(d.bg)};color:${esc(d.color)};font-family:${FONTS[d.font]}" data-testid="look-preview"><div class="slide-text" data-no-i18n>${esc(sample.text)}</div></div></div></div>`;
}

/** Slides in the Studio's rail: the clicker (what is on screen, what is next, Back and Next), without leaving the broadcast. */
export const slidesView = {
  render(s, ctx) {
    const P = s.presentation; if (!P?.enabled) return `<div class="card"><div class="empty">Presentations are off. Turn them on in Setup.</div></div>`;
    if (!P.playlist.length) return `<div class="card"><div class="empty" data-testid="slides-none">No slides yet. Import a deck in Media, then control it here.</div></div>`;
    const flat = P.playlist.flatMap((it) => it.slides.map((_, i) => [it.id, i])), at = flat.findIndex(([a, b]) => a === P.live.item && b === P.live.slide);
    const where = `<p class="muted small" data-testid="slides-where" style="margin:0 0 8px">${at >= 0 ? `<span data-no-i18n>${at + 1} / ${flat.length}</span>` : "Nothing on screen yet"}</p>`;
    return `<div class="card" data-testid="slides-panel">${where}${runView(s, { ...ctx, remote: true })}</div>`;
  },
  mount(main, s, ctx) { presentationView.mount(main, s, ctx); },
};
export const presentationView = {
  render(s, ctx) {
    const P = s.presentation; if (!P?.enabled) return `<div class="card"><div class="empty">Presentations are off. Turn them on in Setup.</div></div>`;
    const sub = ctx.remote ? "run" : (ctx.ui.selection.psub || "run");
    const nav = ctx.remote ? "" : `<div class="seg" role="radiogroup" aria-label="Presentation sections" style="margin-bottom:14px">${SUBS.map(([k, l]) => `<button role="radio" aria-checked="${sub === k}" data-psub="${k}">${l}</button>`).join("")}</div>`;
    const font = P.noCjkFont ? `<div class="banner warn" role="status" data-testid="pres-no-font">This computer has no Chinese, Japanese or Korean font, so those letters stay blank. Install a font for those languages, then restart SnapEye.</div>` : "";
    return font + nav + { run: runView, autopilot: autopilotView, songs: songsView, outputs: outputsView, stage: stageView, looks: looksView }[sub](s, ctx);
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
    main.querySelector("[data-import]")?.addEventListener("change", (e) => { const f = e.target.files[0]; if (f) fileData(f).then((data) => send("pres_import", { name: f.name, size: f.size, data })); });
    main.querySelector("[data-repclose]")?.addEventListener("click", () => send("pres_import_dismiss"));
    main.querySelector("[data-repsave]")?.addEventListener("click", () => { const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob([P.importReport.text])); a.download = "import-report.txt"; a.click(); });
    main.querySelector("[data-pprog]")?.addEventListener("change", (e) => Promise.resolve(send("pres_program", { on: e.target.checked })).finally(() => ctx.rerender()));
    main.querySelector("[data-pprogmode]")?.addEventListener("change", (e) => send("pres_program", { mode: e.target.value }));
    // songs and reference text
    on("[data-song]", "click", (e, ev) => { if (ev.target.closest("button")) return; si.song = e.dataset.song; ctx.rerender(); });
    on("[data-songadd]", "click", (e) => send("pres_song_add", e.dataset.songadd));
    main.querySelector("[data-songnew]")?.addEventListener("click", () => { si.song = null; si.draftFor = null; ctx.rerender(); });
    main.querySelector("[data-scradd]")?.addEventListener("click", () => send("pres_scripture_add", { ref: main.querySelector("[data-ref]").value, translation: main.querySelector("[data-trans]")?.value ?? "" }));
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
    on("[data-outrole]", "change", (e) => send("pres_output", { id: e.dataset.outrole, role: e.value }));
    on("[data-ident]", "click", (e) => { send("pres_identify", e.dataset.ident); setTimeout(() => send("pres_identify_stop"), 3000); });
    // looks
    on("[data-look]", "click", (e) => send("pres_look_apply", e.dataset.look));
    const dr = () => (si.lookdraft = { font: main.querySelector("[data-lkfont]").value, bg: main.querySelector("[data-lkbg]").value, color: main.querySelector("[data-lkcolor]").value });
    ["font", "bg", "color"].forEach((k) => main.querySelector(`[data-lk${k}]`)?.addEventListener("input", () => { dr(); const p = main.querySelector('[data-testid="look-preview"]'); const d = si.lookdraft; Object.assign(p.style, { background: d.bg, color: d.color, fontFamily: FONTS[d.font] }); }));
    main.querySelector("[data-looksave]")?.addEventListener("click", () => send("pres_look_save", { name: main.querySelector("[data-lkname]").value, ...dr() }).then(() => { si.lookdraft = null; }));
    main.querySelector("[data-aarm]")?.addEventListener("change", (e) => Promise.resolve(send("auto_arm", e.target.checked)).finally(() => ctx.rerender()));
    main.querySelector("[data-ares]")?.addEventListener("click", () => send("auto_continue"));
    main.querySelector("[data-ahold]")?.addEventListener("click", () => send("auto_hold", {}));
    main.querySelector("[data-ainstall]")?.addEventListener("click", () => send("follow_install"));
    main.querySelector("[data-castscan]")?.addEventListener("click", () => send("pres_cast_scan"));
    main.querySelector("[data-aundo]")?.addEventListener("click", () => send("auto_undo"));
    on("[data-asens]", "change", (e) => send("auto_sensitivity", { event: e.dataset.asens, value: +e.value }));
    { // Rehearse: needs words or a recording; the button waits for one
      const btn = main.querySelector("[data-atest]"), txt = main.querySelector("[data-atext]"), wav = main.querySelector("[data-awav]");
      if (btn) {
        const sync = () => { btn.disabled = !(txt.value.trim() || wav.files[0]); main.querySelector("[data-awavname]").textContent = wav.files[0]?.name ?? ""; };
        txt.addEventListener("input", () => { ctx.ui.selection.atext = txt.value; sync(); }); wav.addEventListener("change", sync);
        btn.addEventListener("click", async () => {
          const f = wav.files[0], t = txt.value.trim();
          send("auto_test", t ? { recording: "pasted text", text: t } : { recording: f.name, data: await fileData(f) });
        });
      }
    }
    main.querySelector("[data-role]")?.addEventListener("change", (e) => { si.role = e.target.value; ctx.rerender(); });
    main.querySelector("[data-leadslides]")?.addEventListener("change", (e) => send("pres_role_lead", { role: si.role, slides: +e.target.value }));
    main.querySelector("[data-leadlines]")?.addEventListener("change", (e) => send("pres_role_lead", { role: si.role, lines: +e.target.value }));
    on("[data-resdel]", "click", (e) => send("pres_resource_remove", e.dataset.resdel));
    main.querySelector("[data-resadd]")?.addEventListener("change", (e) => { const f = e.target.files[0]; if (f) fileData(f).then((data) => send("pres_resource_add", { name: f.name, data })); });
    // stage layout
    const cv = main.querySelector("#stagecv");
    if (cv) {
      const role = () => roleOf(P, si.role);
      const els = () => role().elements.map((e) => ({ ...e, rect: [...e.rect] }));
      const setStage = (l) => send("pres_stage_set", { role: si.role, elements: l });
      on("[data-stel]", "change", (e) => { const l = els(); const k = e.dataset.stel; if (e.checked) l.push({ id: "e" + Date.now(), kind: k, rect: [0.1, 0.1, 0.3, 0.3] }); else l.splice(l.findIndex((x) => x.kind === k), 1); setStage(l); });
      cv.querySelectorAll(".stel").forEach((el) => {
        const i = +el.dataset.sel;
        el.addEventListener("pointerdown", (e) => {
          e.preventDefault(); const box = cv.getBoundingClientRect(), r0 = [...role().elements[i].rect]; let r = r0; ctx.ui.dragging = true; el.setPointerCapture(e.pointerId);
          const move = (m) => { const dx = (m.clientX - e.clientX) / box.width, dy = (m.clientY - e.clientY) / box.height; r = [clamp(r0[0] + dx, 0, 1 - r0[2]), clamp(r0[1] + dy, 0, 1 - r0[3]), r0[2], r0[3]]; Object.assign(el.style, { left: r[0] * 100 + "%", top: r[1] * 100 + "%" }); };
          const up = () => { el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); ctx.ui.dragging = false; const l = els(); l[i].rect = r; setStage(l).then(() => ctx.rerender()); };
          el.addEventListener("pointermove", move); el.addEventListener("pointerup", up);
        });
        el.addEventListener("keydown", (e) => {
          const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key]; if (!d) return; e.preventDefault();
          const st = e.shiftKey ? 0.05 : 0.01, l = els(), r = l[i].rect; if (e.altKey) { r[2] = clamp(r[2] + d[0] * st, 0.05, 1); r[3] = clamp(r[3] + d[1] * st, 0.05, 1); } else { r[0] = clamp(r[0] + d[0] * st, 0, 1 - r[2]); r[1] = clamp(r[1] + d[1] * st, 0, 1 - r[3]); }
          setStage(l).then(() => main.querySelector(`.stel[data-sel="${i}"]`)?.focus());
        });
      });
    }
  },
};
