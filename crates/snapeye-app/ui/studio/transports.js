// Three ways the page reaches a Studio engine, all with the same shape:
//   state() -> snapshot (sync, last known)   press(id, arg) / setOption(id, v) -> Promise
//   subscribe(fn) -> unsubscribe             colors -> {sourceId: css colour} (placeholder pictures)
import { createFakeEngine, sourcePicture } from "./fake-engine.js";
import { toSnapshot, toRequest } from "./protocol.js";
import { slimCaller } from "./slim.js";

const SRC_COLORS = { cam1: "#3b6fd6", cam2: "#2b9a8a", cam3: "#8a4fd6", slides: "#d65a8a", bed: "#4a5568" };

/** The desktop app: Tauri command `studio_dispatch` (wire format of STUDIO-PROTOCOL.md). It answers on the window's own
 *  thread, so the one request that can take seconds (reading a video to add) goes to `studio_import`, which does not. */
export function tauriEngine() {
  const raw = (req) => window.__TAURI__.core.invoke(req.op === "press" && req.id === "media_import" ? "studio_import" : "studio_dispatch", { request: req });
  const call = (req) => raw(req).then(unwrap);
  const eng = remoteLike(call, raw);
  const inv = window.__TAURI__.core.invoke;
  // The sample studio: loaded on a new set-up by the app, cleared in one action.
  eng.demo = { load: () => inv("studio_demo", { action: "load" }), auto: () => inv("studio_demo", { action: "auto" }), clear: () => inv("studio_demo", { action: "clear" }), marks: () => inv("studio_demo", { action: "marks" }) };
  // Open Studio when signing in: only where the app supports it (Windows today).
  eng.login = { get: () => inv("studio_login_get"), set: (on) => inv("studio_login_set", { on }) };
  return eng;
}
/** A browser on the phone-remote server: POST /api/studio with the same bearer token. */
export function httpEngine(token) {
  const raw = (req) => fetch("/api/studio", {
    method: "POST", headers: { "Content-Type": "application/json", "X-SnapEye": "1" }, body: JSON.stringify(req),
  }).then((r) => r.json());
  return remoteLike((req) => raw(req).then(unwrap), raw);
}
/** What a refusal says to the person. Where it carries a code, our own translated words lead and the
 *  engine's text (which names what to install) follows. */
export const refusal = (r) => (r.code === "media_support_missing" ? `This computer can't read this video yet: ${r.error}` : r.error || "That didn't work");
const unwrap = (r) => { if (!r.ok) throw Object.assign(new Error(refusal(r)), { code: r.code, feature: r.feature, plan: r.plan }); return r.state; };
/** Wraps a wire-format caller (Tauri or HTTP) in the page's engine shape via protocol.js. */
function remoteLike(fullCall, raw) {
  const call = slimCaller(fullCall, raw);
  // Live pictures for the source strip: ask the host to make them (renewed every few seconds, it
  // lapses on its own), and fetch only the ones whose version changed.
  const thumbs = new Map(); let watchAt = 0;
  // The Effects panel's own request (client studio-effects), only while it is open: the raw pictures of
  // the sources it offers, under source:<id> (design/STUDIO-EFFECTS.md 6). Ended when the panel closes.
  let fxIds = [], fxAt = 0;
  const watch = () => {
    const now = Date.now(); if (!snap) return;
    if (now - watchAt >= 4000) { watchAt = now; call({ op: "press", id: "thumbnails_watch", arg: { client: "studio-page", scenes: snap.scenes.map((x) => x.id), max_w: 320, fps: 5 } }).catch(() => {}); }
    if (fxIds.length && now - fxAt >= 4000) { fxAt = now; call({ op: "press", id: "thumbnails_watch", arg: { client: "studio-effects", sources: fxIds, max_w: 480, fps: 5 } }).catch(() => {}); }
  };
  const watchSources = (ids) => {
    const next = [...new Set(ids)].slice(0, 16);
    if (!next.length && fxIds.length) call({ op: "press", id: "thumbnails_unwatch", arg: { client: "studio-effects" } }).catch(() => {});
    if (next.join() !== fxIds.join()) fxAt = 0;
    fxIds = next; watch();
  };
  const fetchThumbs = (sv) => {
    const item = (sv.items || []).find((i) => i.kind === "thumbnails"); if (!item) return;
    for (const [id, v] of Object.entries(item.versions || {})) {
      const c = thumbs.get(id); if (c && (c.v === v || c.busy)) continue;
      thumbs.set(id, { ...(c || {}), busy: true });
      raw({ op: "thumbnail", id }).then((r) => {
        thumbs.set(id, { v, uri: r?.thumbnail || c?.uri || null });
        const uri = thumbs.get(id).uri; if (uri) document.querySelectorAll(`[data-thumb="${CSS.escape(id)}"]`).forEach((im) => { im.src = uri; });
      }, () => thumbs.set(id, { ...(c || {}), busy: false }));
    }
  };
  let snap = null, timer = 0, t0 = Date.now(), noticeId = 0, lastStatus = ""; const subs = new Set();
  const take = (sv) => {
    const ctx = { now: Date.now() - t0, log: snap?.log, recStart: snap?.recording.on ? snap.recording.startedAt : Date.now() - t0 };
    const next = toSnapshot(sv, ctx);
    if (next.status !== lastStatus) { lastStatus = next.status; noticeId++; }
    next.notices.forEach((n) => (n.id = noticeId));
    if (snap && snap.program !== next.program) next.log = [...(snap.log || []), { at: ctx.now, scene: next.program, origin: "engine" }].slice(-50);
    snap = next; subs.forEach((f) => f()); return snap;
  };
  let lastError = "";
  const poll = () => call({ op: "state" }).then((sv) => { lastError = ""; const r = take(sv); watch(); fetchThumbs(sv); return r; }, (e) => { lastError = (e && e.message) || String(e); if (snap) { snap = { ...snap, offline: true }; subs.forEach((f) => f()); } });
  const send = async (id, arg) => { const req = toRequest(id, arg, snap); return req ? take(await call(req)) : snap; };
  return {
    // a picture of a title draft, drawn by the engine (no show needed)
    // `font` hears whether the words need a Chinese, Japanese or Korean font this computer lacks
    preview: (r, font) => raw({ ...r, op: "design_preview" }).then((x) => { if (!x.ok) throw new Error(x.error); font?.(!!x.no_cjk_font); return x.png; }),
    // the program or preview as the engine draws it, `w` device pixels wide
    picture: (which, w) => raw({ op: "picture", which, w }).then((r) => r?.picture ?? null),
    state: () => snap, colors: SRC_COLORS, thumb: (id) => thumbs.get(id)?.uri ?? null, watchSources, lastError: () => lastError,
    start() { poll(); timer = setInterval(poll, 500); }, stop() { clearInterval(timer); },
    subscribe(f) { subs.add(f); return () => subs.delete(f); },
    press: (id, arg) => send(id, arg),
    setOption: (id, value) => send("opt:" + id, value),
  };
}

/** The fake engine; with ?clock=manual the test advances time, otherwise it runs in real time. */
export function fakeEngine(params) {
  const eng = createFakeEngine({ plan: params.get("plan") || undefined, samplech: params.has("samplech"), firstrun: params.has("firstrun"), wizardDone: params.get("wizard") === "done", keys: params.has("keys"), editReal: params.has("editreal"), slowStart: params.has("slowstart"), phone: params.has("phone"), media: params.has("media"), bug: params.has("bug"), stream: params.has("stream"), noNdiPlatform: params.has("noNdiPlatform"), sessionKeys: params.has("sessionKeys"), follow: params.get("follow") || false, inputs: params.get("inputs") === "empty" ? "empty" : params.has("inputs"), designer: params.has("designer"), oldRundown: params.has("oldrundown"), noRundown: params.has("norundown") });
  let timer = 0;
  let login = false;
  eng.login = { get: async () => login, set: async (on) => { login = !!on; } };
  // Stands in for the engine's title preview: a tiny PNG, and a note of every request so a test can read what was asked.
  eng.previewAsked = [];
  eng.preview = async (req) => { eng.previewAsked.push(structuredClone(req ?? null)); return "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="; };
  // Every press, in order, so a test can say what a control sent.
  eng.pressed = [];
  { const press = eng.press.bind(eng); eng.press = (id, arg) => { eng.pressed.push([id, arg === undefined ? null : structuredClone(arg)]); return press(id, arg); }; }
  // ?live=1: stands in for the host's program and preview pictures, and notes the widths asked for
  if (params.has("live")) { eng.asked = []; eng.picture = async (which, w) => { eng.asked.push([which, w]); return "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="; }; }
  // ?thumbs=1: stands in for the host's live pictures (a tiny grey PNG for every scene)
  // ?builtin=1: the engine's own "Paused" scene, which stays out of the strip until it is used
  if (params.has("builtin")) { const base = eng.state; eng.state = () => { const s = base(); return s && { ...s, scenes: [...s.scenes, { id: "pause-card", name: "Paused", hidden: true, layers: [] }] }; }; }
  // a source's own picture (source:<id>, the Effects panel's backdrop) is always there; scene pictures only with ?thumbs=1
  { const grey = params.has("thumbs") ? "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==" : null;
    eng.thumb = (id) => (String(id).startsWith("source:") ? sourcePicture(String(id).slice(7)) : grey); }
  // what the Effects panel asked to watch, so a test can read it
  eng.watched = []; eng.watchSources = (ids) => { eng.watched = [...ids]; };
  eng.start = () => { if (params.get("clock") !== "manual") timer = setInterval(() => eng.tick(100), 100); };
  eng.stop = () => clearInterval(timer);
  return eng;
}

/** The pretend engine with a sample scene in it, so the page's sample marks can be tested. */
function withSamples(eng, params) {
  let on = true; const base = eng.state;
  eng.state = () => { const s = base(); return s && on ? { ...s, scenes: [...s.scenes, { id: "demo-two-up", name: "Two-up", hidden: false, layers: [] }] } : s; };
  eng.demo = { marks: async () => !params.has("nomarks"), auto: async () => {}, clear: async () => { on = false; await eng.press("set_preview", base().scenes[1].id); } };
  return eng;
}

export function pickEngine(params) {
  if (params.get("engine") === "fake") return params.has("samples") ? withSamples(fakeEngine(params), params) : fakeEngine(params);
  if (params.get("engine") === "http") return httpEngine("");   // the full page, talking to a Studio endpoint (tests, a second computer)
  if (window.__TAURI__?.core) return tauriEngine();
  if (params.get("remote")) return httpEngine(params.get("t") || sessionStorage.getItem("snapeye-token") || "");
  return fakeEngine(params);   // opened as a plain file or from the docs site: a demo with the pretend engine
}
