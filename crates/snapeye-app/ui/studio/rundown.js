// The Rundown panel (design/STUDIO-RUNDOWN.md): the show as a list of steps. A step sets the scene, the
// layout, the titles, a clip and the brand mark at once; during the show one button, Next, puts the
// following step on air. People read "step" everywhere; "cue" stays in code, protocol ids and test ids.
//
// The pure parts (what a step says it does, what is captured from the program, how an edit keeps the
// actions it does not own, which rows a phone shows) are exported and tested on their own.
import { esc, user, icon, colorOf, switchRow } from "./ui-lib.js";

const tr = (text) => (typeof window !== "undefined" && window.__i18n?.translate?.(text)) || text;
const GLYPH = {
  scene: '<rect x="3" y="5" width="13" height="10" rx="2"/><path d="M8 19h11a2 2 0 0 0 2-2V9"/>',
  layout: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M12 5v14"/>',
  title: '<path d="M5 6h14M12 6v12M9 18h6"/>',
  titleoff: '<path d="M5 6h14M12 6v12M9 18h6M4 20L20 4"/>',
  clip: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M10 9.5l5 2.5-5 2.5z"/>',
  mark: '<path d="M12 3l2.2 2 3-.2.6 2.9 2.5 1.6-1.3 2.7 1.3 2.7-2.5 1.6-.6 2.9-3-.2-2.2 2-2.2-2-3 .2-.6-2.9L3.7 14.7 5 12 3.7 9.3l2.5-1.6.6-2.9 3 .2z"/>',
  timer: '<circle cx="12" cy="13" r="8"/><path d="M12 9v4l2.5 2M9 2h6"/>',
  standby: '<rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M10 9v6M14 9v6"/>',
  record: '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="3.5"/>',
  music: '<path d="M9 18V6l10-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="16" r="2.5"/>',
  slides: '<rect x="3" y="4" width="14" height="10" rx="2"/><path d="M7 18h12a2 2 0 0 0 2-2V8"/><path d="M8.5 7.5l4 1.5-4 1.5z"/>',
  host: '<path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>',
  note: '<path d="M4 5h16v11H9l-5 4z"/>',
  grip: '<path d="M5 8h14M5 12h14M5 16h14"/>',
};
const glyph = (name) => (GLYPH[name] ? `<svg class="ic" viewBox="0 0 24 24" aria-hidden="true">${GLYPH[name]}</svg>` : icon(name));

/* ------------------------------------------------------------------ pure */
const MEDIA_OPS = ["play", "pause", "stop", "restart"];
const MEDIA_WORDS = { play: "Plays {1}", pause: "Pauses {1}", stop: "Stops {1}", restart: "Restarts {1}" };
export const actionsOf = (cue) => cue?.actions ?? [];
export const sceneOfStep = (cue) => actionsOf(cue).find((a) => a.type === "scene")?.scene ?? "";
/** The project's titles a step can show or hide: every overlay and designed title, in the Titles order. */
export const titlesOf = (s) => [...(s.overlays?.items ?? []), ...(s.designer?.designs ?? [])].map((t) => ({ id: t.id, name: t.name ?? t.id, on: !!t.on }));
const layoutName = (s, id) => { const l = s.layouts?.find((x) => x.id === id); return l ? (l.custom ? l.name : tr(l.name)) : null; };

/** Where the show is: the step that ran last (-1 before the start) and the step Next will run (-1 at the end). */
export function place(s) {
  const n = s.cues.length, cur = s.cueIndex ?? -1, natural = cur + 1 < n ? cur + 1 : -1;
  const next = Number.isInteger(s.cueNext) && s.cueNext >= 0 && s.cueNext < n ? s.cueNext : s.cueNext === -1 ? -1 : natural;
  return { cur, next, natural };
}

/** What a step does, as short parts in a fixed order: [{ic, key, args}]. `key` is an English sentence
 *  with {1} for a name. A name that no longer exists in the project is left out; `last` leaves out the
 *  time, because the engine never moves on from the last step. A step with nothing says so (`empty`). */
export function stepSummary(cue, s, { last = false } = {}) {
  const A = actionsOf(cue), out = [], add = (ic, key, ...args) => out.push({ ic, key, args });
  const titles = titlesOf(s);
  const scene = A.find((a) => a.type === "scene");
  if (scene) { const sc = s.scenes.find((x) => x.id === scene.scene); if (sc) add("scene", "{1}", sc.name); }
  const lay = A.find((a) => a.type === "layout"); if (lay) { const nm = layoutName(s, lay.layout); if (nm) add("layout", "Layout: {1}", nm); }
  const ov = A.filter((a) => a.type === "overlay"), shown = ov.filter((a) => a.on).map((a) => titles.find((t) => t.id === a.overlay)?.name).filter(Boolean);
  const old = A.find((a) => a.type === "title");
  if (old) shown.push(old.values?.name ?? old.values?.text ?? s.titleTemplates?.find((t) => t.id === old.template)?.name ?? old.template);
  if (shown.length) add("title", "Shows {1}", shown.join(", "));
  else if (ov.some((a) => !a.on && titles.some((t) => t.id === a.overlay)) || A.some((a) => a.type === "hide_title")) add("titleoff", "Hides titles");
  for (const m of A.filter((a) => a.type === "media")) { const c = s.media?.clips.find((x) => x.id === m.clip), key = MEDIA_WORDS[m.command?.type]; if (c && key) add("clip", key, c.name); }
  const bug = A.find((a) => a.type === "bug"); if (bug) add("mark", bug.on ? "Shows the brand mark" : "Hides the brand mark");
  if (cue.timerUs && !last) add("timer", "Goes on after {1} s", Math.round(cue.timerUs / 1e6));
  if (A.some((a) => a.type === "standby")) add("standby", "Standby card");
  if (A.some((a) => a.type === "resume")) add("standby", "Back from standby");
  for (const r of A.filter((a) => a.type === "record")) add("record", r.on ? "Starts recording" : "Stops recording");
  for (const m of A.filter((a) => a.type === "music")) add("music", m.on ? "Starts music" : "Stops music");
  if (A.some((a) => a.type === "slides")) add("slides", "Moves the slides");
  if (A.some((a) => a.type === "host")) add("host", "Sends a command");
  for (const n of A.filter((a) => a.type === "note" && String(a.text ?? "").trim())) add("note", "{1}", n.text);
  if (!out.length) out.push({ ic: "info", key: "Does nothing yet. Choose what it shows.", args: [], empty: true });
  return out;
}
/** The parts of a step the editor only shows: kept untouched through every edit. */
export function alsoDoes(cue, s) {
  const mine = new Set(["scene", "layout", "overlay", "media", "bug"]);
  const rest = { ...cue, actions: actionsOf(cue).filter((a) => !mine.has(a.type) || (a.type === "media" && !MEDIA_OPS.includes(a.command?.type))), timerUs: null };
  return rest.actions.length ? stepSummary(rest, s).filter((p) => !p.empty) : [];
}

/** A name not yet used in the rundown: "Wide", then "Wide 2", "Wide 3". */
export function freeName(base, cues) {
  const taken = new Set(cues.map((c) => c.name));
  if (!taken.has(base)) return base;
  for (let n = 2; ; n++) if (!taken.has(`${base} ${n}`)) return `${base} ${n}`;
}

/** What is on air now, as a new step: the program scene, the layout it is in, every title up or down,
 *  and a clip that is playing beside the scene. The brand mark is left alone ("No change"). */
export function captureStage(s) {
  const actions = [], titles = titlesOf(s);
  const sc = s.scenes.find((x) => x.id === s.program);
  if (sc) actions.push({ type: "scene", scene: sc.id });
  const lay = s.layout?.active; if (lay && s.layouts?.some((l) => l.id === lay)) actions.push({ type: "layout", layout: lay });
  for (const t of titles) actions.push({ type: "overlay", overlay: t.id, on: t.on });
  const clip = s.media?.clips.find((c) => c.state === "playing" && c.sceneId !== s.program);
  if (clip) actions.push({ type: "media", clip: clip.id, command: { type: "play" } });
  const up = titles.find((t) => t.on);
  const base = sc ? (up ? `${sc.name}, ${up.name}` : sc.name) : tr(`Step ${s.cues.length + 1}`);
  return { name: freeName(base, s.cues), actions };
}

/* One edit of a step's actions. Every action the editor does not own stays, in its place. */
/** The scene: replaced where it was (its transition kept), removed for "", or put first, ahead of any
 *  layout action (a layout with no scene before it would change the program's layout instead). */
export function withScene(actions, scene) {
  const at = actions.findIndex((a) => a.type === "scene");
  if (!scene) return actions.filter((a) => a.type !== "scene");
  if (at >= 0) return actions.map((a, i) => (i === at ? { ...a, scene } : a));
  return [{ type: "scene", scene }, ...actions];
}
export function withLayout(actions, layout) {
  const at = actions.findIndex((a) => a.type === "layout");
  if (!layout) return actions.filter((a) => a.type !== "layout");
  if (at >= 0) return actions.map((a, i) => (i === at ? { ...a, layout } : a));
  return [...actions, { type: "layout", layout }];
}
/** The titles: `on` maps a title id to up or down; null leaves the titles as they are. Only `overlay`
 *  actions are replaced; an older fixed title and "hide titles" are not the editor's to rebuild. */
export function withTitles(actions, on) {
  const at = actions.findIndex((a) => a.type === "overlay"), rest = actions.filter((a) => a.type !== "overlay");
  if (!on) return rest;
  const put = Object.entries(on).map(([overlay, v]) => ({ type: "overlay", overlay, on: !!v }));
  const before = at < 0 ? rest.length : actions.slice(0, at).filter((a) => a.type !== "overlay").length;
  return [...rest.slice(0, before), ...put, ...rest.slice(before)];
}
export function withClip(actions, clip, op) {
  const mine = (a) => a.type === "media" && MEDIA_OPS.includes(a.command?.type);
  const at = actions.findIndex(mine);
  if (!clip || !op) return actions.filter((a) => !mine(a));
  const put = { type: "media", clip, command: { type: op } };
  return at >= 0 ? actions.map((a, i) => (i === at ? put : a)) : [...actions, put];
}
export function withMark(actions, on) {
  const at = actions.findIndex((a) => a.type === "bug");
  if (on === null || on === undefined) return actions.filter((a) => a.type !== "bug");
  return at >= 0 ? actions.map((a, i) => (i === at ? { ...a, on: !!on } : a)) : [...actions, { type: "bug", on: !!on }];
}

/** Red means on air. The step that ran last keeps the red only while its scene is still the program
 *  (or it never set one); after a scene was taken by hand it is still "Now", without the claim. */
export const nowIsOnAir = (cue, s) => { const sc = sceneOfStep(cue); return !sc || sc === s.program; };

/** The rows a short phone panel shows while running: Now, Next and the two after it, so the Next
 *  button stays in reach. `hidden` is how many steps the "All N steps" row stands for. */
export function visibleSteps(n, cur, next, { compact = false, all = false } = {}) {
  const every = Array.from({ length: n }, (_, i) => i);
  if (!compact || all || n <= 4) return { rows: every, hidden: 0 };
  const from = next >= 0 ? next : cur, want = new Set([cur, from, from + 1, from + 2].filter((i) => i >= 0 && i < n));
  for (let i = Math.max(cur, 0) - 1; want.size < 4 && i >= 0; i--) want.add(i);
  for (let i = 0; want.size < 4 && i < n; i++) want.add(i);
  const rows = every.filter((i) => want.has(i));
  return { rows, hidden: n - rows.length };
}

/** Three example rundowns: named, empty steps (never a guess at which scene is which). "Clip" is only
 *  offered when the project has a clip to play. */
export function rundownExamples(s) {
  const clips = !!s.media?.clips?.length;
  return {
    interview: ["Opening", "Welcome", "Interview", ...(clips ? ["Clip"] : []), "Goodbye"],
    demo: ["Opening", "Welcome", "Demo", "Questions", "Goodbye"],
    class: ["Welcome", "Lesson", "Exercise", "Questions", "Goodbye"],
  };
}
const EXAMPLES = [["interview", "Interview"], ["demo", "Product demo"], ["class", "Class"]];

/** The key that runs a rundown control, read from the engine's key map; without a map, the page's own. */
export function keyFor(s, press) {
  if (!s.keys) return { go: "Space", back: "B" }[press] ?? null;
  return s.keys.bindings?.find((b) => b.press === press)?.chord ?? null;
}

/** The one line under the Next button. */
export function helperLine(s, previewFirst) {
  const { next } = place(s), nx = s.cues[next];
  if (s.rundown?.nextInS != null && nx) return { kind: "countdown", key: "Next in {1} s", n: s.rundown.nextInS };
  if (nx && !actionsOf(nx).length) return { kind: "empty", key: "This step is empty. Choose what it shows." };
  return { kind: "takes", key: takesLine(previewFirst) };
}
/** What Next does, in six words; with Preview first on it also says that Take is not part of it. */
export const takesLine = (previewFirst) => (previewFirst ? "Next puts the step on air. It does not wait for Take." : "Next puts the step on air.");
const stepsSig = (cues) => JSON.stringify(cues.map((c) => [c.id, c.name, c.actions, c.timerUs ?? null]));

/* ------------------------------------------------------------------ drawing */
const fill = (key, args) => esc(key).replace(/\{(\d+)\}/g, (_, n) => { const v = args[+n - 1]; return typeof v === "number" ? String(v) : `<span data-no-i18n>${esc(v)}</span>`; });
const whatHtml = (parts) => parts.map((p) => `<span class="what${p.empty ? " empty" : ""}">${glyph(p.ic)}<span>${fill(p.key, p.args)}</span></span>`).join("");
function thumb(s, ctx, sceneId, cls = "step-thumb") {
  const sc = sceneId && s.scenes.find((x) => x.id === sceneId);
  if (!sc) return `<span class="${cls} none" aria-hidden="true"></span>`;
  const uri = ctx?.engine?.thumb?.(sc.id);
  return `<span class="${cls}" aria-hidden="true" data-fill="${esc(colorOf(sc.layers?.[0]?.source))}">${uri ? `<img data-thumb="${esc(sc.id)}" src="${uri}" alt="">` : `<span class="letter" data-no-i18n>${esc([...sc.name][0] ?? "")}</span>`}</span>`;
}
const radio = (on, attrs, body, cls = "chip plain") => `<button type="button" class="${cls}" role="radio" aria-checked="${on}" tabindex="${on ? 0 : -1}" ${attrs}>${body}</button>`;
const compactQuery = "(max-width: 700px)";
const isCompact = () => typeof matchMedia === "function" && matchMedia(compactQuery).matches;
let watching = false;
let said = null;   // the id of the step a row tap made next: read out once the engine says it is

function emptyCard(s, ctx) {
  const sel = ctx.ui.selection;
  if (ctx.remote) return `<div class="card rd" data-testid="rundown-card"><div class="rd-empty" data-testid="rundown-empty"><b>Plan your show as steps.</b><p class="muted small">Build the rundown on the computer, then run it from here.</p></div></div>`;
  const ex = rundownExamples(s);
  return `<div class="card rd" data-testid="rundown-card"><div class="rd-empty" data-testid="rundown-empty">
    <b>Plan your show as steps.</b>
    <p class="muted small">Each step sets the scene, titles and clips at once. During the show you press one button: Next.</p>
    <div class="rd-first"><button class="btn primary" data-rd="add-first" data-testid="rd-add-first">${icon("plus")}Add the first step</button><span class="muted small">Saves what is on air now as step 1.</span></div>
    <div><button class="btn quiet" data-rd="examples" aria-expanded="${!!sel.rdExamples}" data-testid="rd-examples">Start from an example</button></div>
    ${sel.rdExamples ? `<div class="rd-examples" role="group" aria-label="Start from an example"><div class="row">${EXAMPLES.map(([k, l]) => `<button class="btn" data-rd="example" data-kind="${k}" data-testid="rd-example-${k}">${l}</button>`).join("")}</div><p class="muted small">The steps start empty. Open each one and choose what it shows.</p></div>` : ""}
    <p class="muted small rd-sample" data-testid="rd-sample"><span>Example:</span> ${ex.interview.map((n) => `<span>${n}</span>`).join(" › ")}</p>
  </div></div>`;
}

function editor(s, ctx, c, i) {
  const A = actionsOf(c), n = s.cues.length, titles = titlesOf(s);
  const scene = sceneOfStep(c), lay = A.find((a) => a.type === "layout")?.layout ?? "";
  const ov = A.filter((a) => a.type === "overlay"), setTitles = ov.length > 0;
  const media = A.find((a) => a.type === "media" && MEDIA_OPS.includes(a.command?.type));
  const bug = A.find((a) => a.type === "bug"), also = alsoDoes(c, s);
  const scenes = s.scenes.filter((x) => !x.hidden || x.id === scene);
  const secs = c.timerUs ? Math.round(c.timerUs / 1e6) : 0;
  const field = (label, body, id = "") => `<div class="step-field"${id ? ` data-testid="${id}"` : ""}><div class="step-label">${label}</div>${body}</div>`;
  return `<div class="step-editor" role="group" aria-label="Step ${i + 1}, ${esc(c.name)}" data-testid="step-editor">
    <label class="f step-field">Name <input type="text" maxlength="60" value="${esc(c.name)}" data-cuename="${i}" data-no-i18n></label>
    ${field("Scene", `<div class="step-tiles" role="radiogroup" aria-label="Scene" data-cuescene="${i}">${radio(!scene, 'data-scene=""', `<span class="step-thumb none" aria-hidden="true"></span><span>No change</span>`, "step-tile")}${scenes.map((x) => radio(x.id === scene, `data-scene="${esc(x.id)}"`, `${thumb(s, ctx, x.id)}<span data-no-i18n>${esc(x.name)}</span>`, "step-tile")).join("")}</div>`)}
    ${s.layouts?.length ? field("Layout", `<div class="chips" role="radiogroup" aria-label="Layout" data-cuelayout="${i}">${radio(!lay, 'data-layout=""', "No change")}${s.layouts.map((l) => radio(l.id === lay, `data-layout="${esc(l.id)}"`, `<span${l.custom ? " data-no-i18n" : ""}>${esc(l.name)}</span>`)).join("")}</div><p class="muted small">Changes this scene's layout until it is changed again.</p>`) : ""}
    ${field("Titles", titles.length ? `${switchRow("Set the titles", setTitles, `data-steptitles="${i}" data-testid="step-titles-set"`)}${setTitles ? `<div class="step-titles">${titles.map((t) => switchRow(user(t.name), !!ov.find((a) => a.overlay === t.id)?.on, `data-steptitle="${esc(t.id)}" data-testid="step-title-${esc(t.id)}"`)).join("")}</div><p class="muted small">Titles that are on show. The rest hide.</p>` : `<p class="muted small">Titles stay as they are.</p>`}` : `<p class="helpline" data-testid="step-no-titles">${icon("info")}<span>Add a title in Titles to show it from a step.</span></p>`)}
    ${s.media ? field("Clip", s.media.clips.length ? `<div class="chips" role="radiogroup" aria-label="Clip" data-cuemediaclip="${i}">${radio(!media, 'data-clip=""', "No clip")}${s.media.clips.map((x) => radio(media?.clip === x.id, `data-clip="${esc(x.id)}"`, `<span data-no-i18n>${esc(x.name)}</span>`)).join("")}</div>${media ? `<div class="seg" role="radiogroup" aria-label="What the clip does" data-cuemedia="${i}">${[["play", "Play"], ["pause", "Pause"], ["stop", "Stop"], ["restart", "Restart"]].map(([op, l]) => `<button type="button" role="radio" aria-checked="${media.command.type === op}" data-op="${op}">${l}</button>`).join("")}</div>` : ""}` : `<p class="helpline" data-testid="step-no-clips">${icon("info")}<span>Add a video in Media to play it from a step.</span></p>`) : ""}
    ${s.bug?.marks.length ? field("Brand mark", `<div class="seg" role="radiogroup" aria-label="Brand mark" data-cuebug="${i}">${[["", "No change", !bug], ["on", "Show", !!bug?.on], ["off", "Hide", !!bug && !bug.on]].map(([v, l, on]) => `<button type="button" role="radio" aria-checked="${on}" data-mark="${v}">${l}</button>`).join("")}</div>`, "step-mark") : ""}
    ${i < n - 1 ? `<div class="step-field">${switchRow("Go on by itself", secs > 0, `data-stepauto="${i}" data-testid="step-auto"`)}${secs > 0 ? `<label class="f step-secs">Seconds <input type="number" min="1" max="3600" step="1" value="${secs}" data-stepsecs="${i}" data-testid="step-auto-seconds"></label><p class="muted small">Next runs by itself after this long.</p>` : ""}</div>` : ""}
    ${also.length ? field("Also does", `<div class="step-also" data-testid="step-also">${whatHtml(also)}</div>`) : ""}
    <div class="row step-foot"><button class="btn" data-rd="duplicate" data-i="${i}" data-testid="step-duplicate">Duplicate</button><button class="btn destructive" data-rd="remove" data-i="${i}" data-testid="step-remove">Remove step</button><span class="grow"></span><button class="btn quiet" data-rd="close" data-testid="step-done">Done</button></div>
  </div>`;
}

function row(s, ctx, c, i, { edit, cur, next, open }) {
  const n = s.cues.length, parts = stepSummary(c, s, { last: i === n - 1 }), empty = !!parts[0].empty;
  const isNow = i === cur, isNext = i === next, live = isNow && nowIsOnAir(c, s), arm = !edit && !!s.rundown?.canArm;
  const state = `${isNow ? `<span class="step-state now${live ? "" : " stale"}"><i></i>Now</span>` : ""}${isNext ? `<span class="step-state next"><i></i>Next</span>` : ""}`;
  const label = `aria-label="Step ${i + 1}, ${esc(c.name)}" aria-describedby="cue-what-${i} cue-state-${i}"`;
  // an empty step's note is a button of its own while running (a row tap chooses the next step, it does not open one)
  const fillBtn = empty && !edit && !ctx.remote;
  const what = fillBtn ? "" : `<span class="step-what" id="cue-what-${i}" data-testid="cue-what-${i}">${whatHtml(parts)}</span>`;
  const body = `${thumb(s, ctx, sceneOfStep(c))}<span class="n" aria-hidden="true">${i + 1}</span><span class="step-text"><b class="step-name" data-no-i18n>${esc(c.name)}</b>${what}</span><span class="step-states" id="cue-state-${i}" data-testid="cue-state-${i}">${state}</span>`;
  const main = edit ? `<button type="button" class="step-main" data-cueopen="${i}" aria-expanded="${open}" ${label} title="Opens this step">${body}</button>`
    : arm ? `<button type="button" class="step-main" data-cuearm="${i}" ${label} title="Make this step next">${body}</button>`
      : `<div class="step-main" ${label} role="group">${body}</div>`;
  const tools = edit ? `<span class="step-handle" data-cuehandle="${i}" title="Drag to reorder" aria-hidden="true">${glyph("grip")}</span>` : "";
  const moves = edit ? `<span class="step-moves"><button class="btn quiet icon" data-cuemove="${i}" data-by="-1" aria-label="Move up" title="Move up" ${i === 0 ? "disabled" : ""}>${icon("up")}</button><button class="btn quiet icon" data-cuemove="${i}" data-by="1" aria-label="Move down" title="Move down" ${i === n - 1 ? "disabled" : ""}>${icon("down")}</button></span>` : "";
  return `<div class="step${isNow ? (live ? " now" : " now stale") : ""}${isNext ? " next" : ""}${edit ? " editing" : ""}${open ? " open" : ""}" role="listitem" data-cue="${i}" data-cueid="${esc(c.id)}"${isNow ? ' aria-current="step"' : ""}>
    <div class="step-row">${tools}${main}${moves}</div>
    ${fillBtn ? `<button type="button" class="btn quiet small step-fill" data-rd="fill" data-i="${i}" id="cue-what-${i}" data-testid="cue-what-${i}">${icon("info")}<span>Does nothing yet. Choose what it shows.</span></button>` : ""}
    ${open ? editor(s, ctx, c, i) : ""}</div>`;
}

export const rundownView = {
  render(s, ctx) {
    const sel = ctx.ui.selection, n = s.cues.length, R = s.rundown ?? {};
    if (!n) { sel.rdEdit = false; sel.rdOpen = null; return emptyCard(s, ctx); }
    const edit = !!sel.rdEdit && !ctx.remote, { cur, next, natural } = place(s), nx = s.cues[next], pv = cur >= 1 ? s.cues[cur - 1] : null;
    if (sel.rdExample && sel.rdExample.sig !== stepsSig(s.cues)) sel.rdExample = null;
    const openAt = edit ? s.cues.findIndex((c) => c.id === sel.rdOpen) : -1;
    const key = keyFor(s, "go"), help = helperLine(s, !!ctx.ui.previewMode);
    const prev = pv ? `<button class="btn quiet rd-prev" data-act="cue_back" data-testid="rd-back" aria-label="Previous: ${esc(pv.name)}" title="Run the step before again">${icon("back")}<span class="rd-wide">Previous: ${user(pv.name)}</span><span class="rd-narrow">Previous</span></button>` : "";
    const go = nx ? `<button class="btn primary rd-next" data-act="cue_go" data-testid="rd-go" aria-label="Next: ${esc(nx.name)}">${icon("play")}<span class="rd-nextname">Next: ${user(nx.name)}</span>${key ? `<kbd>${esc(key)}</kbd>` : ""}</button>`
      : `<span class="rd-endbox"><span class="rd-end" role="status" data-testid="rd-end">End of the rundown</span>${R.canArm ? `<button class="btn" data-rd="restart" data-testid="rd-restart">Back to the start</button>` : ""}</span>`;
    const undo = !edit ? "" : sel.rdExample ? `<button class="btn quiet" data-rd="unexample" data-testid="rd-example-remove">Remove the example</button>` : R.canUndo ? `<button class="btn quiet" data-act="rundown_undo" data-testid="rd-undo">Undo</button>` : "";
    const tools = ctx.remote ? "" : `<span class="rd-tools">${undo}<button class="btn quiet" data-rd="edit" aria-pressed="${edit}" data-testid="rd-edit">${edit ? "Done" : "Edit"}</button></span>`;
    const helpHtml = !nx ? "" : help.kind === "countdown" ? `<p class="small rd-help rd-count" data-testid="rundown-help" role="status">${glyph("timer")}<span>Next in ${help.n} s</span></p>`
      : help.kind === "empty" && !ctx.remote && !edit ? `<p class="rd-help"><button type="button" class="btn quiet small step-fill" data-rd="fill" data-i="${next}" data-testid="rundown-help">${icon("info")}<span>${help.key}</span></button></p>`
        : `<p class="muted small rd-help" data-testid="rundown-help">${help.key}</p>`;
    const { rows, hidden } = visibleSteps(n, cur, next, { compact: isCompact() && !edit, all: !!sel.rdAll });
    const list = rows.map((i) => row(s, ctx, s.cues[i], i, { edit, cur, next, open: i === openAt })).join("");
    const more = hidden ? `<button type="button" class="btn quiet rd-all" data-rd="all" data-testid="rd-all">All ${n} steps</button>` : "";
    const add = edit ? `<div class="row rd-add"><button class="btn" data-rd="add" data-testid="cue-add">${icon("plus")}Add what is on air now</button><button class="btn quiet" data-rd="add-empty" data-testid="cue-add-empty">Add an empty step</button></div>` : "";
    return `<div class="card rd${edit ? " rd-editing" : ""}" data-testid="rundown-card"><div class="rd-bar">${prev}${go}${tools}</div>${helpHtml}
      <div class="rd-list" role="list" aria-label="Rundown">${list}</div>${more}${add}<p class="sr-only" role="status" data-testid="rd-said">${said && nx?.id === said && next !== natural ? `${user(nx.name)} is next` : ""}</p></div>`;
  },
  mount(main, s, ctx) {
    const sel = ctx.ui.selection, send = ctx.send, R = s.rundown ?? {}, { cur, next, natural } = place(s);
    if (!watching && typeof matchMedia === "function") { watching = true; matchMedia(compactQuery).addEventListener("change", () => ctx.rerender()); }
    const fresh = () => ctx.engine.state();
    const focusOn = (q) => document.querySelector(`#main ${q}`)?.focus();
    main.querySelectorAll(".step-thumb[data-fill]").forEach((e) => { e.style.background = e.dataset.fill; });
    const setActions = (i, actions, extra = {}) => send("cue_set", { index: i, actions, ...extra });
    const openStep = (i) => { sel.rdEdit = true; sel.rdOpen = s.cues[i]?.id ?? null; ctx.rerender(); focusOn("[data-cuename]"); };
    const move = (from, to, then) => { if (to < 0 || to >= s.cues.length || to === from) return; Promise.resolve(send("cue_move", { from, to })).then(() => then?.(to)); };
    const remove = async (i) => {
      const c = s.cues[i]; if (!c) return;
      const note = `The step leaves the rundown. Its scene, titles and clips stay in the project.${i === cur ? " Nothing changes on air." : ""}`;
      if (!(await ctx.ask('Remove "{1}"?', c.name, note, "Remove"))) return;   // the only place that sends cue_remove
      if (sel.rdOpen === c.id) sel.rdOpen = null;
      send("cue_remove", i);
    };
    const act = {
      "add-first": () => send("cue_add", captureStage(s)),
      examples: () => { sel.rdExamples = !sel.rdExamples; ctx.rerender(); focusOn(sel.rdExamples ? "[data-rd=example]" : "[data-rd=examples]"); },
      example: async (el) => {
        const cues = rundownExamples(s)[el.dataset.kind].map((name) => ({ name: tr(name), actions: [] }));
        if (R.canAddMany) await send("cue_add_many", { cues }); else for (const c of cues) await send("cue_add", c);
        const now = fresh(); if (!now.cues.length) return;
        Object.assign(sel, { rdExamples: false, rdEdit: true, rdOpen: now.cues[0].id, rdExample: { undos: R.canAddMany ? 1 : cues.length, sig: stepsSig(now.cues) } });
        ctx.rerender(); focusOn("[data-cuename]");
      },
      unexample: async () => { const k = sel.rdExample?.undos ?? 0; sel.rdExample = null; for (let j = 0; j < k; j++) await send("rundown_undo"); ctx.rerender(); },
      edit: () => { sel.rdEdit = !sel.rdEdit; if (!sel.rdEdit) sel.rdOpen = null; ctx.rerender(); focusOn("[data-rd=edit]"); },
      all: () => { sel.rdAll = true; ctx.rerender(); },
      restart: () => send("cue_arm", 0),
      fill: (el) => openStep(+el.dataset.i),
      close: () => { const at = s.cues.findIndex((c) => c.id === sel.rdOpen); sel.rdOpen = null; ctx.rerender(); focusOn(`[data-cueopen="${at}"]`); },
      add: () => { const at = s.cues.findIndex((c) => c.id === sel.rdOpen); send("cue_add", { ...captureStage(s), ...(at >= 0 ? { after: at } : {}) }); },
      "add-empty": () => send("cue_add", { name: freeName(tr(`Step ${s.cues.length + 1}`), s.cues), actions: [] }),
      duplicate: (el) => { const i = +el.dataset.i, c = s.cues[i]; send("cue_add", { name: freeName(`${c.name} ${tr("copy")}`, s.cues), actions: structuredClone(actionsOf(c)), timerUs: c.timerUs ?? null, after: i }); },
      remove: (el) => remove(+el.dataset.i),
    };
    main.querySelectorAll("[data-rd]").forEach((el) => el.addEventListener("click", () => act[el.dataset.rd]?.(el)));
    // running: a row chooses what Next will run. It never puts anything on air.
    main.querySelectorAll("[data-cuearm]").forEach((el) => el.addEventListener("click", () => {
      const i = +el.dataset.cuearm;
      if (i === natural) { said = null; if (next !== natural) send("cue_arm", null); return; }   // back to the plain order
      if (i === next) return;
      said = s.cues[i].id; send("cue_arm", i);
    }));
    // editing: a row opens its editor (one at a time); Alt+arrows and the arrow buttons reorder; Delete asks first
    main.querySelectorAll("[data-cueopen]").forEach((el) => {
      const i = +el.dataset.cueopen;
      el.addEventListener("click", () => { sel.rdOpen = sel.rdOpen === s.cues[i].id ? null : s.cues[i].id; ctx.rerender(); });
      el.addEventListener("keydown", (e) => {
        if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); move(i, i + (e.key === "ArrowUp" ? -1 : 1), (to) => focusOn(`[data-cueopen="${to}"]`)); }
        else if (e.key === "Delete") { e.preventDefault(); remove(i); }
      });
    });
    main.querySelectorAll("[data-cuemove]").forEach((el) => el.addEventListener("click", () => {
      const i = +el.dataset.cuemove, by = +el.dataset.by;
      move(i, i + by, (to) => { const b = document.querySelector(`#main [data-cuemove="${to}"][data-by="${by}"]`); (b && !b.disabled ? b : document.querySelector(`#main [data-cuemove="${to}"][data-by="${-by}"]`))?.focus(); });
    }));
    // drag by the handle (pointer); the arrow buttons are its keyboard equal
    main.querySelectorAll("[data-cuehandle]").forEach((h) => h.addEventListener("pointerdown", (e) => {
      e.preventDefault(); const from = +h.dataset.cuehandle, rows = [...main.querySelectorAll(".step")]; let to = from;
      ctx.ui.dragging = true; h.setPointerCapture(e.pointerId); rows[from].classList.add("dragging");
      const mark = () => rows.forEach((r, j) => { r.classList.toggle("drop-before", j === to && to < from); r.classList.toggle("drop-after", j === to && to > from); });
      const moveTo = (m) => { to = rows.findIndex((r) => { const b = r.getBoundingClientRect(); return m.clientY < b.top + b.height / 2; }); if (to < 0) to = rows.length - 1; else if (to > from) to -= 1; mark(); };
      const up = () => { h.removeEventListener("pointermove", moveTo); h.removeEventListener("pointerup", up); h.removeEventListener("pointercancel", up); ctx.ui.dragging = false; if (to !== from) send("cue_move", { from, to }); else ctx.rerender(); };
      h.addEventListener("pointermove", moveTo); h.addEventListener("pointerup", up); h.addEventListener("pointercancel", up);
    }));
    // the step editor: every change is sent at once, as one new action list (what it does not own is kept)
    const at = s.cues.findIndex((c) => c.id === sel.rdOpen), c = s.cues[at], A = actionsOf(c);
    main.querySelectorAll("[data-cuename]").forEach((e) => e.addEventListener("change", () => { const name = e.value.trim(); if (name) send("cue_rename", { index: +e.dataset.cuename, name }); else ctx.rerender(); }));
    if (c) {
      const pick = (q, f) => main.querySelectorAll(q).forEach((b) => b.addEventListener("click", () => f(b)));
      pick("[data-cuescene] [role=radio]", (b) => setActions(at, withScene(A, b.dataset.scene)));
      pick("[data-cuelayout] [role=radio]", (b) => setActions(at, withLayout(A, b.dataset.layout)));
      pick("[data-cuemediaclip] [role=radio]", (b) => setActions(at, withClip(A, b.dataset.clip, A.find((a) => a.type === "media")?.command?.type ?? "play")));
      pick("[data-cuemedia] [role=radio]", (b) => setActions(at, withClip(A, A.find((a) => a.type === "media").clip, b.dataset.op)));
      pick("[data-cuebug] [role=radio]", (b) => setActions(at, withMark(A, b.dataset.mark === "" ? null : b.dataset.mark === "on")));
      const titles = titlesOf(s), shown = () => Object.fromEntries(titles.map((t) => [t.id, !!main.querySelector(`[data-steptitle="${CSS.escape(t.id)}"]`)?.checked]));
      main.querySelector("[data-steptitles]")?.addEventListener("change", (e) => setActions(at, withTitles(A, e.target.checked ? Object.fromEntries(titles.map((t) => [t.id, false])) : null)));
      main.querySelectorAll("[data-steptitle]").forEach((e) => e.addEventListener("change", () => setActions(at, withTitles(A, shown()))));
      main.querySelector("[data-stepauto]")?.addEventListener("change", (e) => setActions(at, A, { timerUs: e.target.checked ? 10e6 : null }));
      main.querySelector("[data-stepsecs]")?.addEventListener("change", (e) => setActions(at, A, { timerUs: Math.min(3600, Math.max(1, Math.round(+e.target.value || 10))) * 1e6 }));
    }
    // radio groups: the arrow keys move and choose, as a set of radio buttons does
    main.querySelectorAll(".rd [role=radiogroup]").forEach((g) => g.addEventListener("keydown", (e) => {
      const d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key]; if (!d || e.altKey) return;
      const all = [...g.querySelectorAll("[role=radio]")], k = all.indexOf(document.activeElement); if (k < 0) return;
      e.preventDefault(); const to = all[(k + d + all.length) % all.length]; to.focus(); to.click();
    }));
  },
};

/** The button under the picture: what Next will put on air, with the key that does it. */
export function stageChip(s, ctx) {
  if (!s.cues.length) return "";
  const { cur, next } = place(s), nx = s.cues[next], cu = s.cues[cur], key = keyFor(s, "go");
  const now = `<span class="sr-only" data-testid="cue-card">Now: ${cu ? user(cu.name) : "not started"}</span>`;
  if (!nx) return `<span class="nextchip end" role="status" data-testid="cue-end"><span>End of the rundown</span>${now}</span>`;
  return `<button class="btn nextchip" data-act="cue_go" data-testid="cue-go" title="${takesLine(!!ctx?.ui?.previewMode)}">${icon("play")}<span>Next: ${user(nx.name)}</span>${key ? ` <kbd>${esc(key)}</kbd>` : ""}${now}</button>`;
}
