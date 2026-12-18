// Follow speech: the engine listens to who is on (on this computer only)
// and moves the slides. The window shows whether it is on, where it thinks we are and how sure
// it is, why it last moved, an Undo while that is possible, a sensitivity slider, a teleprompter
// view for the person reading, and a box to load the slides to follow.
import { esc, icon, switchRow } from "./ui-lib.js";

const STATE = { off: "Off", armed: "Following", paused: "Paused: you took over" };
const pct = (v) => Math.round((v ?? 0) * 100);

/** Slides from pasted text: a blank line starts a new slide, each line is one line of it. */
export function slidesFromText(text) {
  return String(text).split(/\n\s*\n/).map((b) => b.split("\n").map((l) => l.trim()).filter(Boolean)).filter((l) => l.length)
    .map((lines, i) => ({ id: `s${i + 1}`, group: "", lines }));
}

function installCard(F) {
  const I = F.install ?? { phase: "idle" }, busy = ["downloading", "verifying", "unpacking"].includes(I.phase);
  const pctDone = I.total ? Math.min(100, Math.round((I.done / I.total) * 100)) : 0;
  return `<div class="banner info" style="margin:0;display:block" data-testid="follow-nomodel"><div class="row"><span class="grow">No speech engine is installed, so it can't listen yet.${F.canInstall === false ? " There isn't an official one for this computer." : " It is a one-time download (about 50 MB) that is checked before it is used and kept on this computer."}</span>
    ${F.canInstall !== false && !busy ? `<button class="btn small" data-finstall data-testid="follow-install">${I.phase === "failed" ? "Try again" : "Install the speech engine"}</button>` : ""}</div>
    ${busy ? `<div data-testid="follow-install-progress" role="status"><div class="small"><span>${esc(I.phase === "verifying" ? "Checking the download" : I.phase === "unpacking" ? "Unpacking" : "Downloading")}</span>: <span>${esc(I.item ?? "")}</span></div><div class="bar" role="progressbar" aria-valuenow="${pctDone}" aria-valuemin="0" aria-valuemax="100"><i style="width:${pctDone}%"></i></div></div>` : ""}
    ${I.phase === "failed" ? `<div class="small" role="alert" data-testid="follow-install-error">${esc(I.error ?? "The install failed")}</div>` : ""}</div>`;
}

/* The words to follow: pasted text, a blank line starts a new slide. */
const loader = (F) => `<div class="card"><h2>Slides to follow <span class="muted small">${F.loaded ? (F.mode === "speech" ? `${F.total} loaded, a talk` : `${F.total} loaded, songs`) : "none yet"}</span></h2><div class="stack">
      <p class="muted small" style="margin:0">Paste your own words. A blank line starts a new slide. Nothing is bundled with SnapEye.</p>
      <label class="f">What is being followed<select data-fmode aria-label="What is being followed"><option value="songs" ${F.mode === "songs" ? "selected" : ""}>Sung words</option><option value="speech" ${F.mode === "speech" ? "selected" : ""}>Spoken words</option></select></label>
      <textarea rows="6" data-fslides aria-label="Slide text" placeholder="Line one of slide one&#10;Line two&#10;&#10;First line of slide two"></textarea>
      <div><button class="btn" data-fload data-testid="follow-load">Load these slides</button></div></div></div>`;

export const followView = {
  render(s, ctx) {
    const F = s.follow, sub = ctx.remote ? "run" : (ctx.ui.selection.fsub || "run");
    const nav = ctx.remote ? "" : `<div class="seg" role="tablist" aria-label="Follow speech views" style="margin-bottom:12px">${[["run", "Follow speech"], ["prompt", "Teleprompter"]].map(([k, l]) => `<button class="tab" role="tab" aria-selected="${sub === k}" data-fsub="${k}" data-testid="fsub-${k}">${l}</button>`).join("")}</div>`;
    if (sub === "prompt") return nav + prompter(F, ctx);
    const armed = F.state !== "off";
    // Until the words of the slides are loaded there is nothing to follow: the panel says what it is for and
    // what to do first, and shows nothing that looks as if it were running (design/STUDIO-RUNDOWN.md, 8).
    if (!F.loaded) return nav + `<div class="grid cols2"><div class="card" data-testid="follow"><div class="stack" data-testid="follow-setup">
      <p style="margin:0">Moves your slides as you speak. Add the words of your slides to use it.</p>
      <p class="helpline">${icon("info")}<span>${ctx.remote ? "Load the words on the computer first." : "Add the words of your slides first."}</span></p>
      ${F.refusal ? `<div class="banner" style="margin:0" role="status" data-testid="follow-refusal"><span class="grow">${esc(F.refusal)}</span></div>` : ""}
      ${F.error ? `<div class="banner" style="margin:0" role="alert" data-testid="follow-error"><span class="grow">${esc(F.error)}</span></div>` : ""}
      ${!F.hasModel && !ctx.remote ? installCard(F) : ""}</div></div>${ctx.remote ? "" : `<div class="grid">${loader(F)}</div>`}</div>`;
    return nav + `<div class="grid cols2"><div class="card" data-testid="follow"><div class="stack">${switchRow("<b>Advance slides as the words are spoken</b>", armed, 'data-farm data-testid="follow-switch"')}
      <p class="muted small" style="margin:0">The slides follow who is on. Listening happens on this computer, only while this is on. You can take over at any time; it pauses, then carries on from where you put it.</p>
      <div class="pill ${armed ? "info" : ""}" data-testid="follow-status"><i></i>${STATE[F.state] ?? esc(F.state)}${F.state === "armed" && F.listening ? `<span> · listening</span>` : ""}</div>
      ${F.refusal ? `<div class="banner" style="margin:0" role="status" data-testid="follow-refusal"><span class="grow">${esc(F.refusal)}</span></div>` : ""}
      ${F.error ? `<div class="banner" style="margin:0" role="alert" data-testid="follow-error"><span class="grow">${esc(F.error)}</span></div>` : ""}
      ${!F.hasModel ? installCard(F) : ""}
      <div class="ap-where" data-testid="follow-where"><div class="muted small">Where I think we are</div>
        <b data-testid="follow-pos">${F.loaded ? `Slide ${F.believed + 1} of ${F.total}` : "No slides loaded"}</b>
        ${F.loaded ? `<div class="small" data-testid="follow-line" data-no-i18n>“${esc(F.line)}”</div><div class="row"><div class="bar" style="flex:1" role="meter" aria-label="Confidence" aria-valuenow="${pct(F.confidence)}" aria-valuemin="0" aria-valuemax="100"><i style="width:${pct(F.confidence)}%"></i></div><b data-testid="follow-conf">${pct(F.confidence)}%</b></div>` : ""}
        ${F.loaded ? `<div class="muted small">On the screen: slide ${F.shown + 1}</div>` : ""}</div>
      ${F.lastMove ? `<div class="small" data-testid="follow-why">Last move: to slide ${F.lastMove.to + 1}. ${esc(F.lastMove.why)} <span class="muted">(${pct(F.lastMove.confidence)}%)</span></div>` : ""}
      ${F.undoUntilMs > 0 ? `<div class="banner info" style="margin:0" data-testid="follow-undo"><span class="grow">It moved on its own.</span><button class="btn small" data-fundo>Undo</button></div>` : ""}
      ${F.heardWords ? `<div class="muted small" data-testid="follow-heard">Heard: <span data-no-i18n>${esc(F.heardWords)}</span></div>` : ""}
      <div class="row"><button class="btn" data-fstep="slides_prev">Back one</button><button class="btn" data-fstep="slides_next">Next slide</button></div></div></div>
    <div class="grid"><div class="card"><h2>Sensitivity <span class="muted small">how sure it must be to move</span></h2><div class="stack">
      <label class="f">Sensitivity <span data-testid="follow-sens-val">${pct(F.sensitivity)}%</span><input type="range" min="0" max="1" step="0.05" value="${F.sensitivity}" data-fsens aria-label="Sensitivity"></label>
      <p class="muted small" style="margin:0">Higher moves sooner and may guess; lower waits for clearer evidence. When it isn't sure it stays where it is.</p></div></div>
    ${ctx.remote ? "" : loader(F)}</div></div>`;
  },
  mount(main, s, ctx) {
    const send = ctx.send, F = s.follow;
    main.querySelectorAll("[data-fsub]").forEach((b) => b.addEventListener("click", () => { ctx.ui.selection.fsub = b.dataset.fsub; ctx.rerender(); }));
    main.querySelector("[data-farm]")?.addEventListener("change", (e) => Promise.resolve(send("follow_arm", e.target.checked)).finally(() => ctx.rerender()));   // a refused switch goes back to what the engine says
    main.querySelector("[data-finstall]")?.addEventListener("click", () => send("follow_install"));
    main.querySelector("[data-fundo]")?.addEventListener("click", () => send("follow_undo"));
    main.querySelector("[data-fsens]")?.addEventListener("change", (e) => send("follow_sensitivity", +e.target.value));
    main.querySelectorAll("[data-fstep]").forEach((b) => b.addEventListener("click", () => send(b.dataset.fstep)));
    main.querySelector("[data-fload]")?.addEventListener("click", () => {
      const slides = slidesFromText(main.querySelector("[data-fslides]").value);
      ctx.local.followSlides = slides;
      send("follow_load", { mode: main.querySelector("[data-fmode]").value, slides });
    });
  },
};

// Big type for whoever reads aloud: the line it thinks we are on, with the ones around it.
function prompter(F, ctx) {
  if (!F.loaded) return `<div class="card"><div class="empty" data-testid="prompt-empty">Load slides first (Follow speech view) to read from them here.</div></div>`;
  const mine = ctx.local.followSlides?.[F.believed]?.lines, lines = mine?.includes(F.line) ? mine : [F.line], at = lines.indexOf(F.line);
  return `<div class="card" data-testid="prompter" style="text-align:center"><div class="muted small">Slide ${F.believed + 1} of ${F.total}${F.state === "off" ? `<span> · Follow speech is off</span>` : ""}</div>
    ${lines.map((l, i) => `<p class="${i === at ? "" : "muted"}" style="font-size:${i === at ? 2.6 : 1.7}rem;line-height:1.3;margin:.4em 0" data-no-i18n ${i === at ? 'data-testid="prompt-line"' : ""}>${esc(l)}</p>`).join("")}</div>`;
}
