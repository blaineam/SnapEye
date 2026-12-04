// Three ways the page reaches a Studio engine, all with the same shape:
//   state() -> snapshot (sync, last known)   press(id, arg) / setOption(id, v) -> Promise
//   subscribe(fn) -> unsubscribe             colors -> {sourceId: css colour} (placeholder pictures)
import { createFakeEngine } from "./fake-engine.js";
import { toSnapshot, toRequest } from "./protocol.js";

const SRC_COLORS = { cam1: "#3b6fd6", cam2: "#2b9a8a", cam3: "#8a4fd6", slides: "#d65a8a", bed: "#4a5568" };

/** The desktop app: Tauri commands `studio_dispatch` (wire format of STUDIO-PROTOCOL.md). */
export function tauriEngine() {
  const call = (req) => window.__TAURI__.core.invoke("studio_dispatch", { request: req }).then(unwrap);
  const eng = remoteLike(call);
  const inv = window.__TAURI__.core.invoke;
  // Open Studio when signing in: only where the app supports it (Windows today).
  eng.login = { get: () => inv("studio_login_get"), set: (on) => inv("studio_login_set", { on }) };
  return eng;
}
/** A browser on the phone-remote server: POST /api/studio with the same bearer token. */
export function httpEngine(token) {
  const call = (req) => fetch("/api/studio", {
    method: "POST", headers: { "Content-Type": "application/json", "X-SnapEye": "1" }, body: JSON.stringify(req),
  }).then((r) => r.json()).then(unwrap);
  return remoteLike(call);
}
const unwrap = (r) => { if (!r.ok) throw new Error(r.error || "That didn't work"); return r.state; };
/** Wraps a wire-format caller (Tauri or HTTP) in the page's engine shape via protocol.js. */
function remoteLike(call) {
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
  const poll = () => call({ op: "state" }).then((sv) => { lastError = ""; return take(sv); }, (e) => { lastError = (e && e.message) || String(e); if (snap) { snap = { ...snap, offline: true }; subs.forEach((f) => f()); } });
  const send = async (id, arg) => { const req = toRequest(id, arg, snap); return req ? take(await call(req)) : snap; };
  return {
    state: () => snap, colors: SRC_COLORS, lastError: () => lastError,
    start() { poll(); timer = setInterval(poll, 500); }, stop() { clearInterval(timer); },
    subscribe(f) { subs.add(f); return () => subs.delete(f); },
    press: (id, arg) => send(id, arg),
    setOption: (id, value) => send("opt:" + id, value),
  };
}

/** The fake engine; with ?clock=manual the test advances time, otherwise it runs in real time. */
export function fakeEngine(params) {
  const eng = createFakeEngine({ wizardDone: params.get("wizard") === "done", keys: params.has("keys"), editReal: params.has("editreal"), slowStart: params.has("slowstart"), phone: params.has("phone"), media: params.has("media"), bug: params.has("bug"), stream: params.has("stream"), follow: params.get("follow") || false });
  let timer = 0;
  let login = false;
  eng.login = { get: async () => login, set: async (on) => { login = !!on; } };
  eng.start = () => { if (params.get("clock") !== "manual") timer = setInterval(() => eng.tick(100), 100); };
  eng.stop = () => clearInterval(timer);
  return eng;
}

export function pickEngine(params) {
  if (params.get("engine") === "fake") return fakeEngine(params);
  if (params.get("engine") === "http") return httpEngine("");   // the full page, talking to a Studio endpoint (tests, a second computer)
  if (window.__TAURI__?.core) return tauriEngine();
  if (params.get("remote")) return httpEngine(params.get("t") || sessionStorage.getItem("snapeye-token") || "");
  return fakeEngine(params);   // opened as a plain file or from the docs site: a demo with the pretend engine
}
