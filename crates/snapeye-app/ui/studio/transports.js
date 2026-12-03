// Three ways the page reaches a Studio engine, all with the same shape:
//   state() -> snapshot (sync, last known)   press(id, arg) / setOption(id, v) -> Promise
//   subscribe(fn) -> unsubscribe             colors -> {sourceId: css colour} (placeholder pictures)
import { createFakeEngine } from "./fake-engine.js";

const SRC_COLORS = { cam1: "#3b6fd6", cam2: "#2b9a8a", cam3: "#8a4fd6", slides: "#d65a8a", bed: "#4a5568" };

/** The desktop app: Tauri commands `studio_dispatch` (wire format of STUDIO-PROTOCOL.md). */
export function tauriEngine() {
  const call = (req) => window.__TAURI__.core.invoke("studio_dispatch", { request: req }).then(unwrap);
  return remoteLike(call);
}
/** A browser on the phone-remote server: POST /api/studio with the same bearer token. */
export function httpEngine(token) {
  const call = (req) => fetch("/api/studio" + (token ? `?t=${encodeURIComponent(token)}` : ""), {
    method: "POST", headers: { "Content-Type": "application/json", ...(token ? { Authorization: `Bearer ${token}` } : {}) }, body: JSON.stringify(req),
  }).then((r) => r.json()).then(unwrap);
  return remoteLike(call);
}
const unwrap = (r) => { if (!r.ok) throw new Error(r.error || "That didn't work"); return r.state; };
function remoteLike(call) {
  let last = null, timer = 0; const subs = new Set();
  const take = (st) => { last = st; subs.forEach((f) => f()); return st; };
  const poll = () => call({ op: "state" }).then(take, () => { if (last) { last = { ...last, offline: true }; subs.forEach((f) => f()); } });
  return {
    state: () => last, colors: SRC_COLORS,
    start() { poll(); timer = setInterval(poll, 500); }, stop() { clearInterval(timer); },
    subscribe(f) { subs.add(f); return () => subs.delete(f); },
    press: (id, arg) => call({ op: "press", id, arg: arg ?? null }).then(take),
    setOption: (id, value) => call({ op: "set_option", id, value }).then(take),
  };
}

/** The fake engine; with ?clock=manual the test advances time, otherwise it runs in real time. */
export function fakeEngine(params) {
  const eng = createFakeEngine({ wizardDone: params.get("wizard") === "done" });
  let timer = 0;
  eng.start = () => { if (params.get("clock") !== "manual") timer = setInterval(() => eng.tick(100), 100); };
  eng.stop = () => clearInterval(timer);
  return eng;
}

export function pickEngine(params) {
  if (params.get("engine") === "fake") return fakeEngine(params);
  if (window.__TAURI__?.core) return tauriEngine();
  if (params.get("remote")) return httpEngine(params.get("t") || sessionStorage.getItem("snapeye-token") || "");
  return fakeEngine(params);   // opened as a plain file or from the docs site: a demo with the pretend engine
}
