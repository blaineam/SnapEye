// A deterministic stand-in for the Studio engine, speaking the state/press/setOption shape of
// design/STUDIO-PROTOCOL.md. The UI is built and tested against this; the real engine replaces it
// behind the same four calls (state, press, setOption, subscribe). Time only moves when tick() is
// called, so every test is repeatable.

const SRC = [
  { id: "cam1", name: "Camera 1 (pulpit)", kind: "camera", color: "#3b6fd6" },
  { id: "cam2", name: "Camera 2 (wide)", kind: "camera", color: "#2b9a8a" },
  { id: "cam3", name: "Camera 3 (choir)", kind: "camera", color: "#8a4fd6" },
  { id: "slides", name: "Slides (capture card)", kind: "screen", color: "#d65a8a" },
  { id: "bed", name: "Standby card", kind: "image", color: "#4a5568" },
];
const MICS = ["cam1", "cam2", "cam3"];
// Who speaks when in the pretend service (ms): [source, from, to]
const TALK = [["cam1", 0, 6000], ["cam2", 6000, 9000], ["cam1", 9000, 12000], ["cam2", 12000, 14000], ["cam1", 14000, 24000], ["cam3", 24000, 27000], ["cam1", 27000, 29000], ["cam3", 29000, 31000], ["cam1", 31000, 40000]];
// What the pretend speaker says, and when (ms): [id, from, to, text]
const SPEECH = [["l1", 0, 5500, "Good morning everyone and welcome"], ["l2", 6000, 8500, "Thanks for joining us today"], ["l3", 9500, 11500, "Please open your Bibles"], ["l4", 14500, 22000, "Let us read together from the book of Psalms"], ["l5", 24500, 26500, "The choir will now lead us"], ["l6", 31500, 38000, "Thank you all for coming this morning"]];
export const CHROMA_GREEN = { on: true, keyer: "builtin", color: [0, 177, 64], similarity: 0.15, smoothness: 0.08, despill: 0.5, erode: 0, feather: 0, garbage: [0, 0, 1, 1], holdout: [-1, -1, -1, -1], lightWrap: 0, wrapRadius: 3 };
const CHROMA_BLUE = { ...CHROMA_GREEN, color: [0, 71, 187] };
const rect = (x, y, w, h) => ({ x, y, w, h });
const layer = (source, r, extra = {}) => ({ source, rect: r, opacity: 1, visible: true, luma: null, ...extra });
export const CLEANUP_FEATURES = [["tone", "Tone balance", "Evens out the sound against a target curve for what it hears (voice, music, room)"], ["level", "Level and dynamics", "Keeps the volume steady without squashing it"], ["noise", "Noise reduction", "Takes out hiss and steady background noise"], ["hum", "Hum removal", "Finds and removes mains hum and its harmonics"], ["gate", "Gate", "Quietens the microphone between words, following the noise floor"], ["deess", "De-ess", "Softens harsh S sounds"], ["room", "Room and reverb reduction", "Makes a distant or echoey voice sound closer"], ["feedback", "Feedback guard", "Catches a howl before it builds"], ["ducking", "Auto-ducking", "Lowers music while someone speaks"], ["masking", "Mic masking", "Keeps two people talking at once clear"]];
const FEATURES_FOR = (kind) => (kind === "master" ? ["tone", "level", "limiter"] : kind === "music" ? ["tone", "level", "ducking"] : ["tone", "level", "noise", "hum", "gate", "deess", "room", "feedback", "masking"]);
const CTL = (label, min, max, value, auto = null, step = 1, unit = "") => ({ label, min, max, step, value, auto, unit });
const mkCam = (id, name, kind, controls, extra = {}) => ({ id, name, kind, online: true, health: { latencyMs: kind === "ip" ? 120 : 30, fps: 30, level: "good" }, controls, presets: [], ptz: null, look: { luma: 0.5, warm: 0, sat: 0.5 }, ...extra });
const lookOf = (c) => {
  const v = (k) => c.controls[k]?.value;
  return { luma: 0.5 + ((v("exposure") ?? 50) - 50) / 200 + ((v("brightness") ?? 50) - 50) / 250 + (c.look.luma - 0.5), warm: c.look.warm + ((v("wb") ?? 5600) - 5600) / 4000, sat: c.look.sat + ((v("saturation") ?? 50) - 50) / 200 };
};
const dist = (a, b) => Math.round((Math.abs(a.luma - b.luma) + Math.abs(a.warm - b.warm) + Math.abs(a.sat - b.sat)) * 100) / 100;
export const TRANSITIONS = [["cut", "Cut"], ["fade", "Fade"], ["dip", "Dip to black"], ["slide", "Slide"], ["wipe", "Wipe"], ["stinger", "Stinger"]];

export function createFakeEngine(opts = {}) {
  let now = 0, seq = 0;
  const subs = new Set();
  const s = {
    clock: 0,
    sources: SRC.map(({ id, name, kind }) => ({ id, name, kind })),
    scenes: [
      { id: "wide", name: "Wide", layers: [layer("cam2", rect(0, 0, 1, 1))] },
      { id: "pulpit", name: "Pulpit", layers: [layer("cam1", rect(0, 0, 1, 1))] },
      { id: "choir", name: "Choir", layers: [layer("cam3", rect(0, 0, 1, 1))] },
      { id: "slides", name: "Slides over camera", layers: [layer("cam2", rect(0, 0, 1, 1)), layer("slides", rect(0, 0, 1, 1), { luma: { threshold: 0.12, softness: 0.05, invert: false } })] },
      { id: "standby", name: "Please stand by", layers: [layer("bed", rect(0, 0, 1, 1))] },
    ],
    keyers: { builtin: { available: true }, neural: { available: false, why: "No background-removal model is installed" }, external: { available: false, command: "" } },
    program: "wide", preview: "pulpit", beforeStandby: null,
    transition: { kind: "fade", ms: 500, active: null },
    cues: [
      { id: "c1", name: "Welcome", scene: "wide", note: "Fade up on the wide shot" },
      { id: "c2", name: "Reading", scene: "pulpit", title: { template: "lower", values: { name: "Pastor Sam", role: "Reading" } } },
      { id: "c3", name: "Song one", scene: "slides" },
      { id: "c4", name: "Choir", scene: "choir" },
      { id: "c5", name: "Message", scene: "pulpit" },
    ],
    cueIndex: -1,
    titleTemplates: [
      { id: "lower", name: "Lower third", fields: [{ id: "name", label: "Name", default: "Name" }, { id: "role", label: "Role", default: "Role" }] },
      { id: "banner", name: "Banner", fields: [{ id: "text", label: "Text", default: "Welcome" }] },
    ],
    titlesOn: [],
    mixer: {
      channels: [
        { id: "mic1", name: "Pulpit mic", gain: -6, mute: false, level: -60, chain: [{ id: "eq", name: "smart:EQ", bypass: false }, { id: "comp", name: "smart:comp", bypass: false }] },
        { id: "mic2", name: "Room mic", gain: -9, mute: false, level: -60, chain: [{ id: "eq", name: "smart:EQ", bypass: true }] },
        { id: "mic3", name: "Choir mic", gain: -8, mute: false, level: -60, chain: [] },
        { id: "slides", name: "Slides sound", gain: -12, mute: false, level: -60, chain: [] },
      ],
      master: { id: "master", name: "Master", gain: 0, mute: false, level: -60, chain: [{ id: "lim", name: "Limiter", bypass: false }] },
    },
    cleanup: Object.fromEntries([["mic1", "voice"], ["mic2", "room"], ["mic3", "voice"], ["slides", "music"], ["master", "master"]].map(([id, kind]) => [id, { channel: id, source: kind === "master" ? "unknown" : kind, bypass: false, frozen: false, learn: "idle", features: Object.fromEntries(FEATURES_FOR(kind).map((f) => [f, { on: false, strength: 0.5, working: 0 }])), ...(kind === "master" ? { loudness: { preset: "broadcast", lufs: -23, truePeak: -1 } } : {}) }])),
    cameras: [
      mkCam("cam1", "Camera 1 (pulpit)", "ip", { zoom: CTL("Zoom", 1, 20, 4, null, 1, "x"), focus: CTL("Focus", 0, 100, 60, true), exposure: CTL("Exposure", 0, 100, 55, true), wb: CTL("White balance", 2800, 8000, 5200, true, 100, " K"), brightness: CTL("Brightness", 0, 100, 50), saturation: CTL("Saturation", 0, 100, 55), sharpness: CTL("Sharpness", 0, 100, 40) },
        { ptz: { pan: 0, tilt: 0, moving: null }, presets: [{ id: "p1", name: "Pulpit" }, { id: "p2", name: "Lectern" }], look: { luma: 0.56, warm: -0.12, sat: 0.62 }, ip: { address: "192.168.1.41", model: "PTZOptics 20X-SDI", firmware: "6.3.58", tls: { state: "pinned", fingerprint: "9F:3A:…:C1" }, credentialsSaved: true, dashboardUrl: "dashboard/cam1" } }),
      mkCam("cam2", "Camera 2 (wide)", "uvc", { zoom: CTL("Zoom", 100, 400, 100, null, 10, "%"), focus: CTL("Focus", 0, 100, 40, true), exposure: CTL("Exposure", 0, 100, 50, true), wb: CTL("White balance", 2800, 8000, 6100, true, 100, " K") }, { look: { luma: 0.46, warm: 0.1, sat: 0.5 } }),
      mkCam("cam3", "Camera 3 (choir)", "uvc", { brightness: CTL("Brightness", 0, 100, 48), contrast: CTL("Contrast", 0, 100, 52), saturation: CTL("Saturation", 0, 100, 44) }, { look: { luma: 0.5, warm: 0.02, sat: 0.4 } }),
    ],
    discovered: [{ id: "d1", name: "Lobby camera", address: "192.168.1.52", protocol: "onvif" }, { id: "d2", name: "NDI: Stage left", address: "STAGE-PC (Stage left)", protocol: "ndi" }],
    ipTest: null,
    match: { reference: "cam1", locked: false, corr: {} },
    director: { on: false, pace: 50, speaking: {}, holdMs: 0, holdTotal: 10000, lastShot: 0, lastReason: "Off", test: null },
    standby: { enabled: true, attention: "Studio", phrases: { standby: "cut the feed", resume: "we're back" }, pending: null, active: false, undoUntil: 0, confirmMs: 3000, undoMs: 5000 },
    recording: { on: false, startedAt: 0, isos: [] },
    backup: { on: false, bytes: 0, path: "Videos\\SnapEye Studio\\backup" },
    stream: { service: "youtube", keySet: false, live: false, startedAt: 0 },
    edit: { duration: 40000, events: [], rendered: false, version: 1, exported: null },
    captions: { enabled: false, burn: true, position: "bottom", size: "medium", sidecar: true, stream: false, hidden: false, delayMs: 6000, model: { present: true, name: "Vosk small English (offline)" }, hearing: "", hearingFinal: true, onAir: "", cues: [], fixes: {} },
    log: [],
    wizard: { done: !!opts.wizardDone, picked: [], layout: "single" },
    notices: [],
  };
  const sceneOf = (id) => s.scenes.find((x) => x.id === id);
  const note = (m) => { s.notices.push({ id: ++seq, text: m, at: now }); s.notices = s.notices.slice(-5); };
  const cutLog = (scene, origin, transition) => {
    if (s.recording.on) s.edit.events.push({ at: now - s.recording.startedAt, scene, origin, transition: transition || s.transition.kind });
  };
  const derive = () => {
    const ref = s.cameras.find((c) => c.id === s.match.reference); if (!ref) return;
    const eff = (c) => { const l = lookOf(c), k = s.match.corr[c.id]; return k ? { luma: l.luma + k.luma, warm: l.warm + k.warm, sat: l.sat + k.sat } : l; };
    const bins = (l) => Array.from({ length: 16 }, (_, i) => Math.round(100 * Math.exp(-(((i / 15) - Math.min(0.95, Math.max(0.05, l.luma))) ** 2) / 0.03)));
    for (const c of s.cameras) { const e = eff(c); c.shown = { ...e }; c.delta = c.id === ref.id ? 0 : dist(e, eff(ref)); c.matchState = c.id === ref.id ? "reference" : s.match.corr[c.id] ? (c.delta < 0.05 ? "matched" : "drifted") : "unmatched"; c.scope = { luma: bins(e), rgb: [Math.round((e.luma + e.warm / 2) * 100), Math.round(e.luma * 100), Math.round((e.luma - e.warm / 2) * 100)] }; }
  };
  const emit = () => { derive(); s.clock = now; for (const f of subs) f(); };
  const speakingAt = (t) => { const m = {}; for (const [src, a, b] of TALK) if (t >= a && t < b) m[src] = true; return m; };

  function airScene(id, origin, kind) {
    if (!sceneOf(id)) throw new Error(`no scene '${id}'`);
    if (id === s.program) return;
    const k = kind || s.transition.kind;
    s.transition.active = k === "cut" ? null : { from: s.program, to: id, started: now, ms: s.transition.ms };
    s.program = id; s.director.lastShot = now;
    cutLog(id, origin, k);
    s.log.push({ at: now, scene: id, origin });
  }
  function directorPick() {
    const d = s.director;
    const min = 8000 - (d.pace / 100) * 6000;                // calm 8 s ... lively 2 s
    if (now - d.lastShot < min) return;
    const who = MICS.filter((m) => d.speaking[m]);
    let want, why;
    if (who.length !== 1) { want = "wide"; why = who.length ? "several talking: wide shot" : "nobody talking: wide shot"; }
    else { want = { cam1: "pulpit", cam2: "wide", cam3: "choir" }[who[0]]; why = `${who[0]} is speaking`; }
    if (want !== s.program && !(s.program === "slides" || s.program === "standby")) {
      airScene(want, "auto", "cut"); d.lastReason = why;
    }
  }
  function replay() {
    // Run the director rules over the pretend past service at a fast clock; no real switching.
    const out = []; let cur = "wide", last = -1e9;
    const min = 8000 - (s.director.pace / 100) * 6000;
    for (let t = 0; t < 40000; t += 250) {
      if (t - last < min) continue;
      const who = MICS.filter((m) => speakingAt(t)[m]);
      const want = who.length === 1 ? { cam1: "pulpit", cam2: "wide", cam3: "choir" }[who[0]] : "wide";
      if (want !== cur) { cur = want; last = t; out.push({ at: t, scene: want }); }
    }
    return out;
  }
  const textAt = (t) => {
    for (const [id, a, b, text] of SPEECH) {
      if (t < a || t >= b + 1500) continue;
      const w = (s.captions.fixes[id] ?? text).split(" ");
      if (t >= b) return { id, text: s.captions.fixes[id] ?? text, final: true };
      return { id, text: w.slice(0, Math.max(1, Math.ceil((w.length * (t - a)) / (b - a)))).join(" "), final: false };
    }
    return null;
  };
  const cueList = () => SPEECH.filter(([, , b]) => b <= now).map(([id, a, b, text]) => ({ id, start: a, end: b, text: s.captions.fixes[id] ?? text, fixed: id in s.captions.fixes }));
  const lvl = (t, i) => -48 + 40 * Math.abs(Math.sin(t / 700 + i * 1.7)) * (speakingAt(t)[MICS[i]] ? 1 : 0.15);

  const api = {
    state: () => JSON.parse(JSON.stringify(s)),
    subscribe(f) { subs.add(f); return () => subs.delete(f); },
    tick(ms) {
      now += ms; const d = s.director;
      d.speaking = speakingAt(now);
      s.mixer.channels.forEach((c, i) => { c.level = c.mute ? -90 : Math.round((i < 3 ? lvl(now, i) : -40) + c.gain / 4); });
      s.mixer.master.level = s.mixer.master.mute ? -90 : Math.round(Math.max(...s.mixer.channels.map((c) => c.level)) + s.mixer.master.gain);
      if (s.transition.active && now - s.transition.active.started >= s.transition.active.ms) s.transition.active = null;
      if (d.holdMs > 0) d.holdMs = Math.max(0, d.holdMs - ms);
      else if (d.on && !s.standby.active) directorPick();
      const sb = s.standby;
      if (sb.pending && now >= sb.pending.until) {                       // the confirm window passed unanswered: it airs, with an undo
        const k = sb.pending.kind; sb.pending = null; doStandby(k);
      }
      if (sb.undoUntil && now >= sb.undoUntil) sb.undoUntil = 0;
      const c = s.captions;
      if (c.enabled) {
        const h = textAt(now), o = textAt(now - c.delayMs);
        c.hearing = h?.text ?? ""; c.hearingFinal = h?.final ?? true; c.onAir = o?.text ?? ""; c.onAirId = o?.id ?? null;
        c.cues = cueList();
      } else { c.hearing = ""; c.onAir = ""; c.onAirId = null; }
      for (const [cid, cl] of Object.entries(s.cleanup)) {
        const lv = cid === "master" ? s.mixer.master.level : (s.mixer.channels.find((c) => c.id === cid)?.level ?? -90);
        for (const f of Object.values(cl.features)) f.working = f.on && !cl.bypass && !cl.frozen && lv > -55 ? Math.round(Math.min(1, ((lv + 55) / 55) * (0.4 + f.strength * 0.6)) * 100) / 100 : 0;
      }
      if (s.recording.on) s.backup.bytes += ms * 400;
      if (s.recording.on && s.edit.duration < now - s.recording.startedAt) s.edit.duration = now - s.recording.startedAt;
      emit();
    },
    async setOption(id, v) { return api.press("opt:" + id, v); },
    async press(id, arg) {
      switch (id) {
        case "set_preview": if (!sceneOf(arg)) throw new Error(`no scene '${arg}'`); s.preview = arg; break;
        case "take": {
          const was = s.program; airScene(s.preview, "manual"); s.preview = was; s.director.holdMs = s.director.on ? s.director.holdTotal : 0; break;
        }
        case "cut": { const was = s.program; airScene(s.preview, "manual", "cut"); s.preview = was; s.director.holdMs = s.director.on ? s.director.holdTotal : 0; break; }
        case "set_transition": if (!TRANSITIONS.some(([k]) => k === arg)) throw new Error(`unknown transition '${arg}'`); s.transition.kind = arg; break;
        case "set_duration": s.transition.ms = Math.max(0, Math.min(5000, +arg || 0)); break;
        case "cue_go": case "cue_back": case "cue_goto": {
          const i = id === "cue_go" ? s.cueIndex + 1 : id === "cue_back" ? s.cueIndex - 1 : +arg;
          if (i < 0 || i >= s.cues.length) throw new Error(i < 0 ? "Already at the first cue" : "That was the last cue");
          s.cueIndex = i; const c = s.cues[i]; airScene(c.scene, "cue");
          if (c.title) s.titlesOn = [{ ...c.title }];
          s.preview = s.cues[i + 1]?.scene ?? s.preview; s.director.holdMs = 0; break;
        }
        case "cue_add": s.cues.push({ id: "c" + (++seq + 10), name: arg?.name || "New cue", scene: arg?.scene || s.program }); break;
        case "cue_remove": s.cues.splice(+arg, 1); if (s.cueIndex >= s.cues.length) s.cueIndex = s.cues.length - 1; break;
        case "cue_move": { const { from, to } = arg; if (to < 0 || to >= s.cues.length) break; const [c] = s.cues.splice(from, 1); s.cues.splice(to, 0, c); break; }
        case "cue_rename": s.cues[arg.index].name = String(arg.name).slice(0, 60); break;
        case "cue_scene": s.cues[arg.index].scene = arg.scene; break;
        case "layer_set": {
          const L = sceneOf(arg.scene)?.layers[arg.index]; if (!L) throw new Error("no such layer");
          if (arg.rect) { const r = arg.rect; L.rect = { x: clamp(r.x, -1, 2), y: clamp(r.y, -1, 2), w: clamp(r.w, 0.02, 3), h: clamp(r.h, 0.02, 3) }; }
          if (arg.opacity != null) L.opacity = clamp(arg.opacity, 0, 1);
          if (arg.visible != null) L.visible = !!arg.visible;
          if (arg.luma !== undefined) L.luma = arg.luma && { threshold: clamp(arg.luma.threshold, 0, 1), softness: clamp(arg.luma.softness, 0, 1), invert: !!arg.luma.invert };
          break;
        }
        case "chroma_on": { const L = layerOf(arg); L.chroma = L.chroma ? { ...L.chroma, on: arg.on ?? !L.chroma.on } : { ...CHROMA_GREEN }; break; }
        case "chroma_set": {
          const L = layerOf(arg); if (!L.chroma) throw new Error("Turn the key on first");
          const c = L.chroma, p = arg.patch || {};
          const num = (k, a, b) => { if (k in p) c[k] = clamp(p[k], a, b); };
          num("similarity", 0, 0.6); num("smoothness", 0, 0.6); num("despill", 0, 1); num("erode", 0, 6); num("feather", 0, 6); num("lightWrap", 0, 1); num("wrapRadius", 1, 6);
          if ("color" in p) { if (!Array.isArray(p.color) || p.color.length !== 3) throw new Error("Pick a screen colour"); c.color = p.color.map((v) => clamp(Math.round(v), 0, 255)); }
          for (const k of ["garbage", "holdout"]) if (k in p) { const r = p[k]; if (!Array.isArray(r) || r.length !== 4) throw new Error("A matte is four numbers"); c[k] = r.map((v) => (v < 0 ? -1 : clamp(v, 0, 1))); if (k === "garbage" && (c.garbage[2] <= c.garbage[0] || c.garbage[3] <= c.garbage[1])) c.garbage = [0, 0, 1, 1]; }
          break;
        }
        case "chroma_preset": { const L = layerOf(arg); const base = arg.preset === "blue" ? CHROMA_BLUE : CHROMA_GREEN; L.chroma = { ...base, keyer: L.chroma?.keyer ?? "builtin" }; break; }
        case "chroma_pick": {              // the eyedropper: the engine reads the pixel of the live picture
          const L = layerOf(arg); if (!L.chroma) throw new Error("Turn the key on first");
          const { x, y } = arg; if (x < 0 || x > 1 || y < 0 || y > 1) throw new Error("Click inside the picture");
          L.chroma.color = x < 0.35 || x > 0.65 ? [0, 177, 64] : [196, 150, 126];   // the pretend studio: green screen at the sides, a person in the middle
          break;
        }
        case "chroma_keyer": {
          const L = layerOf(arg); if (!L.chroma) throw new Error("Turn the key on first");
          const k = s.keyers[arg.keyer]; if (!k) throw new Error("Unknown keyer");
          if (!k.available) throw new Error(arg.keyer === "neural" ? "No background-removal model is installed yet" : "Choose the program of your own keyer first (it is never bundled)");
          L.chroma.keyer = arg.keyer; break;
        }
        case "chroma_external": { const cmd = String(arg ?? "").trim(); s.keyers.external = { available: !!cmd, command: cmd }; for (const sc of s.scenes) for (const l of sc.layers) if (l.chroma?.keyer === "external" && !cmd) l.chroma.keyer = "builtin"; break; }
        case "layer_add": sceneOf(arg.scene).layers.push(layer(arg.source, rect(0.6, 0.6, 0.35, 0.35))); break;
        case "layer_remove": sceneOf(arg.scene).layers.splice(arg.index, 1); break;
        case "layer_order": { const L = sceneOf(arg.scene).layers; const j = arg.index + arg.by; if (j >= 0 && j < L.length) [L[arg.index], L[j]] = [L[j], L[arg.index]]; break; }
        case "scene_add": s.scenes.push({ id: "s" + (++seq), name: arg?.name || "New scene", layers: [] }); break;
        case "title_show": s.titlesOn = [{ template: arg.template, values: { ...arg.values } }]; break;
        case "title_hide": s.titlesOn = []; break;
        case "mixer_gain": ch(arg.id).gain = clamp(arg.db, -60, 12); break;
        case "mixer_mute": ch(arg.id).mute = arg.mute ?? !ch(arg.id).mute; break;
        case "plugin_bypass": { const p = ch(arg.id).chain.find((x) => x.id === arg.plugin); if (!p) throw new Error("no such plugin"); p.bypass = arg.bypass ?? !p.bypass; break; }
        case "plugin_add": ch(arg.id).chain.push({ id: "p" + (++seq), name: arg.name, bypass: false }); break;
        case "plugin_remove": ch(arg.id).chain = ch(arg.id).chain.filter((x) => x.id !== arg.plugin); break;
        case "director_on": s.director.on = arg ?? !s.director.on; s.director.lastReason = s.director.on ? "Waiting for someone to speak" : "Off"; s.director.holdMs = 0; break;
        case "director_pace": s.director.pace = clamp(arg, 0, 100); break;
        case "director_override": airScene(arg, "manual", "cut"); s.director.holdMs = s.director.on ? s.director.holdTotal : 0; break;
        case "director_resume": s.director.holdMs = 0; break;
        case "director_test": { const cuts = replay(); s.director.test = { cuts, pace: s.director.pace, at: now }; break; }
        case "standby_heard": {                 // the recogniser reports a phrase and how sure it is
          const { phrase, confidence } = arg; const sb = s.standby; if (!sb.enabled) break;
          const kind = phrase === sb.phrases.standby ? "standby" : phrase === sb.phrases.resume ? "resume" : null;
          if (!kind || confidence < 0.8) { note(`Heard "${phrase}" but not sure enough (${Math.round(confidence * 100)}%): ignored`); break; }
          if ((kind === "standby") === sb.active) break;
          sb.pending = { kind, phrase, confidence, until: now + sb.confirmMs, total: sb.confirmMs }; break;
        }
        case "standby_confirm": if (s.standby.pending) { const k = s.standby.pending.kind; s.standby.pending = null; doStandby(k); } break;
        case "standby_cancel": s.standby.pending = null; break;
        case "standby_now": doStandby("standby"); break;
        case "standby_resume": doStandby("resume"); break;
        case "standby_undo": undoStandby(); break;
        case "standby_phrases": Object.assign(s.standby.phrases, arg.phrases || {}); if (arg.attention != null) s.standby.attention = arg.attention; if (arg.enabled != null) s.standby.enabled = arg.enabled; break;
        case "record": {
          if (s.recording.on) { s.recording.on = false; s.backup.on = false; s.edit.rendered = false; s.edit.version++; note("Recording saved: program, every camera, and the edit list"); }
          else { s.recording = { on: true, startedAt: now, isos: s.sources.filter((x) => x.kind !== "image").map((x) => x.id) }; s.backup.on = true; s.backup.bytes = 0; s.edit.events = [{ at: 0, scene: s.program, origin: "manual", transition: "cut" }]; s.edit.duration = 1000; }
          break;
        }
        case "stream_key": s.stream.keySet = !!arg; break;
        case "stream_service": s.stream.service = arg; break;
        case "stream": {
          if (s.stream.live) { s.stream.live = false; note("Stream ended. The local recording keeps going."); break; }
          if (!s.stream.keySet) throw new Error("Add your stream key first");
          if (!s.recording.on) { s.recording = { on: true, startedAt: now, isos: s.sources.filter((x) => x.kind !== "image").map((x) => x.id) }; s.backup.on = true; s.backup.bytes = 0; s.edit.events = [{ at: 0, scene: s.program, origin: "manual", transition: "cut" }]; note("Recording started as the local backup"); }
          s.stream.live = true; s.stream.startedAt = now; break;
        }
        case "edit_move_cut": {
          const ev = s.edit.events; const i = arg.index; if (i <= 0 || i >= ev.length) throw new Error("The first shot can't move");
          ev[i].at = clamp(arg.at, ev[i - 1].at + 500, (ev[i + 1]?.at ?? s.edit.duration) - 500); s.edit.rendered = false; break;
        }
        case "edit_set_shot": { s.edit.events[arg.index].scene = arg.scene; s.edit.events[arg.index].origin = "edited"; s.edit.rendered = false; break; }
        case "edit_add_cut": { const ev = s.edit.events; let i = ev.findIndex((e) => e.at > arg.at); if (i < 0) i = ev.length; ev.splice(i, 0, { at: arg.at, scene: arg.scene, origin: "edited", transition: "cut" }); s.edit.rendered = false; break; }
        case "edit_remove_cut": { if (arg <= 0) throw new Error("The first shot can't be removed"); s.edit.events.splice(arg, 1); s.edit.rendered = false; break; }
        case "edit_render": s.edit.rendered = true; note("Re-rendered from the original camera files"); break;
        case "edit_export": s.edit.exported = { format: arg, text: exportText(arg) }; break;
        case "captions_on": {
          if (arg && !s.captions.model.present) throw new Error("Download a speech model first: captions are made on this computer and need one");
          s.captions.enabled = arg ?? !s.captions.enabled; if (s.captions.enabled) s.captions.hidden = false; break;
        }
        case "caption_say": {
          const x = String(arg ?? "").trim(); if (!x) throw new Error("Type a line to caption"); if (!s.captions.enabled) throw new Error("Turn captions on first");
          SPEECH.push(["t" + ++seq, now, now + 2500, x]); break;
        }
        case "captions_burn": s.captions.burn = arg ?? !s.captions.burn; break;
        case "captions_hide": s.captions.hidden = arg ?? !s.captions.hidden; break;
        case "caption_position": if (!["bottom", "top"].includes(arg)) throw new Error("Captions go at the top or the bottom"); s.captions.position = arg; break;
        case "caption_size": if (!["small", "medium", "large"].includes(arg)) throw new Error("Pick small, medium or large"); s.captions.size = arg; break;
        case "captions_sidecar": s.captions.sidecar = arg ?? !s.captions.sidecar; break;
        case "captions_stream": s.captions.stream = arg ?? !s.captions.stream; break;
        case "captions_delay": s.captions.delayMs = clamp(arg, 0, 30000); break;
        case "captions_model": s.captions.model.present = !!arg; if (!arg) s.captions.enabled = false; break;
        case "caption_correct": { const l = SPEECH.find(([i]) => i === arg.id); if (!l) throw new Error("No such caption"); const x = String(arg.text).trim().slice(0, 120); if (!x) delete s.captions.fixes[arg.id]; else s.captions.fixes[arg.id] = x; if (s.captions.enabled) s.captions.cues = cueList(); break; }
        case "cleanup_feature": { const f = cl(arg).features[arg.feature]; if (!f) throw new Error("This feed doesn't have that clean-up"); f.on = arg.on ?? !f.on; if (f.on && cl(arg).learn === "idle") cl(arg).learn = "idle"; break; }
        case "cleanup_strength": { const f = cl(arg).features[arg.feature]; if (!f) throw new Error("This feed doesn't have that clean-up"); f.strength = clamp(arg.value, 0, 1); break; }
        case "cleanup_bypass": cl(arg).bypass = arg.on ?? !cl(arg).bypass; break;
        case "cleanup_freeze": { const c = cl(arg); if (c.learn !== "learned") throw new Error("Press Learn first: there is nothing to hold yet"); c.frozen = arg.on ?? !c.frozen; break; }
        case "cleanup_learn": { const c = cl(arg); if (!Object.values(c.features).some((f) => f.on)) throw new Error("Tick at least one clean-up first"); c.learn = "learned"; c.frozen = false; note("Learned from the last seconds of this feed"); break; }
        case "cleanup_loudness": { const c = cl(arg); if (!c.loudness) throw new Error("Loudness is set on the master"); const P = { broadcast: [-23, -1], web: [-16, -1], podcast: [-16, -1.5] }[arg.preset]; if (!P) throw new Error("Pick broadcast, web or podcast"); c.loudness = { preset: arg.preset, lufs: P[0], truePeak: P[1] }; break; }
        case "cam_set": {
          const c = camOf(arg), k = c.controls[arg.control]; if (!k) throw new Error(`${c.name} doesn't have that control`);
          if ("auto" in arg) { if (k.auto === null) throw new Error("This control has no automatic mode"); k.auto = !!arg.auto; }
          if ("value" in arg) { if (k.auto) throw new Error("Turn automatic off to set this by hand"); k.value = clamp(arg.value, k.min, k.max); }
          resolveMatch(); break;
        }
        case "cam_ptz": { const c = camOf(arg); if (!c.ptz) throw new Error(`${c.name} can't pan or tilt`); c.ptz.moving = arg.dir; c.ptz.pan = clamp(c.ptz.pan + ({ left: -5, right: 5 }[arg.dir] ?? 0), -170, 170); c.ptz.tilt = clamp(c.ptz.tilt + ({ up: 5, down: -5 }[arg.dir] ?? 0), -30, 90); if (arg.dir === "home") { c.ptz.pan = 0; c.ptz.tilt = 0; } break; }
        case "cam_ptz_stop": { const c = camOf(arg); if (c.ptz) c.ptz.moving = null; break; }
        case "cam_preset": { const c = camOf(arg); if (!c.ptz) throw new Error(`${c.name} has no presets`); if (arg.action === "save") { const name = String(arg.name || "").trim() || `Preset ${c.presets.length + 1}`; c.presets.push({ id: "pre" + ++seq, name, pan: c.ptz.pan, tilt: c.ptz.tilt, zoom: c.controls.zoom?.value }); } else if (arg.action === "delete") c.presets = c.presets.filter((p) => p.id !== arg.preset); else { const p = c.presets.find((x) => x.id === arg.preset); if (!p) throw new Error("No such preset"); if (p.pan != null) { c.ptz.pan = p.pan; c.ptz.tilt = p.tilt; if (c.controls.zoom && p.zoom != null) c.controls.zoom.value = p.zoom; } c.lastPreset = p.id; } break; }
        case "ip_discover": s.discovered = s.discovered.length ? s.discovered : [{ id: "d1", name: "Lobby camera", address: "192.168.1.52", protocol: "onvif" }]; note(`Found ${s.discovered.length} camera${s.discovered.length === 1 ? "" : "s"} on the network`); break;
        case "ip_test": {
          const a = String(arg.address || "").trim(); if (!a) throw new Error("Type the camera's address");
          if (!/^[\w.\-:]+$/.test(a)) { s.ipTest = { address: a, ok: false, error: "That doesn't look like an address" }; break; }
          s.ipTest = a === "192.168.1.99" ? { address: a, ok: false, error: "Nothing answered at that address (is the camera on and on this network?)" } : arg.password === "wrong" ? { address: a, ok: false, error: "The camera refused that user name or password" } : { address: a, ok: true, model: "Generic ONVIF camera", firmware: "1.2.3", latencyMs: 48, tls: a.startsWith("https") ? "untrusted" : "none" }; break;
        }
        case "ip_add": {
          const a = String(arg.address || "").trim(); if (!s.ipTest?.ok || s.ipTest.address !== a) throw new Error("Test the connection first");
          const id = "cam" + (s.cameras.length + 1);
          s.cameras.push(mkCam(id, String(arg.name || "").trim() || `IP camera ${a}`, "ip", { exposure: CTL("Exposure", 0, 100, 50, true), brightness: CTL("Brightness", 0, 100, 50) }, { ip: { address: a, model: s.ipTest.model, firmware: s.ipTest.firmware, tls: { state: s.ipTest.tls === "untrusted" ? "needs-trust" : "none" }, credentialsSaved: !!arg.password, dashboardUrl: "dashboard/" + id } }));
          s.discovered = s.discovered.filter((d) => d.address !== a); s.ipTest = null; break;
        }
        case "ip_remove": { camOf(arg); s.cameras = s.cameras.filter((c) => c.id !== arg.id); break; }
        case "ip_trust": { const c = camOf(arg); if (c.ip?.tls?.state !== "needs-trust") throw new Error("Nothing to trust"); c.ip.tls = { state: "pinned", fingerprint: "7C:11:…:0E" }; break; }
        case "cam_offline": camOf(arg).online = !!arg.online; camOf(arg).health = { latencyMs: arg.online ? 120 : null, fps: arg.online ? 30 : 0, level: arg.online ? "good" : "offline" }; break;
        case "match_reference": { camOf(arg); s.match.reference = arg.id; s.match.corr = {}; break; }
        case "match_run": { const ref = s.cameras.find((c) => c.id === s.match.reference); s.match.corr = {}; for (const c of s.cameras) if (c.id !== ref.id) { const a = lookOf(c), b = lookOf(ref); s.match.corr[c.id] = { luma: b.luma - a.luma, warm: b.warm - a.warm, sat: b.sat - a.sat }; } note("Matched the other cameras to " + ref.name); break; }
        case "match_lock": s.match.locked = arg ?? !s.match.locked; if (s.match.locked && !Object.keys(s.match.corr).length) { s.match.locked = false; throw new Error("Match first, then lock"); } break;
        case "match_clear": s.match.corr = {}; s.match.locked = false; break;
        case "wizard_pick": s.wizard.picked = arg; break;
        case "wizard_layout": s.wizard.layout = arg; break;
        case "wizard_done": s.wizard.done = true; break;
        case "dismiss_notice": s.notices = s.notices.filter((n) => n.id !== arg); break;
        default:
          if (id.startsWith("opt:")) { const k = id.slice(4); if (k === "transition_ms") s.transition.ms = clamp(arg, 0, 5000); else throw new Error(`no option '${k}'`); break; }
          throw new Error(`no control called '${id}'`);
      }
      emit();
    },
  };
  function camOf(a) { const c = s.cameras.find((x) => x.id === a.id); if (!c) throw new Error("No such camera"); return c; }
  function resolveMatch() { if (!s.match.locked) return; const ref = s.cameras.find((c) => c.id === s.match.reference); for (const c of s.cameras) if (c.id !== ref.id && s.match.corr[c.id]) { const a = lookOf(c), b = lookOf(ref); s.match.corr[c.id] = { luma: b.luma - a.luma, warm: b.warm - a.warm, sat: b.sat - a.sat }; } }
  function cl(a) { const c = s.cleanup[a.id]; if (!c) throw new Error(`no channel '${a.id}'`); return c; }
  function layerOf(a) { const L = sceneOf(a.scene)?.layers[a.index]; if (!L) throw new Error("no such layer"); return L; }
  function ch(id) { const c = id === "master" ? s.mixer.master : s.mixer.channels.find((x) => x.id === id); if (!c) throw new Error(`no channel '${id}'`); return c; }
  function doStandby(kind) {
    const sb = s.standby;
    if (kind === "standby") {
      if (sb.active) return; sb.beforeScene = s.program; sb.active = true; sb.undoUntil = now + sb.undoMs; sb.undoKind = "standby";
      s.beforeStandby = s.program; airScene("standby", "standby", "cut"); s.mixer.channels.forEach((c) => { if (c.id !== "slides") c.mute = true; });
      sb.muted = true;
    } else {
      if (!sb.active) return; sb.active = false; sb.undoUntil = now + sb.undoMs; sb.undoKind = "resume";
      airScene(s.beforeStandby || "wide", "standby", "cut"); s.mixer.channels.forEach((c) => (c.mute = false));
    }
  }
  function undoStandby() {
    const sb = s.standby; if (!sb.undoUntil) return; const k = sb.undoKind; sb.undoUntil = 0;
    if (k === "standby") { sb.active = false; airScene(s.beforeStandby, "manual", "cut"); s.mixer.channels.forEach((c) => (c.mute = false)); }
    else { sb.active = true; airScene("standby", "manual", "cut"); s.mixer.channels.forEach((c) => { if (c.id !== "slides") c.mute = true; }); }
  }
  function exportText(fmt) {
    const ev = s.edit.events;
    if (fmt === "edl") return ["TITLE: SnapEye Studio", "FCM: NON-DROP FRAME", ...ev.map((e, i) => `${String(i + 1).padStart(3, "0")}  ${e.scene.toUpperCase().slice(0, 8).padEnd(8)} V     C        ${tc(e.at)} ${tc(ev[i + 1]?.at ?? s.edit.duration)} ${tc(e.at)} ${tc(ev[i + 1]?.at ?? s.edit.duration)}`)].join("\n");
    return `<?xml version="1.0" encoding="UTF-8"?>\n<fcpxml version="1.10"><library><event name="SnapEye Studio"><project name="Service"><sequence><spine>\n${ev.map((e, i) => `  <clip name="${e.scene}" offset="${e.at}ms" duration="${(ev[i + 1]?.at ?? s.edit.duration) - e.at}ms"/>`).join("\n")}\n</spine></sequence></project></event></library></fcpxml>`;
  }
  const tc = (ms) => { const f = Math.floor((ms % 1000) / 33.3333), t = Math.floor(ms / 1000); return [Math.floor(t / 3600), Math.floor(t / 60) % 60, t % 60, f].map((n) => String(n).padStart(2, "0")).join(":"); };
  api.tick(0);
  api.colors = Object.fromEntries(SRC.map((x) => [x.id, x.color]));
  return api;
}
const clamp = (v, a, b) => Math.min(b, Math.max(a, +v));
