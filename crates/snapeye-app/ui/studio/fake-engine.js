import { normalise as normaliseChord } from "./keys.js";
// A deterministic stand-in for the Studio engine, speaking the state/press/setOption shape of
// design/STUDIO-PROTOCOL.md. The UI is built and tested against this; the real engine replaces it
// behind the same four calls (state, press, setOption, subscribe). Time only moves when tick() is
// called, so every test is repeatable.

const SRC = [
  { id: "cam1", name: "Camera 1 (close-up)", kind: "camera", color: "#3b6fd6" },
  { id: "cam2", name: "Camera 2 (wide)", kind: "camera", color: "#2b9a8a" },
  { id: "cam3", name: "Camera 3 (side)", kind: "camera", color: "#8a4fd6" },
  { id: "slides", name: "Slides (capture card)", kind: "screen", color: "#d65a8a" },
  { id: "bed", name: "Standby card", kind: "image", color: "#4a5568" },
];
const MICS = ["cam1", "cam2", "cam3"];
// Who speaks when in the pretend service (ms): [source, from, to]
const TALK = [["cam1", 0, 6000], ["cam2", 6000, 9000], ["cam1", 9000, 12000], ["cam2", 12000, 14000], ["cam1", 14000, 24000], ["cam3", 24000, 27000], ["cam1", 27000, 29000], ["cam3", 29000, 31000], ["cam1", 31000, 40000]];
// What the pretend speaker says, and when (ms): [id, from, to, text]
const SPEECH = [["l1", 0, 5500, "Good morning everyone and welcome"], ["l2", 6000, 8500, "Thanks for joining us today"], ["l3", 9500, 11500, "Please open your notes"], ["l4", 14500, 22000, "Let us read together from the book of readings"], ["l5", 24500, 26500, "The band will now play for us"], ["l6", 31500, 38000, "Thank you all for coming this morning"]];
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
// What the tracker "hears" and when (ms), for the pretend service: [at, confidence, why, how]
const AUTO_SCRIPT = [[3000, 0.86, "Heard “how I wonder what you are” at the end of the verse", "lyrics"], [7000, 0.52, "Heard something close to “Up above the world” but the band is loud", "lyrics"], [11000, 0.9, "Heard “Up above the world so high”", "lyrics"], [16000, 0.93, "Heard “turn to Reading 23”", "scripture"], [21000, 0.8, "Spoken words match the key point “Hope is not wishing”", "points"]];
const VERSES = { "chapter 3:16": ["A single line of reference text for the sample."], "reading 23:1": ["The first line of the reading.", "The second line."], "reading 23": ["The first line of the reading.", "The second line of the reading, a little longer.", "The last line."] };
const R = (x, y, w, h) => ({ x, y, w, h });
const ST = () => ({ border: null, corner_radius: 0, shadow: false, label: false, highlight_speaking: false, mirror: false, crop: [0, 0, 0, 0], zoom: 1 });
const tile = (slot, rect, z = 0) => ({ slot, rect, z, style: ST() });
const grid = (n) => { const c = Math.ceil(Math.sqrt(n)), r = Math.ceil(n / c); return Array.from({ length: n }, (_, i) => tile(`cam${i + 1}`, R((i % c) / c + 0.01, Math.floor(i / c) / r + 0.01, 1 / c - 0.02, 1 / r - 0.02))); };
// A few presets in the shape the real engine sends (the real table is studio_io::presets).
const PL = (en, de) => ({ en, de, es: en, fr: en, it: en, ja: en, ko: en, "pt-BR": en, "zh-Hans": en });
const PRESET_SRC = [{ url: "https://example.org/docs", read: "2026-12-06", how: "page" }];
const STREAM_PRESETS = [
  { id: "twitch", name: "Twitch", kind: "rtmp", url: "rtmp://ingest.example.test/app", regions: [], where_to_find: PL("Copy the stream key from your dashboard.", "Streamschlüssel aus dem Dashboard kopieren."), width: 1280, height: 720, fps: 30, video_kbps: 3000, audio_kbps: 128, keyframe_secs: 2, sources: PRESET_SRC },
  { id: "youtube", name: "YouTube Live", kind: "rtmp", url: "", regions: [], where_to_find: PL("Copy the server address and the stream key.", "Server-Adresse und Streamschlüssel kopieren."), width: 1920, height: 1080, fps: 30, video_kbps: 6000, audio_kbps: 128, keyframe_secs: 2, sources: PRESET_SRC },
  { id: "mux", name: "Mux", kind: "rtmp", url: "rtmps://global.example.test/app", regions: [{ id: "global", name: PL("Automatic", "Automatisch"), url: "rtmps://global.example.test/app" }, { id: "us-west", name: PL("US West", "USA West"), url: "rtmps://us-west.example.test/app" }], where_to_find: PL("Copy the stream key.", "Streamschlüssel kopieren."), width: 1920, height: 1080, fps: 30, video_kbps: 5000, audio_kbps: 128, keyframe_secs: 2, sources: PRESET_SRC },
  { id: "rtmp", name: "Custom RTMP or RTMPS", kind: "rtmp", url: "", regions: [], where_to_find: PL("The address and key your service gives you.", "Adresse und Schlüssel."), width: 1280, height: 720, fps: 30, video_kbps: 3000, audio_kbps: 128, keyframe_secs: 2, sources: [] },
  { id: "srt", name: "Custom SRT", kind: "srt", url: "", regions: [], where_to_find: PL("The receiver's address.", "Adresse des Empfängers."), width: 1920, height: 1080, fps: 30, video_kbps: 6000, audio_kbps: 128, keyframe_secs: 2, sources: [] },
];
export const presetLayouts = () => [
  { id: "full-content", name: "Full screen content", tiles: [tile("content", R(0, 0, 1, 1))] },
  { id: "full-cam1", name: "Full screen camera", tiles: [tile("cam1", R(0, 0, 1, 1))] },
  { id: "side-by-side", name: "Side by side", tiles: [tile("content", R(0.01, 0.15, 0.48, 0.7)), tile("cam1", R(0.51, 0.15, 0.48, 0.7))] },
  ...[["br", 0.72, 0.72], ["bl", 0.03, 0.72], ["tr", 0.72, 0.03], ["tl", 0.03, 0.03]].map(([k, x, y]) => ({ id: "pip-" + k, name: `Picture in picture (${{ br: "bottom right", bl: "bottom left", tr: "top right", tl: "top left" }[k]})`, tiles: [tile("content", R(0, 0, 1, 1)), tile("cam1", R(x, y, 0.25, 0.25), 1)] })),
  { id: "speaker-strip-3", name: "Speaker and strip (3)", tiles: [tile("cam1", R(0.01, 0.01, 0.98, 0.72)), tile("cam2", R(0.01, 0.76, 0.32, 0.22)), tile("cam3", R(0.34, 0.76, 0.32, 0.22)), tile("cam4", R(0.67, 0.76, 0.32, 0.22))] },
  { id: "gallery-4", name: "Gallery (4)", tiles: grid(4) }, { id: "gallery-9", name: "Gallery (9)", tiles: grid(9) },
  { id: "content-sidebar-2", name: "Content and sidebar (2)", tiles: [tile("content", R(0.01, 0.01, 0.74, 0.98)), tile("cam1", R(0.76, 0.01, 0.23, 0.48)), tile("cam2", R(0.76, 0.51, 0.23, 0.48))] },
];
export const TRANSITIONS = [["cut", "Cut"], ["fade", "Fade"], ["dip", "Dip to black"], ["slide", "Slide"], ["wipe", "Wipe"], ["stinger", "Stinger"]];

const FAKE_QR = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8" shape-rendering="crispEdges"><rect width="8" height="8" fill="#fff"/><path d="M1 1h2v2H1zM5 1h2v2H5zM1 5h2v2H1zM4 4h1v1H4zM6 6h1v1H6z" fill="#000"/></svg>';

// What the engine adds to each source_orient item: the scenes that show the source, whether it is on
// air or next, and whether Effects may frame it (a picture source, and not a scene's leftover placeholder).
const FRAMEABLE = ["camera", "phone", "ndi", "screen", "window", "image", "media"];
function orientItems(o) {
  const shows = (sc, id) => !!sc && sc.layers.some((l) => l.source === id && l.visible !== false);
  const sceneOf = (id) => o.scenes.find((x) => x.id === id);
  return o.pictures.map((p) => {
    const scenes = o.scenes.filter((sc) => !sc.hidden && shows(sc, p.id)).map((sc) => ({ id: sc.id, name: sc.name }));
    return { ...p, scenes, onAir: shows(sceneOf(o.program), p.id), next: shows(sceneOf(o.preview), p.id), adjustable: FRAMEABLE.includes(p.kind) && !(scenes.length === 0 && o.scenes.some((x) => x.id === p.id)) };
  });
}
/** A source's own picture for the fake engine (`thumbnail source:<id>`): its colour with a lopsided
 *  card on it (a sun at the top left, a big F), so a turn or a mirror is plain to see. */
export function sourcePicture(id) {
  const src = SRC.find((x) => x.id === id); if (!src) return null;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 90"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${src.color}"/><stop offset="1" stop-color="#10131c"/></linearGradient></defs><rect width="160" height="90" fill="url(#g)"/><circle cx="26" cy="20" r="9" fill="#fff" fill-opacity=".85"/><path d="M0 74 Q30 58 62 70 T120 66 T160 62 V90 H0z" fill="#0b0e16" fill-opacity=".75"/><path d="M92 20h36v9H102v11h22v8H102v22H92z" fill="#fff"/></svg>`;
  return "data:image/svg+xml," + encodeURIComponent(svg);
}

export function createFakeEngine(opts = {}) {
  let now = 0, seq = 0;
  const subs = new Set();
  const s = {
    clock: 0,
    sources: SRC.map(({ id, name, kind }) => ({ id, name, kind })),
    scenes: [
      { id: "wide", name: "Wide", layers: [layer("cam2", rect(0, 0, 1, 1))] },
      { id: "closeup", name: "Close-up", layers: [layer("cam1", rect(0, 0, 1, 1))] },
      { id: "side", name: "Side shot", layers: [layer("cam3", rect(0, 0, 1, 1))] },
      { id: "slides", name: "Slides over camera", layers: [layer("cam2", rect(0, 0, 1, 1)), layer("slides", rect(0, 0, 1, 1), { luma: { threshold: 0.12, softness: 0.05, invert: false } })] },
      { id: "standby", name: "Please stand by", layers: [layer("bed", rect(0, 0, 1, 1))] },
    ],
    keyers: { builtin: { available: true }, neural: { available: false, why: "No background-removal model is installed" }, external: { available: false, command: "" } },
    program: "wide", preview: "closeup", beforeStandby: null,
    transition: { kind: "fade", ms: 500, active: null },
    pause: { paused: false, scene: null, recording: null, recording_paused: false },
    pauseCard: { message: "We'll be right back", logo: null, countdown_to_us: null },
    cues: [
      { id: "c1", name: "Welcome", actions: [{ type: "scene", scene: "wide" }, { type: "note", text: "Fade up on the wide shot" }] },
      { id: "c2", name: "Interview", actions: [{ type: "scene", scene: "closeup" }, { type: "title", template: "lower", values: { name: "Sam Rivera", role: "Guest" } }] },
      { id: "c3", name: "Slides", actions: [{ type: "scene", scene: "slides" }] },
      { id: "c4", name: "Side shot", actions: [{ type: "scene", scene: "side" }] },
      { id: "c5", name: "Questions", actions: [{ type: "scene", scene: "closeup" }] },
    ],
    cueIndex: -1, cueNext: 0,
    rundown: { canArm: !opts.oldRundown, canAddMany: !opts.oldRundown, canUndo: false, canRedo: false, nextInS: null },
    titleTemplates: [
      { id: "lower", name: "Lower third", fields: [{ id: "name", label: "Name", default: "Name" }, { id: "role", label: "Role", default: "Role" }] },
      { id: "banner", name: "Banner", fields: [{ id: "text", label: "Text", default: "Welcome" }] },
    ],
    titlesOn: [],
    mixer: {
      channels: [
        { id: "mic1", name: "Host mic", gain: -6, mute: false, level: -60, chain: [{ id: "eq", name: "smart:EQ", bypass: false }, { id: "comp", name: "smart:comp", bypass: false }] },
        { id: "mic2", name: "Room mic", gain: -9, mute: false, level: -60, chain: [{ id: "eq", name: "smart:EQ", bypass: true }] },
        { id: "mic3", name: "Side mic", gain: -8, mute: false, level: -60, chain: [] },
        { id: "slides", name: "Slides sound", gain: -12, mute: false, level: -60, chain: [] },
      ],
      master: { id: "master", name: "Master", gain: 0, mute: false, level: -60, chain: [{ id: "lim", name: "Limiter", bypass: false }] },
    },
    cleanup: Object.fromEntries([["mic1", "voice"], ["mic2", "room"], ["mic3", "voice"], ["slides", "music"], ["master", "master"]].map(([id, kind]) => [id, { channel: id, source: kind === "master" ? "unknown" : kind, bypass: false, frozen: false, learn: "idle", features: Object.fromEntries(FEATURES_FOR(kind).map((f) => [f, { on: false, strength: 0.5, working: 0 }])), ...(kind === "master" ? { loudness: { preset: "broadcast", lufs: -23, truePeak: -1 } } : {}) }])),
    cameras: [
      mkCam("cam1", "Camera 1 (close-up)", "ip", { zoom: CTL("Zoom", 1, 20, 4, null, 1, "x"), focus: CTL("Focus", 0, 100, 60, true), exposure: CTL("Exposure", 0, 100, 55, true), wb: CTL("White balance", 2800, 8000, 5200, true, 100, " K"), brightness: CTL("Brightness", 0, 100, 50), saturation: CTL("Saturation", 0, 100, 55), sharpness: CTL("Sharpness", 0, 100, 40) },
        { ptz: { pan: 0, tilt: 0, moving: null }, presets: [{ id: "p1", name: "Close-up" }, { id: "p2", name: "Desk" }], look: { luma: 0.56, warm: -0.12, sat: 0.62 }, ip: { address: "192.168.1.41", model: "PTZ camera 20X", firmware: "6.3.58", tls: { state: "pinned", fingerprint: "9F:3A:…:C1" }, credentialsSaved: true, dashboardUrl: "dashboard/cam1" } }),
      mkCam("cam2", "Camera 2 (wide)", "uvc", { zoom: CTL("Zoom", 100, 400, 100, null, 10, "%"), focus: CTL("Focus", 0, 100, 40, true), exposure: CTL("Exposure", 0, 100, 50, true), wb: CTL("White balance", 2800, 8000, 6100, true, 100, " K") }, { look: { luma: 0.46, warm: 0.1, sat: 0.5 } }),
      mkCam("cam3", "Camera 3 (side)", "uvc", { brightness: CTL("Brightness", 0, 100, 48), contrast: CTL("Contrast", 0, 100, 52), saturation: CTL("Saturation", 0, 100, 44) }, { look: { luma: 0.5, warm: 0.02, sat: 0.4 } }),
    ],
    discovered: [{ id: "d1", name: "Lobby camera", address: "192.168.1.52", protocol: "onvif" }, { id: "d2", name: "NDI: Stage left", address: "STAGE-PC (Stage left)", protocol: "ndi" }],
    ipTest: null,
    match: { reference: "cam1", locked: false, corr: {} },
    presentation: (() => {
      const sl = (arr, notes = "") => arr.map((text, i) => ({ id: "sl" + (++seq), text, notes: i === 0 ? notes : "" }));
      return {
        available: true, enabled: false,
        playlist: [
          { id: "i1", kind: "announce", name: "Welcome and announcements", slides: sl(["Welcome to the show", "Coffee after the show in the hall", "Youth night: Friday at 7"], "Greet visitors") },
          { id: "i2", kind: "song", name: "Twinkle Twinkle", songId: "song1", slides: sl(["Twinkle, twinkle, little star\nHow I wonder what you are", "Up above the world so high\nLike a diamond in the sky", "'Twas grace that taught my heart to fear\nAnd grace my fears relieved"]) },
          { id: "i3", kind: "scripture", name: "Reading 23 (sample)", slides: sl(VERSES["reading 23"]) },
          { id: "i4", kind: "deck", name: "Talk: Hope (hope.pptx)", slides: sl(["Hope", "Hope is not wishing", "Hope has a name"], "Pause here") },
        ],
        live: { item: null, slide: null, cleared: { text: false, media: false, props: false }, black: false },
        looks: [{ id: "l1", name: "Weekly show", font: "serif", bg: "#1d2a4a", color: "#ffffff" }, { id: "l2", name: "Evening", font: "sans", bg: "#2a1d3a", color: "#f1ecff" }], look: "l1",
        songs: [{ id: "song1", title: "Twinkle Twinkle", author: "Traditional", ccli: "22025", sections: [{ id: "v1", name: "Verse 1", text: "Twinkle, twinkle, little star\nHow I wonder what you are" }, { id: "v2", name: "Verse 2", text: "Up above the world so high\nLike a diamond in the sky" }, { id: "c", name: "Chorus", text: "Twinkle, twinkle, little star" }], arrangement: ["v1", "v2"] }],
        resources: [{ id: "res1", kind: "bible", name: "my-reference.xml" }],
        translations: [{ id: "web", name: "my-reference.xml (your file)" }],
        outputs: [
          { id: "o1", name: "Main screen (display 2)", kind: "display", on: false, content: "slides", identify: false },
          { id: "o2", name: "Presenter screen (display 3)", kind: "display", on: false, content: "stage", role: "leader", identify: false },
          { id: "o3", name: "Lobby TV (any browser)", kind: "browser", on: true, content: "slides", address: "http://192.168.1.20:8787/p/ab12" },
          { id: "o4", name: "NDI: SnapEye Slides", kind: "ndi", on: false, content: "key", role: "leader" },
          { id: "o5", name: "Chromecast: Nursery", kind: "cast", on: false, content: "slides" },
        ],
        autopilot: { armed: false, status: "disarmed", position: null, undo: null, holdMs: 0, holdTotal: 10000, sensitivity: { lyrics: 0.4, scripture: 0.5, points: 0.4 }, test: null, lastAt: 0, armedAt: 0, nextIdx: 0, notice: "" },
        roles: [
          { id: "leader", name: "Host", lead: { slides: 1, lines: 2 }, elements: [{ id: "r1", kind: "current", rect: [0.03, 0.05, 0.6, 0.4] }, { id: "r2", kind: "next", rect: [0.03, 0.5, 0.6, 0.3] }, { id: "r3", kind: "clock", rect: [0.68, 0.05, 0.28, 0.25] }] },
          { id: "presenter", name: "Presenter", lead: { slides: 1, lines: 0 }, elements: [{ id: "r4", kind: "current", rect: [0.03, 0.05, 0.45, 0.4] }, { id: "r5", kind: "notes", rect: [0.5, 0.05, 0.47, 0.55] }, { id: "r6", kind: "next", rect: [0.03, 0.5, 0.45, 0.3] }, { id: "r7", kind: "timer", rect: [0.5, 0.65, 0.3, 0.3] }] },
          { id: "band", name: "Performers", lead: { slides: 2, lines: 2 }, elements: [{ id: "r8", kind: "current", rect: [0.03, 0.05, 0.5, 0.4] }, { id: "r9", kind: "next", rect: [0.55, 0.05, 0.4, 0.4] }] },
          { id: "tech", name: "Tech", lead: { slides: 1, lines: 0 }, elements: [{ id: "r10", kind: "current", rect: [0.03, 0.05, 0.4, 0.4] }, { id: "r11", kind: "next", rect: [0.5, 0.05, 0.4, 0.4] }, { id: "r12", kind: "clock", rect: [0.03, 0.55, 0.25, 0.3] }] },
        ],
        stage: { elements: [{ id: "e1", kind: "current", rect: [0.03, 0.05, 0.6, 0.55] }, { id: "e2", kind: "next", rect: [0.65, 0.05, 0.32, 0.3] }, { id: "e3", kind: "notes", rect: [0.65, 0.4, 0.32, 0.3] }, { id: "e4", kind: "clock", rect: [0.03, 0.65, 0.25, 0.3] }, { id: "e5", kind: "timer", rect: [0.3, 0.65, 0.25, 0.3] }] },
        program: { on: false, mode: "lower" },
        triggers: [{ id: "t1", label: "Welcome", item: "i1", slide: 0 }, { id: "t2", label: "First song", item: "i2", slide: 0 }, { id: "t3", label: "Talk title", item: "i4", slide: 0 }],
        usage: [], countdown: null,
      };
    })(),
    layouts: presetLayouts().map((l) => ({ ...l, custom: false })),
    layout: { active: null, scene: "wide", progress: null, ms: 500, easing: "ease_in_out", changedAt: 0 },
    sceneLayouts: { wide: { layout: null, slots: { content: "slides", cam1: "cam1", cam2: "cam2", cam3: "cam3", cam4: "cam2" } } },
    autoLayout: { armed: false, overridden: false, lastAt: 0 },
    vcam: { available: true, os: "windows", enabled: false, state: "off", source: "program", layout: "pip-br", format: "1280x720@30", formats: [["1280x720@30", "720p, 30 fps (default)"], ["1920x1080@30", "1080p, 30 fps"], ["1920x1080@60", "1080p, 60 fps (largest)"], ["640x360@30", "360p, 30 fps"]], mirror: false, flip: false, capabilityText: "This computer can offer SnapEye as a camera in other programs.", approval: false, mic: { mode: "cable", on: false, cable: { found: false, name: null }, guidance: "Install a virtual audio cable, send SnapEye's program sound to it, and choose its output as the microphone in your meeting app." } },
    director: { on: false, pace: 50, speaking: {}, holdMs: 0, holdTotal: 10000, lastShot: 0, lastReason: "Off", test: null },
    standby: { enabled: true, attention: "Studio", phrases: { standby: "cut the feed", resume: "we're back" }, pending: null, active: false, undoUntil: 0, confirmMs: 3000, undoMs: 5000 },
    recording: { on: false, startedAt: 0, isos: [] },
    backup: { on: false, bytes: 0, path: "Videos\\SnapEye Studio\\backup" },
    stream: { service: "youtube", keySet: false, live: false, startedAt: 0 },
    edit: { duration: 40000, events: [], titles: [], removed: [], canUndo: false, canRedo: false, canTrim: true, canSetShot: true, canRender: true, rendered: false, version: 1, exported: null },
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
  // The rundown. A step is {id, name, actions, timerUs}; the short fields (scene, media, bug, layout,
  // title) are read from its actions for the page. `run` is the place in the show, kept by step id.
  const run = { cur: null, armed: null, firedAt: 0, undo: [], redo: [] };
  const cueIx = (id) => (id == null ? -1 : s.cues.findIndex((c) => c.id === id));
  const cueNextIx = () => { const a = cueIx(run.armed); if (a >= 0) return a; const i = cueIx(run.cur) + 1; return i < s.cues.length ? i : -1; };
  const cueSync = () => {
    for (const c of s.cues) {
      const f = (ty) => c.actions.find((a) => a.type === ty), m = f("media"), b = f("bug"), ti = f("title");
      c.actions = c.actions.filter((a) => a.type !== "scene" || sceneOf(a.scene));   // a deleted scene leaves the steps that used it
      c.timerUs ??= null; c.scene = f("scene")?.scene ?? ""; c.layout = f("layout")?.layout ?? null;
      c.media = m && ["play", "pause", "stop", "restart"].includes(m.command?.type) ? { op: m.command.type, clip: m.clip } : null;
      c.bug = b ? { mark: b.mark ?? null, on: !!b.on } : null; c.title = ti ? { template: ti.template, values: ti.values ?? {} } : null;
    }
    if (cueIx(run.armed) < 0) run.armed = null;
    s.cueIndex = cueIx(run.cur); s.cueNext = cueNextIx();
    const cur = s.cues[s.cueIndex], due = cur?.timerUs && s.cueNext >= 0 ? run.firedAt + cur.timerUs / 1000 - now : null;
    Object.assign(s.rundown, { canUndo: run.undo.length > 0, canRedo: run.redo.length > 0, nextInS: due == null ? null : Math.max(0, Math.ceil(due / 1000)) });
  };
  const cueRun = (i) => {
    const c = s.cues[i]; run.cur = c.id; run.armed = null; run.firedAt = now;
    for (const a of c.actions) {
      if (a.type === "scene") airScene(a.scene, "cue");
      else if (a.type === "title") s.titlesOn = [{ template: a.template, values: { ...a.values } }];
      else if (a.type === "hide_title") s.titlesOn = [];
      else if (a.type === "layout") { s.layout.active = a.layout; s.layout.changedAt = now; }
      else if (a.type === "overlay") { const o = [...s.overlays.items, ...(s.designer?.designs ?? [])].find((x) => x.id === a.overlay); if (o) o.on = !!a.on; }
      else if (a.type === "media" && s.media) { const mc = clipById(a.clip), op = a.command?.type; if (op === "play") mediaPlay(mc, false); else if (op === "restart") mediaPlay(mc, true); else if (op === "pause") { if (mc.state === "playing") mc.state = "paused"; } else if (op === "stop") { mc.state = "idle"; mc.positionMs = 0; } }
      else if (a.type === "bug" && s.bug) for (const m of s.bug.marks) if (!a.mark || m.id === a.mark) m.enabled = !!a.on;
    }
    s.director.holdMs = 0;
  };
  // An edit of the steps: undo takes back the steps, never the place in the show (kept by id; a removed
  // "now" step hands the place to the one before it).
  const cueEdit = (f) => {
    const before = JSON.stringify(s.cues.map(({ id, name, actions, timerUs }) => ({ id, name, actions, timerUs }))), at = cueIx(run.cur), was = run.cur;
    f();
    run.undo.push(before); if (run.undo.length > 50) run.undo.shift(); run.redo.length = 0;
    if (was != null && cueIx(was) < 0) run.cur = s.cues[at - 1]?.id ?? null;
  };
  const cueRestore = (from, to) => {
    const j = from.pop(); if (!j) throw new Error(from === run.undo ? "nothing to undo" : "nothing to redo");
    to.push(JSON.stringify(s.cues.map(({ id, name, actions, timerUs }) => ({ id, name, actions, timerUs }))));
    const at = cueIx(run.cur), was = run.cur; s.cues = JSON.parse(j);
    if (was != null && cueIx(was) < 0) run.cur = s.cues[at - 1]?.id ?? null;
  };
  const cueNew = (a) => { const name = String(a?.name ?? "").trim().slice(0, 60); if (!name) throw new Error("a step needs a name"); return { id: "c" + (++seq + 10), name, actions: structuredClone(a.actions ?? []), timerUs: a.timerUs ?? null }; };
  const cueAct = (index, type, put) => { const c = s.cues[index]; if (!c) throw new Error("no such step"); cueEdit(() => { c.actions = c.actions.filter((a) => a.type !== type); if (put) c.actions.push(put); }); };
  const emit = () => { derive(); cueSync(); s.clock = now; for (const f of subs) f(); };
  const speakingAt = (t) => { const m = {}; for (const [src, a, b] of TALK) if (t >= a && t < b) m[src] = true; return m; };

  const clipOfScene = (id) => s.media?.clips.find((c) => c.sceneId === id);
  const clipById = (id) => { const c = s.media?.clips.find((x) => x.id === id); if (!c) throw new Error("No such clip"); return c; };
  function mediaPlay(c, fromStart) { if (fromStart || c.state === "ended") c.positionMs = 0; c.state = "playing"; c.error = ""; }
  function airScene(id, origin, kind) {
    if (!sceneOf(id)) throw new Error(`no scene '${id}'`);
    if (id === s.program) return;
    const k = kind || s.transition.kind;
    s.transition.active = k === "cut" ? null : { from: s.program, to: id, started: now, ms: s.transition.ms };
    const before = s.program;
    s.program = id; s.director.lastShot = now;
    if (s.media) { const pc = clipOfScene(id); if (pc) pc.prevScene = before; }
    if (s.media) { const c = clipOfScene(id); if (c && c.playOnTake) mediaPlay(c, true); }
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
    else { want = { cam1: "closeup", cam2: "wide", cam3: "side" }[who[0]]; why = `${who[0]} is speaking`; }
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
      const want = who.length === 1 ? { cam1: "closeup", cam2: "wide", cam3: "side" }[who[0]] : "wide";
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

  const keyDefaults = () => [["Space", "take"], ["Enter", "go"], ["Backspace", "back"], ["Escape", "hide_titles"], ["Ctrl+R", "record"], ...s.scenes.slice(0, 9).map((x, i) => [String(i + 1), "preview:" + x.id])].map(([chord, press]) => ({ chord, press }));
  const keyOffered = () => ["take", "cut", "go", "back", "hide_titles", "record", "auto", "standby", ...(s.bug ? ["bug_enable"] : []), ...s.scenes.map((x) => "preview:" + x.id), ...(s.media?.clips ?? []).map((c) => "media_toggle:" + c.id)];
  s.keys = opts.keys ? { bindings: keyDefaults(), offered: keyOffered(), unknown: [] } : null;
  const KEYACT = { take: "take", cut: "cut", go: "cue_go", back: "cue_back", hide_titles: "title_hide", record: "record", auto: "director_on", standby: "standby_now" };
  s.streamOut = opts.stream ? { live: false, destinations: [], backup: { on: true, dir: "Documents\\SnapEye\\Backups" }, ndi: { available: !opts.noNdiPlatform, on: false, name: "SnapEye Studio", note: "" }, keyStorage: opts.sessionKeys ? "session" : "system", presets: STREAM_PRESETS, pasteAddress: { en: "This service gives you its server address too: paste it with the key.", de: "Dieser Dienst nennt auch die Server-Adresse: Mit dem Schlüssel einfügen." }, notice: "" } : null;
  s.bug = opts.bug ? { marks: [], safeArea: "off", live: false } : null;
  if (s.keys) s.keys.offered = keyOffered();
  s.media = opts.media ? { clips: [] } : null;
  s.phone = opts.phone ? { state: "idle", offerCode: "", error: "", canDecode: true, pictureAgeMs: null } : null;
  let recStartAt = 0;
  const startRecording = () => { s.recording = { on: true, phase: "recording", startedAt: now, isos: s.sources.filter((x) => x.kind !== "image").map((x) => x.id) }; s.backup.on = true; s.backup.bytes = 0; s.edit.titles = []; s.edit.events = [{ at: 0, scene: s.program, origin: "manual", transition: "cut" }]; s.edit.duration = 1000; };
  let followSlides = [];
  const editUndo = [], editRedo = [];
  const editSnap = () => JSON.stringify({ e: s.edit.events, t: s.edit.titles, d: s.edit.duration, r: s.edit.removed });
  const editRestore = (j) => { const o = JSON.parse(j); s.edit.events = o.e; s.edit.titles = o.t; s.edit.duration = o.d; s.edit.removed = o.r ?? []; s.edit.rendered = false; };
  const editPush = () => { editUndo.push(editSnap()); editRedo.length = 0; };
  const editSync = () => { s.edit.canUndo = editUndo.length > 0; s.edit.canRedo = editRedo.length > 0; };
  if (opts.noRundown) s.cues = [];   // a project with no rundown yet
  if (opts.inputs) { s.cues.at(-1).actions = [];   // a step that leaves the scene alone
    Object.assign(s.mixer, { editable: true, plugins: [], devices: [{ id: "usb", name: "USB interface", channels: 4, default: true, present: true }, { id: "built", name: "Built-in microphone", channels: 1, present: true }] }); s.mixer.channels.forEach((c, i) => Object.assign(c, { solo: false, pan: 0, monitor: false, removable: true, input: i === 0 ? { device: "usb", channels: [1] } : i === 1 ? { device: "gone", channels: [1] } : null, deviceState: i === 0 ? "ok" : i === 1 ? "missing" : "unassigned", source: i < 2 ? "input" : "unassigned", inputName: i === 0 ? "USB interface" : i === 1 ? "gone" : "" }));
    if (opts.inputs === "empty") s.mixer.channels = [];   // a mixer nobody added a channel to
    if (opts.samplech) s.mixer.channels.push({ id: "demo-voice", name: "Sample voice", gain: 0, mute: false, level: -60, chain: [], solo: false, pan: 0, monitor: false, removable: true, input: null, deviceState: "demo", source: "sample", inputName: "" });
    s.mixer.listenProgram = false; s.mixer.monitorOutput = { value: "", choices: [["", ""], ["hp", "Headphones"], ["usb", "USB headset"]] }; }
  s.projects = opts.noprojects ? null : { list: [], current: null, launch: "last", firstRun: !!opts.firstrun, hasLast: false };
  // One per source, as the engine's source_orient items: the real sources, plus the engine's own holding
  // card, a scene's leftover placeholder (same id as the scene "wide", in no scene) and a text source,
  // none of which the Effects panel may offer (the engine's `adjustable`, design/STUDIO-EFFECTS.md 2.1).
  s.pictures = [...s.sources, { id: "pause_card", name: "Paused", kind: "generated" }, { id: "wide", name: "Wide", kind: "phone" }, { id: "name-text", name: "Name caption", kind: "text" }]
    .map((x) => ({ id: x.id, name: x.name, kind: x.kind, turn: 0, mirror: false, crop: { left: 0, top: 0, right: 0, bottom: 0 } }));
  s.library = { rundowns: [], shows: [], presets: [] };
  s.overlays = { items: [], presets: [{ id: "lower-third", name: "Lower third", kind: "lower_third" }, { id: "social-handle", name: "Social handle", kind: "social" }, { id: "comment", name: "Comment", kind: "comment" }, { id: "banner-top", name: "Banner", kind: "banner" }, { id: "ticker-bottom", name: "News ticker", kind: "ticker" }, { id: "countdown-corner", name: "Countdown", kind: "countdown" }, { id: "countdown-centre", name: "Countdown, centre", kind: "countdown" }, { id: "image-corner", name: "Image or animation", kind: "image" }] };
  s.designer = opts.designer ? { designs: [], layerKinds: [{ id: "text", label: "Text", layer: { type: "text", text: "New text", family: "Inter", size: 0.3, color: "#ffffff", rect: { x: 0.1, y: 0.25, w: 0.8, h: 0.5 } } }, { id: "box", label: "Box", layer: { type: "shape", shape: "rect", fill: { kind: "solid", color: "#0e142ecc" }, rect: { x: 0.1, y: 0.25, w: 0.8, h: 0.5 } } }, { id: "circle", label: "Circle", layer: { type: "shape", shape: "circle", fill: { kind: "solid", color: "#1eaaaa" }, rect: { x: 0.1, y: 0.25, w: 0.3, h: 0.5 } } }, { id: "line", label: "Line", layer: { type: "shape", shape: "line", fill: { kind: "solid", color: "#ffffff" }, rect: { x: 0.1, y: 0.5, w: 0.8, h: 0.02 } } }, { id: "image", label: "Picture", layer: { type: "image", path: "", fit: "contain", rect: { x: 0.1, y: 0.25, w: 0.3, h: 0.5 } } }], safe: { current: "off", options: [{ id: "off", inset_pct: 0 }, { id: "action", inset_pct: 3.5 }, { id: "title", inset_pct: 5 }] },
    presets: [{ id: "lower-third-bar", name: "Lower third", group: "lower_third", own: false }, { id: "headline", name: "Headline", group: "headline", own: false }],
    fonts: ["Inter", "Montserrat", "Lora"].map((family) => ({ family })), anims: Object.entries({ cut: "Cut", fade: "Fade", slide_left: "Slide from left", slide_right: "Slide from right", slide_up: "Slide from bottom", slide_down: "Slide from top", wipe_left: "Wipe from left", wipe_right: "Wipe from right", wipe_up: "Wipe from bottom", wipe_down: "Wipe from top", scale: "Scale up", rise: "Rise", drop: "Drop", zoom_out: "Zoom out", pop: "Pop", split_h: "Open sideways", split_v: "Open up and down" }).map(([id, label]) => ({ id, label })), easings: Object.entries({ linear: "Linear", ease_in: "Ease in", ease_out: "Ease out", ease_in_out: "Ease in and out", back: "Overshoot" }).map(([id, label]) => ({ id, label })) } : null;
  s.follow = opts.follow ? { loaded: false, hasModel: opts.follow !== "nomodel", canInstall: true, install: { phase: "idle", item: "", done: 0, total: 0, error: "" }, mode: "songs", state: "off", listening: false, shown: 0, total: 0, stage: 0, audienceInMs: 0, believed: 0, line: "", confidence: 0, sensitivity: 0.5, undoUntilMs: 0, resumeAtMs: 0, lastMove: null, refusal: "", heardWords: "", error: "" } : null;
  // The plan, as the engine's `entitlement` item says it: not enforced until the app has spoken (opts.plan).
  const REASON = "Recording and going live need SnapEye Studio. You can try everything else.";
  const planFor = (plan, source = null, expires_at = null) => ({ plan, paid: ["trial", "active", "grace"].includes(plan), source, expires_at, locked: ["free", "expired"].includes(plan) ? ["recording", "live"] : [], enforced: true, reason: REASON });
  s.plan = opts.plan ? planFor(opts.plan, opts.plan === "free" || opts.plan === "expired" ? null : "licence") : null;
  // The gated presses, exactly as `entitlement::gate` lists them (design/studio-paid.md).
  const gateOf = (id, arg) => {
    if (!s.plan?.enforced || !s.plan.locked.length) return null;
    switch (id) {
      case "record": return s.recording.on || s.recording.phase === "preparing" ? null : "recording";
      case "stream_start": return "live";
      case "stream_ndi": return arg?.on !== false ? "live" : null;
      case "vcam_on": case "vmic_on": case "monitor_on": return arg !== false ? "live" : null;
      // a chosen headphone output can be a virtual cable (the paid virtual microphone by another door); the default is free
      case "mixer_monitor_output": return arg?.id ? "live" : null;
      case "pres_output": return arg?.on === true || arg?.output?.on === true ? "live" : null;
      default: return null;
    }
  };
  const api = {
    state: () => { const o = JSON.parse(JSON.stringify(s)); o.pictures = orientItems(o); return o; },
    /** Test hook: what the embedding app hands the engine (a grant, or null for none). */
    setGrant(g) { s.plan = g ? planFor(g.plan, g.source ?? "licence", g.expires_at ?? null) : planFor("free"); subs.forEach((f) => f()); },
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
      if (s.edit.rerender?.state === "running") { const R = s.edit.rerender, el = now - R.startedAt; R.fraction = Math.min(1, el / 3000); if (el >= 3000) { if (s.edit.failNext) { s.edit.failNext = false; s.edit.rerender = { state: "failed", fraction: 0, path: null, error: "The program file could not be written" }; } else { s.edit.rerender = { state: "done", fraction: 1, path: "Recordings/program-edited.mp4", error: null, upToDate: true }; s.edit.rendered = true; } } }
      if (s.follow?.install?.at != null && ["downloading", "verifying", "unpacking"].includes(s.follow.install.phase)) { const I = s.follow.install, el = now - I.at; I.done = Math.min(I.total, Math.round((el / 3000) * I.total)); I.item = el < 2000 ? "Speech engine (Vosk)" : "English speech model (small)"; if (I.fail && el >= 1500) { s.follow.install = { phase: "failed", item: "", done: 0, total: 0, error: "The download did not match its checksum. Nothing was installed." }; } else if (el >= 3000) { s.follow.install = { phase: "ready", item: "", done: 0, total: 0, error: "" }; s.follow.hasModel = true; } else if (el >= 2600) I.phase = "unpacking"; else if (el >= 2000) I.phase = "verifying"; }
      if (s.media) for (const c of s.media.clips) {
        if (c.preparing && now >= c.readyAt) c.preparing = false;
        if (c.state !== "playing") continue;
        c.positionMs += ms;
        if (c.positionMs >= c.durationMs) {
          if (c.loop) c.positionMs = c.positionMs % c.durationMs;
          else {
            c.positionMs = c.durationMs; c.state = "ended";
            if (c.onEnd.startsWith("scene:") && sceneOf(c.onEnd.slice(6))) { if (c.sceneId === s.program) airScene(c.onEnd.slice(6), "media"); }
            else if (c.onEnd === "previous" && c.sceneId === s.program && c.prevScene && sceneOf(c.prevScene)) airScene(c.prevScene, "media");
            else if (c.onEnd === "next_cue" && c.sceneId === s.program && cueNextIx() >= 0) cueRun(cueNextIx());
          }
        }
      }
      if (s.streamOut) { for (const d of s.streamOut.destinations) { if (d.state === "connecting" && now - d.since >= 1000) d.state = "live"; if (d.state === "live") { d.uptimeSecs += ms / 1000; d.kbps = d.video_kbps + d.audio_kbps; } if (d.state === "reconnecting" && now - d.since >= 3000) { d.state = "live"; d.message = ""; } } s.streamOut.live = s.streamOut.destinations.some((x) => x.state === "live"); if (s.bug) s.bug.live = s.streamOut.live; }
      if (s.bug) for (const m of s.bug.marks) { const up = m.enabled && (!m.only_while_live || s.bug.live), fade = Math.max(1, up ? m.fade_in_ms : m.fade_out_ms); m.alpha = Math.max(0, Math.min(1, m.alpha + (up ? 1 : -1) * ms / fade)); m.visible = m.alpha > 0; }
      if (s.recording.phase === "preparing" && now >= recStartAt) startRecording();
      if (s.phone && s.phone.pictureAgeMs != null) s.phone.pictureAgeMs += ms;
      if (s.follow) { const F = s.follow; if (F.undoUntilMs && now >= F.undoUntilMs) F.undoUntilMs = 0; if (F.state === "paused" && now >= F.resumeAtMs) F.state = "armed"; }
      { const A = s.presentation.autopilot, P = s.presentation; if (A.holdMs > 0) A.holdMs = Math.max(0, A.holdMs - ms);   // -1 is "held until continued": time does not release it
        if (A.undo && now >= A.undo.until) A.undo = null;
        A.status = !A.armed ? "disarmed" : A.holdMs > 0 ? "paused" : P.live.item ? "listening" : "waiting";
        while (A.armed && A.nextIdx < AUTO_SCRIPT.length && A.armedAt + AUTO_SCRIPT[A.nextIdx][0] <= now) {
          const [, conf, why, how] = AUTO_SCRIPT[A.nextIdx++]; if (A.holdMs > 0 || !P.live.item) continue;
          const need = 1 - A.sensitivity[how]; A.position = { item: P.live.item, slide: P.live.slide, confidence: conf, why, source: how === "lyrics" ? "singers" : "speaker" };
          if (conf >= need) { const before = { item: P.live.item, slide: P.live.slide }; const flat = P.playlist.flatMap((it) => it.slides.map((_, i) => [it.id, i])); const k = flat.findIndex(([x, y]) => x === P.live.item && y === P.live.slide) + 1; if (k < flat.length) { P.live = { item: flat[k][0], slide: flat[k][1], cleared: { text: false, media: false, props: false }, black: false }; A.undo = { from: before, until: now + 5000, why }; A.position = { ...A.position, item: P.live.item, slide: P.live.slide }; A.notice = ""; } } else A.notice = `Not sure enough (${Math.round(conf * 100)}%): staying on this slide`;
        } }
      { const Ly = s.layout; Ly.progress = Ly.active && now - Ly.changedAt < Ly.ms && Ly.ms > 0 ? Math.round(((now - Ly.changedAt) / Ly.ms) * 100) / 100 : null;
        const AL = s.autoLayout; if (AL.armed && !AL.overridden && now - AL.lastAt >= 3000) { const want = s.presentation.program.on ? "pip-br" : "gallery-4"; if (Ly.active !== want) { Ly.active = want; Ly.changedAt = now; AL.lastAt = now; } } }
      if (s.presentation.countdown) { s.presentation.countdownLeft = Math.max(0, s.presentation.countdown.endsAt - now); if (!s.presentation.countdownLeft) s.presentation.countdown = null; }
      for (const [cid, cl] of Object.entries(s.cleanup)) {
        const lv = cid === "master" ? s.mixer.master.level : (s.mixer.channels.find((c) => c.id === cid)?.level ?? -90);
        for (const f of Object.values(cl.features)) f.working = f.on && !cl.bypass && !cl.frozen && lv > -55 ? Math.round(Math.min(1, ((lv + 55) / 55) * (0.4 + f.strength * 0.6)) * 100) / 100 : 0;
      }
      { const cur = s.cues[cueIx(run.cur)], nx = cueNextIx();   // a step that goes on by itself (never the last one)
        if (cur?.timerUs && nx >= 0 && now >= run.firedAt + cur.timerUs / 1000) cueRun(nx); }
      if (s.recording.on) s.backup.bytes += ms * 400;
      if (s.recording.on && s.edit.duration < now - s.recording.startedAt) s.edit.duration = now - s.recording.startedAt;
      emit();
    },
    async setOption(id, v) { return api.press("opt:" + id, v); },
    async press(id, arg) {
      { const f = gateOf(id, arg); if (f) throw Object.assign(new Error(REASON), { code: "paid_feature", feature: f, plan: s.plan.plan }); }
      switch (id) {
        case "key": {
          const c = normaliseChord(arg?.chord ?? arg), b = s.keys.bindings.find((x) => x.chord === c);
          if (!b) return;
          if (b.press.startsWith("media_toggle:")) { const c = clipById(b.press.slice(13)); return api.press(c.state === "playing" ? "media_pause" : "media_play", c.id); }
          return api.press(b.press.startsWith("preview:") ? "set_preview" : KEYACT[b.press] ?? (() => { throw new Error("That key's control isn't available"); })(), b.press.startsWith("preview:") ? b.press.slice(8) : b.arg);
        }
        case "keys_set": {
          const seen = new Set(), out = [];
          for (const b of arg.bindings) { const c = normaliseChord(b.chord); if (!c) throw new Error(`'${b.chord}' is not a key chord`); if (seen.has(c)) throw new Error(`'${c}' is bound twice`); seen.add(c); out.push({ ...b, chord: c }); }
          s.keys.bindings = out; break;
        }
        case "media_import": {
          if (!s.media) throw new Error("This engine has no media player");
          const path = String(arg?.path ?? "").trim(); if (!path) throw new Error("Give the path of a video or sound file");
          const m = /([^\\/]+)\.(mp4|mov|m4v|mkv|webm|avi|mp3|wav|m4a|aac|flac)$/i.exec(path);
          if (!m) throw new Error("That isn't a video or sound file SnapEye can play");
          if (s.media.clips.some((c) => c.path === path)) throw new Error("That file is already in the pool");
          const audioOnly = /^(mp3|wav|m4a|aac|flac)$/i.test(m[2]);
          const id = "clip" + (++seq);
          s.media.clips.push({ id, name: m[1], path, durationMs: 8000 + (m[1].length % 7) * 4000, hasVideo: !audioOnly, hasAudio: !/silent/i.test(m[1]), width: 1920, height: 1080, thumb: "", sceneId: null, state: "idle", positionMs: 0, loop: false, volume: 1, playOnTake: false, onEnd: "hold", error: "", preparing: true, readyAt: now + 800 });
          if (s.keys) s.keys.offered = keyOffered();
          break;
        }
        case "media_remove": { const c = clipById(arg); if (c.sceneId && (s.program === c.sceneId || s.preview === c.sceneId)) throw new Error("This clip is on air or in preview; take another scene first"); if (c.sceneId) { s.scenes = s.scenes.filter((x) => x.id !== c.sceneId); s.sources = s.sources.filter((x) => x.id !== c.id); } s.media.clips = s.media.clips.filter((x) => x !== c); if (s.keys) s.keys.offered = keyOffered(); break; }
        case "media_scene": { const c = clipById(arg); if (c.sceneId) throw new Error("This clip already has a scene"); if (!c.hasVideo) throw new Error("A sound file has no picture to show"); c.sceneId = "scene-" + c.id; s.sources.push({ id: c.id, name: c.name, kind: "media" }); s.scenes.push({ id: c.sceneId, name: c.name, layers: [layer(c.id, rect(0, 0, 1, 1))] }); if (s.keys) s.keys.offered = keyOffered(); break; }
        case "media_play": mediaPlay(clipById(arg), false); break;
        case "media_pause": { const c = clipById(arg); if (c.state === "playing") c.state = "paused"; break; }
        case "media_stop": { const c = clipById(arg); c.state = "idle"; c.positionMs = 0; break; }
        case "media_restart": mediaPlay(clipById(arg), true); break;
        case "media_seek": { const c = clipById(arg.id); c.positionMs = clamp(+arg.ms, 0, c.durationMs); if (c.state === "ended") c.state = "paused"; break; }
        case "media_set": {
          const c = clipById(arg.id);
          if ("loop" in arg) c.loop = !!arg.loop; if ("playOnTake" in arg) c.playOnTake = !!arg.playOnTake;
          if ("volume" in arg) { const v = +arg.volume; if (!(v >= 0 && v <= 1)) throw new Error("Volume is from 0 to 100%"); c.volume = v; }
          if ("onEnd" in arg) { if (!/^(hold|black|previous|next_cue|scene:.+)$/.test(arg.onEnd)) throw new Error("Choose what happens at the end"); c.onEnd = arg.onEnd; }
          break;
        }
        case "cue_media": { if (arg.op && !["play", "pause", "stop", "restart"].includes(arg.op)) throw new Error("Choose play, pause, stop or restart"); if (arg.clip) clipById(arg.clip); cueAct(arg.index, "media", arg.op ? { type: "media", clip: arg.clip, command: { type: arg.op } } : null); break; }
        case "bug_set": {
          const B = s.bug; if (!B) throw new Error("This engine has no brand mark");
          const ANC = ["top_left", "top_right", "bottom_left", "bottom_right", "top_center", "bottom_center"];
          let m = B.marks.find((x) => x.id === (arg.mark ?? (B.marks.length === 1 ? B.marks[0].id : "bug")));
          if (!m) {
            if (B.marks.length >= 2) throw new Error("Two marks are the most: take one away first");
            if (!arg.image) throw new Error("A new mark needs a picture");
            m = { id: arg.mark ?? "bug", image: "", anchor: "bottom_right", margin_pct: 2, size_pct: 10, opacity: 1, fade_in_ms: 500, fade_out_ms: 500, only_while_live: false, outputs: { stream: true, recording: true, virtual_camera: true, ndi: true, srt: true, preview: true }, enabled: false, alpha: 0, visible: false };
            B.marks.push(m);
          }
          if ("image" in arg) { m.thumb = /\.svg$/i.test(String(arg.image)) ? 'data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxIDEiPjxyZWN0IHdpZHRoPSIxIiBoZWlnaHQ9IjEiIGZpbGw9IiMyMjIiLz48L3N2Zz4=' : ""; if (!/\.(png|svg|webp)$/i.test(String(arg.image)) && !/^m-|^[A-Za-z0-9_-]+$/.test(String(arg.image))) throw new Error("The mark must be a PNG, SVG or WebP picture"); m.image = arg.image; }
          if ("anchor" in arg) { if (!ANC.includes(arg.anchor)) throw new Error("Pick a corner or the top or bottom middle"); m.anchor = arg.anchor; }
          const rng = (k, lo, hi, what) => { if (k in arg) { const v = +arg[k]; if (!(v >= lo && v <= hi)) throw new Error(`${what} must be from ${lo} to ${hi}`); m[k] = v; } };
          rng("margin_pct", 0, 20, "The distance from the edge"); rng("size_pct", 1, 50, "The size"); rng("opacity", 0, 1, "The opacity"); rng("fade_in_ms", 0, 5000, "The fade in"); rng("fade_out_ms", 0, 5000, "The fade out");
          if ("only_while_live" in arg) m.only_while_live = !!arg.only_while_live;
          if (arg.outputs) Object.assign(m.outputs, Object.fromEntries(Object.entries(arg.outputs).map(([k, v]) => [k, !!v])));
          if ("enabled" in arg) m.enabled = !!arg.enabled;
          if ("safe_area" in arg) { if (!["off", "action", "title"].includes(arg.safe_area)) throw new Error("Safe area is off, action or title"); B.safeArea = arg.safe_area; }
          break;
        }
        case "bug_enable": { const B = s.bug; if (!B?.marks.length) throw new Error("Add a mark first"); const ms = arg?.mark ? B.marks.filter((x) => x.id === arg.mark) : B.marks; if (!ms.length) throw new Error("No such mark"); const on = arg?.on ?? !ms.some((x) => x.enabled); for (const m of ms) m.enabled = !!on; break; }
        case "stream_dest_save": {
          const S = s.streamOut; if (!S) throw new Error("This engine has no streaming");
          const name = String(arg.name ?? "").trim(); if (!name) throw new Error("Give it a name");
          if (!["rtmp", "srt", "whip"].includes(arg.kind)) throw new Error("Choose RTMP, SRT or WebRTC (WHIP)");
          if (!String(arg.url ?? "").trim()) throw new Error("Give the address to stream to");
          for (const k of ["width", "height"]) if (arg[k] !== undefined && (!(arg[k] > 0) || arg[k] % 2)) throw new Error("The picture size must be even numbers");
          const id = arg.id ?? name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
          let d = S.destinations.find((x) => x.id === id);
          if (!d) { d = { id, state: "idle", message: "", kbps: 0, dropped: 0, uptimeSecs: 0, reconnects: 0, backupPath: "", keySet: false, width: 1920, height: 1080, fps: 30, video_kbps: 6000, audio_kbps: 160 }; S.destinations.push(d); }
          Object.assign(d, { name, kind: arg.kind, url: String(arg.url).trim() });
          for (const k of ["width", "height", "fps", "video_kbps", "audio_kbps"]) if (arg[k] !== undefined) d[k] = +arg[k];
          if (arg.key) d.keySet = true; S.notice = ""; break;
        }
        case "stream_key": { if (!s.streamOut) { s.stream.keySet = !!arg; break; } const d = s.streamOut.destinations.find((x) => x.id === arg.id); if (!d) throw new Error("No such place to stream to"); d.keySet = !!arg.key; break; }
        case "stream_dest_remove": { const S = s.streamOut; if (!S.destinations.some((x) => x.id === arg.id)) throw new Error("No such place to stream to"); S.destinations = S.destinations.filter((x) => x.id !== arg.id); break; }
        case "stream_start": {
          const S = s.streamOut, ds = arg?.id ? S.destinations.filter((x) => x.id === arg.id) : S.destinations.filter((x) => x.selected !== false);
          if (!ds.length) { S.notice = "Add a place to stream to first"; throw new Error(S.notice); }
          S.notice = "";
          for (const d of ds) { if (d.state === "live" || d.state === "connecting") continue; if (!d.keySet) { d.state = "error"; d.message = "There is no stream key for this place yet"; continue; } d.state = "connecting"; d.message = ""; d.since = now; }
          break;
        }
        case "stream_stop": { const S = s.streamOut, ds = arg?.id ? S.destinations.filter((x) => x.id === arg.id) : S.destinations; for (const d of ds) { d.state = "idle"; d.message = ""; d.kbps = 0; d.uptimeSecs = 0; } S.live = S.destinations.some((x) => x.state === "live"); break; }
        case "stream_select": {
          const S = s.streamOut, ids = arg?.ids ?? null, on = (x) => ["live", "connecting", "reconnecting"].includes(x.state);
          for (const d of S.destinations) d.selected = !ids || ids.includes(d.id);
          S.selection = { limited: S.destinations.some((x) => !x.selected), pending: S.destinations.some(on) && S.destinations.some((x) => x.selected !== on(x)) };
          break;
        }
        case "stream_backup": s.streamOut.backup.on = !!arg.on; break;
        case "stream_ndi": { const N = s.streamOut.ndi; if (arg.on && opts.noNdiPlatform) throw new Error("NDI is not available on this platform."); if (arg.on && opts.noNdi) { N.note = "NDI isn't installed on this computer"; throw new Error(N.note); } N.on = !!arg.on; if (arg.name) N.name = arg.name; N.note = ""; break; }
        case "stream_demo_drop": { const d = s.streamOut.destinations.find((x) => x.id === arg); d.state = "reconnecting"; d.since = now; d.message = "The connection was lost; trying again in 2 seconds"; d.reconnects++; break; }
        case "live": { if (!s.bug) throw new Error("This engine has no brand mark"); s.bug.live = arg?.on ?? !s.bug.live; break; }
        case "bug_clear": { const B = s.bug; if (!B) throw new Error("This engine has no brand mark"); B.marks = arg?.mark ? B.marks.filter((x) => x.id !== arg.mark) : []; break; }
        case "cue_bug": cueAct(arg.index, "bug", arg.on === null || arg.on === undefined ? null : { type: "bug", ...(arg.mark ? { mark: arg.mark } : {}), on: !!arg.on }); break;
        case "phone_offer": { const P = s.phone; P.state = "waiting"; P.offerCode = "snapeye-offer-0123456789"; P.qrSvg = FAKE_QR; P.error = ""; P.pictureAgeMs = null; break; }
        case "phone_answer": { const P = s.phone; if (P.state !== "waiting") throw new Error("Pair a phone first, then paste its answer"); if (String(arg?.code).trim() !== "snapeye-answer-ok") throw new Error("That isn't the code the phone shows"); P.state = "connecting"; break; }
        case "phone_demo_picture": { const P = s.phone; P.state = "connected"; P.pictureAgeMs = 0; break; }
        case "phone_demo_lost": { s.phone.state = "lost"; break; }
        case "phone_reconnect": { const P = s.phone; if (P.state === "idle") throw new Error("Pair a phone first"); P.state = "waiting"; P.offerCode = "snapeye-offer-9876543210"; P.qrSvg = FAKE_QR; P.pictureAgeMs = null; break; }
        case "phone_close": { const P = s.phone; P.state = "idle"; P.offerCode = ""; P.qrSvg = ""; P.pictureAgeMs = null; break; }
        case "follow_install": { const F = s.follow; if (F.hasModel) throw new Error("The speech engine is already installed"); if (["downloading", "verifying", "unpacking"].includes(F.install.phase)) throw new Error("Already installing"); F.install = { phase: "downloading", item: "Speech engine (Vosk)", done: 0, total: 50e6, error: "", at: now, fail: !!s.follow.failNext }; s.follow.failNext = false; break; }
        case "follow_demo_install_fails": s.follow.failNext = true; break;
        case "follow_load": {
          const F = s.follow; if (!F) throw new Error("This engine has no autopilot"); const sl = arg?.slides ?? [];
          if (!sl.length) throw new Error("Give at least one slide");
          followSlides = sl; Object.assign(F, { loaded: true, mode: arg.mode ?? "songs", total: sl.length, shown: 0, believed: 0, line: sl[0].lines[0], confidence: 0, lastMove: null, undoUntilMs: 0, refusal: "" }); break;
        }
        case "follow_arm": {
          const F = s.follow; const on = arg ?? F.state === "off";
          if (on) { if (!F.loaded) { F.refusal = "Load the slides first"; break; } if (!F.hasModel) { F.refusal = "Install a speech model first"; break; } F.state = "armed"; F.listening = true; F.refusal = ""; }
          else { F.state = "off"; F.listening = false; } break;
        }
        case "follow_undo": { const F = s.follow; if (!(F.undoUntilMs > 0)) throw new Error("Nothing to undo"); F.shown = F.lastMove.from; F.believed = F.lastMove.from; F.line = followSlides[F.shown].lines[0]; F.undoUntilMs = 0; break; }
        case "follow_sensitivity": { const v = +arg; if (!(v >= 0 && v <= 1)) throw new Error("Sensitivity is from 0 to 1"); s.follow.sensitivity = v; break; }
        case "slides_next": case "slides_prev": { const F = s.follow; if (!F?.loaded) throw new Error("No slides loaded"); const to = Math.max(0, Math.min(F.total - 1, F.shown + (id === "slides_next" ? 1 : -1))); F.shown = F.believed = to; F.line = followSlides[to].lines[0]; if (F.state === "armed") { F.state = "paused"; F.resumeAtMs = now + 4000; } break; }
        case "follow_demo_heard": { // test hook: the recogniser believes we're on slide arg.slide with this confidence
          const F = s.follow; if (F.state !== "armed") throw new Error("Not armed"); F.believed = arg.slide; F.line = followSlides[arg.slide].lines[0]; F.confidence = arg.confidence; F.heardWords = arg.words ?? "";
          if (arg.confidence >= 1 - F.sensitivity) { F.lastMove = { from: F.shown, to: arg.slide, why: `heard “${arg.words ?? ""}”`, confidence: arg.confidence }; F.shown = arg.slide; F.undoUntilMs = now + 5000; F.refusal = ""; }
          else F.refusal = "Not sure enough to move yet"; break;
        }
        case "keys_reset": if (!s.keys) throw new Error("This engine has no key map"); s.keys.bindings = keyDefaults(); break;
        case "set_preview": if (!sceneOf(arg)) throw new Error(`no scene '${arg}'`); s.preview = arg; break;
        case "take": {
          const was = s.program; airScene(s.preview, "manual"); s.preview = was; s.director.holdMs = s.director.on ? s.director.holdTotal : 0; break;
        }
        case "cut": { const was = s.program; airScene(s.preview, "manual", "cut"); s.preview = was; s.director.holdMs = s.director.on ? s.director.holdTotal : 0; break; }
        case "set_transition": if (!TRANSITIONS.some(([k]) => k === arg)) throw new Error(`unknown transition '${arg}'`); s.transition.kind = arg; break;
        case "set_duration": s.transition.ms = Math.max(0, Math.min(5000, +arg || 0)); break;
        case "cue_go": case "cue_back": case "cue_goto": {
          const at = cueIx(run.cur), i = id === "cue_go" ? cueNextIx() : id === "cue_back" ? at - 1 : +arg;
          if (i < 0 || i >= s.cues.length) throw new Error(id === "cue_back" ? "Already at the first cue" : "That was the last cue");
          cueRun(i); s.preview = s.cues[i + 1]?.scene || s.preview; break;
        }
        // which step Next runs, chosen by hand (null: back to the plain order). Nothing changes on air.
        case "cue_arm": {
          if (!s.rundown.canArm) throw new Error("no control called 'cue_arm'");
          if (arg === null || arg === undefined) { run.armed = null; break; }
          const c = typeof arg === "number" ? s.cues[arg] : arg.id ? s.cues[cueIx(arg.id)] : s.cues[arg.index]; if (!c) throw new Error("no such step");
          run.armed = c.id; break;
        }
        case "cue_add": { const c = cueNew(arg), at = arg.after === undefined || arg.after === null ? s.cues.length : +arg.after + 1; if (at < 1 && arg.after != null || at > s.cues.length) throw new Error("no such step"); cueEdit(() => s.cues.splice(at, 0, c)); break; }
        case "cue_add_many": { if (!s.rundown.canAddMany) throw new Error("no control called 'cue_add_many'"); const list = (arg?.cues ?? []).map(cueNew); if (!list.length) throw new Error("'cue_add_many' needs cues"); cueEdit(() => s.cues.push(...list)); break; }   // one edit: one undo
        case "cue_remove": { if (!s.cues[+arg]) throw new Error("no such step"); cueEdit(() => s.cues.splice(+arg, 1)); break; }
        case "cue_move": { const { from, to } = arg; if (!s.cues[from] || to < 0 || to >= s.cues.length) throw new Error("no such step"); cueEdit(() => { const [c] = s.cues.splice(from, 1); s.cues.splice(to, 0, c); }); break; }
        case "cue_rename": { const c = s.cues[arg.index], name = String(arg.name ?? "").trim().slice(0, 60); if (!c) throw new Error("no such step"); if (!name) throw new Error("a step needs a name"); cueEdit(() => { c.name = name; }); break; }
        case "cue_set": {   // the step's whole action list, and its time when given (the count starts again for the step that is now)
          const c = s.cues[arg.index]; if (!c) throw new Error("no such step");
          for (const a of arg.actions) { if (a.type === "scene" && !sceneOf(a.scene)) throw new Error(`no scene '${a.scene}'`); if (a.type === "layout" && !s.layouts.some((l) => l.id === a.layout)) throw new Error("No such layout"); if (a.type === "media") clipById(a.clip); }
          cueEdit(() => { c.actions = structuredClone(arg.actions); if (arg.timerUs !== undefined && arg.timerUs !== c.timerUs) { c.timerUs = arg.timerUs; if (c.id === run.cur) run.firedAt = now; } });
          break;
        }
        case "rundown_undo": cueRestore(run.undo, run.redo); break;
        case "rundown_redo": cueRestore(run.redo, run.undo); break;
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
        case "scene_delete": { sceneOf(arg); if (s.program === arg || s.preview === arg) throw new Error("That scene is on air or picked next"); s.scenes = s.scenes.filter((x) => x.id !== arg); break; }
        case "scene_add": s.scenes.push({ id: "s" + (++seq), name: arg?.name || "New scene", layers: [] }); break;
        case "title_show": { s.titlesOn = [{ template: arg.template, values: { ...arg.values } }]; if (s.recording.on) { const at = now - s.recording.startedAt; for (const t of s.edit.titles) if (t.until == null) t.until = at; s.edit.titles.push({ at, until: null, template: arg.template, values: { ...arg.values } }); } break; }
        case "title_hide": { s.titlesOn = []; if (s.recording.on) { const at = now - s.recording.startedAt; for (const t of s.edit.titles) if (t.until == null) t.until = at; } break; }
        case "mixer_gain": ch(arg.id).gain = clamp(arg.db, -60, 12); break;
        case "design_add": {
          const p = s.designer.presets.find((x) => x.id === arg.preset); if (!p) throw new Error(`no title preset called '${arg.preset}'`);
          let n = 1; while (s.designer.designs.some((x) => x.id === "title-" + n)) n++;
          // a preset saved from a title carries that title's design; a shipped one is the plain lower third
          s.designer.designs.push({ id: arg.id ?? "title-" + n, name: arg.name ?? p.name, on: false, fields: { ...(arg.fields ?? {}) }, anchor: arg.anchor ?? "bottom_left", ...(arg.x != null && arg.y != null && arg.anchor === undefined ? { x: arg.x, y: arg.y } : {}), margin_pct: arg.margin_pct ?? 3, size_pct: arg.size_pct ?? 40, ...(arg.opacity !== undefined ? { opacity: arg.opacity } : {}), ...(arg.hold_ms ? { hold_ms: arg.hold_ms } : {}), ...(arg.outputs ? { outputs: { ...arg.outputs } } : {}),
            design: p.design ? structuredClone(p.design) : { aspect: 0.2, fields: [{ id: "name", label: "Name", default: "Alex" }, { id: "role", label: "Role", default: "Host" }], anim_in: { kind: "fade", easing: "ease_in_out", duration_ms: 400, stagger_ms: 80 }, anim_out: { kind: "fade", easing: "ease_in_out", duration_ms: 300, stagger_ms: 0 },
              layers: [{ id: "bar", type: "shape", rect: { x: 0, y: 0, w: 1, h: 1 }, fill: { kind: "solid", color: "#0e142e" }, radius: 0.1 }, { id: "name", type: "text", field: "name", text: "", rect: { x: 0.05, y: 0.1, w: 0.9, h: 0.5 }, family: "Inter", size: 0.4, color: "#ffffff" }] } });
          break;
        }
        case "design_edit": { const o = design(arg.id); if (arg.anchor !== undefined) { o.x = o.y = null; } if (arg.x !== undefined) { o.x = arg.x; o.y = arg.y; } for (const k of ["anchor", "size_pct", "margin_pct", "name"]) if (arg[k] !== undefined) o[k] = arg[k]; if (arg.fields) Object.assign(o.fields, arg.fields); for (const k of ["opacity", "text_color", "bg_color", "text_scale"]) if (arg[k] !== undefined) o[k] = arg[k]; if (arg.hold_ms !== undefined) o.hold_ms = arg.hold_ms ?? 0; if (arg.outputs) o.outputs = { ...o.outputs, ...arg.outputs }; if (arg.anim_in) o.design.anim_in = { ...o.design.anim_in, ...arg.anim_in }; if (arg.anim_out) o.design.anim_out = { ...o.design.anim_out, ...arg.anim_out }; break; }
        case "design_layer_add": { const L = { ...arg.layer }; if (!L.id) { const ls = design(arg.id).design.layers; let n = 1; while (ls.some((x) => x.id === `${L.shape ?? L.type}-${n}`)) n++; L.id = `${L.shape ?? L.type}-${n}`; } design(arg.id).design.layers.push(L); break; }
        case "design_layer_edit": Object.assign(design(arg.id).design.layers.find((l) => l.id === arg.layer), arg.patch); break;
        case "design_layer_delete": { const o = design(arg.id); o.design.layers = o.design.layers.filter((l) => l.id !== arg.layer); break; }
        case "design_layer_move": { const L = design(arg.id).design.layers, i = L.findIndex((l) => l.id === arg.layer); L.splice(arg.to, 0, ...L.splice(i, 1)); break; }
        case "design_save_preset": s.designer.presets.push({ id: "own-" + s.designer.presets.length, name: arg.name, group: "own", own: true, design: structuredClone(design(arg.id).design) }); break;
        case "design_delete_preset": s.designer.presets = s.designer.presets.filter((p) => p.id !== arg.preset); break;
        case "design_delete": s.designer.designs = s.designer.designs.filter((o) => o.id !== arg.id); break;
        case "overlay_add": { const p = s.overlays.presets.find((x) => x.id === arg.preset); if (!p) throw new Error(`no overlay called '${arg.preset}'`); if (s.overlays.items.some((o) => o.id === arg.id)) throw new Error(`an overlay called '${arg.id}' already exists`);
          s.overlays.items.push({ id: arg.id, name: p.name, kind: p.kind, on: false, margin_pct: 3, x: null, y: null, outputs: {}, anim_in_ms: 400, anim_out_ms: 300, fields: p.kind === "banner" ? { text: "Welcome" } : p.kind === "countdown" ? { label: "Starting in" } : p.kind === "lower_third" ? { title: "Alex Morgan", subtitle: "Host" } : p.kind === "social" ? { handle: "@studio", platform: "" } : p.kind === "comment" ? { author: "Sam", text: "Great show", platform: "" } : {}, anchor: p.kind === "ticker" ? "bottom_left" : "top_right", size_pct: p.kind === "ticker" ? 100 : 30, image: null,
            ticker: p.kind === "ticker" ? { items: ["Headline one", "Headline two"], speed_pct: 12 } : null, countdown: p.kind === "countdown" ? { duration_ms: 300000, hide_at_zero: false } : null }); break; }
        case "overlay_edit": { const o = overlay(arg.id); for (const k of ["text_color", "bg_color", "opacity", "margin_pct"]) if (arg[k] !== undefined) o[k] = arg[k]; if (arg.hold_ms !== undefined) o.hold_ms = arg.hold_ms ?? 0; if (arg.anchor !== undefined) o.x = o.y = null; if (arg.x !== undefined) { o.x = arg.x; o.y = arg.y; } if (arg.outputs) o.outputs = { ...o.outputs, ...arg.outputs }; for (const k of ["anim_in", "anim_out"]) if (arg[k]) { o[k] = arg[k].kind ?? o[k]; if (arg[k].duration_ms !== undefined) o[k + "_ms"] = arg[k].duration_ms; } if (arg.text_scale !== undefined) o.text_scale = arg.text_scale ?? 1; for (const k of ["name", "anchor", "size_pct", "image", "ticker", "countdown"]) if (arg[k] !== undefined) o[k] = k === "ticker" ? { ...o.ticker, ...arg[k] } : k === "countdown" ? { ...o.countdown, ...arg[k] } : arg[k]; if (arg.fields) Object.assign(o.fields, arg.fields); break; }
        case "source_orient": { const p = s.pictures.find((x) => x.id === arg.source); if (!p) throw new Error(`no source '${arg.source}'`);
          if (arg.reset) { p.turn = 0; p.mirror = false; p.crop = { left: 0, top: 0, right: 0, bottom: 0 }; break; }
          if (arg.turn_deg !== undefined) p.turn = ((arg.turn_deg % 360) + 360) % 360; if (arg.turn_by !== undefined) p.turn = (((p.turn + arg.turn_by) % 360) + 360) % 360;
          if (arg.mirror !== undefined) p.mirror = arg.mirror === "toggle" ? !p.mirror : !!arg.mirror;
          if (arg.crop) { const c = { ...p.crop, ...arg.crop }; if (c.left + c.right > 0.9 || c.top + c.bottom > 0.9) throw new Error("A crop must leave at least 10% of the picture"); p.crop = c; } break; }
        case "project_save": { const name = (arg?.name ?? s.projects.current?.name ?? "My show").trim(); const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "project"; s.projects.list = [{ id, name, saved_at: Date.now() }, ...s.projects.list.filter((p) => p.id !== id)]; s.projects.current = { id, name }; s.projects.firstRun = false; break; }
        case "project_open": { const p = s.projects.list.find((x) => x.id === arg.id); if (!p) throw new Error(`There is no saved project called '${arg.id}'`); s.projects.current = { id: p.id, name: p.name }; s.projects.firstRun = false; break; }
        case "project_new": s.projects.current = null; s.projects.firstRun = false; break;
        case "rundown_save": { const L = s.library; const n = String(arg?.name ?? "").trim(); if (!n) throw new Error("a rundown needs a name"); L.rundowns = [...L.rundowns.filter((x) => x.name !== n), { kind: "rundown", name: n, cues: s.cues.length, active: true }]; break; }
        case "rundown_load": if (!s.library.rundowns.some((x) => x.name === arg.name)) throw new Error(`no saved rundown called '${arg.name}'`); s.library.rundowns.forEach((x) => (x.active = x.name === arg.name)); break;
        case "rundown_delete": s.library.rundowns = s.library.rundowns.filter((x) => x.name !== arg.name); break;
        case "show_add": { const n = String(arg?.title ?? "").trim(); if (!n) throw new Error("a show needs a title"); s.library.shows.push({ kind: "show", id: n.toLowerCase().replace(/[^a-z0-9]+/g, "-"), title: n, open: false }); break; }
        case "show_open": s.library.shows.forEach((x) => (x.open = x.id === arg.id)); break;
        case "show_delete": s.library.shows = s.library.shows.filter((x) => x.id !== arg.id); break;
        case "preset_save": { const n = String(arg?.name ?? "").trim(); if (!n) throw new Error("a preset needs a name"); s.library.presets.push({ kind: "preset", id: n.toLowerCase().replace(/[^a-z0-9]+/g, "-"), name: n, scenes: s.scenes.length, cues: s.cues.length, active: false }); break; }
        case "preset_apply": s.library.presets.forEach((x) => (x.active = x.id === arg.id)); break;
        case "preset_delete": s.library.presets = s.library.presets.filter((x) => x.id !== arg.id); break;
        case "project_rename": { const p = s.projects.list.find((x) => x.id === arg.id); if (!p) throw new Error("There is no saved project"); p.name = arg.name; if (s.projects.current?.id === arg.id) s.projects.current.name = arg.name; break; }
        case "project_delete": s.projects.list = s.projects.list.filter((p) => p.id !== arg.id); if (s.projects.current?.id === arg.id) s.projects.current = null; if (s.projects.launch === arg.id) s.projects.launch = "last"; break;
        case "project_launch": s.projects.launch = arg.id; break;
        case "project_first_run": s.projects.firstRun = !(arg?.done ?? true); if (arg?.samples === false) s.projects.samples = "cleared"; break;
        case "project_samples": s.projects.samples = arg?.on ? "chosen" : "cleared"; break;
        case "countdown_start": case "countdown_pause": case "countdown_reset": case "countdown_restart": { const o = overlay(arg.id); const full = o.countdown?.duration_ms ?? 0; o.clock ??= { running: false, paused: false, left_ms: full, at_zero: false };
          if (id === "countdown_start") Object.assign(o.clock, { running: true, paused: false }); if (id === "countdown_pause") Object.assign(o.clock, { running: false, paused: true });
          if (id === "countdown_reset") o.clock = { running: false, paused: false, left_ms: full, at_zero: false }; if (id === "countdown_restart") o.clock = { running: true, paused: false, left_ms: full, at_zero: false }; break; }
        // Titles are overlays too: showing and hiding by id works for both, and hiding with no id hides them all.
        case "overlay_show": anyTitle(arg.id).on = true; break;
        case "overlay_hide": { if (arg?.id) anyTitle(arg.id).on = false; else for (const o of [...s.overlays.items, ...(s.designer?.designs ?? [])]) o.on = false; break; }
        case "overlay_delete": overlay(arg.id); s.overlays.items = s.overlays.items.filter((o) => o.id !== arg.id); break;
        case "design_show": design(arg.id).on = true; break;
        case "design_hide": design(arg.id).on = false; break;
        case "mixer_solo": ch(arg.id).solo = !ch(arg.id).solo; break;
        case "mixer_pan": ch(arg.id).pan = clamp(arg.pan, -100, 100); break;
        case "mixer_monitor": ch(arg.id).monitor = !!arg.on; break;
        case "mixer_monitor_output": s.mixer.monitorOutput.value = arg.id; break;
        case "mixer_listen_program": s.mixer.listenProgram = !!arg.on; break;
        case "channel_add": { const dev = arg.input ? s.mixer.devices?.find((d) => d.id === arg.input.device) : null; if (arg.input && !dev) throw new Error("That input is not connected");
          s.mixer.channels.push({ id: arg.id, name: String(arg.name).slice(0, 40), gain: 0, mute: false, level: -60, chain: [], solo: false, pan: 0, monitor: false, input: dev ? { device: dev.id, channels: arg.input.channels ?? [1] } : null, deviceState: dev ? "ok" : "unassigned", source: dev ? "input" : "unassigned", inputName: dev?.name ?? "", removable: true }); break; }
        case "channel_remove": ch(arg.id); s.mixer.channels = s.mixer.channels.filter((c) => c.id !== arg.id); break;
        case "channel_rename": ch(arg.id).name = String(arg.name).slice(0, 40); break;
        case "channel_input": { const c = ch(arg.id); c.input = arg.device ? { device: arg.device, channels: arg.channels ?? [1] } : null; c.deviceState = c.input ? (s.mixer.devices.some((d) => d.id === arg.device) ? "ok" : "missing") : "unassigned"; c.source = c.input ? "input" : "unassigned"; c.inputName = c.input ? (s.mixer.devices.find((d) => d.id === arg.device)?.name ?? arg.device) : ""; break; }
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
        case "pres_clock_offset": s.clockOffset = arg?.minutes; break;
        case "pause": s.pause = { ...s.pause, paused: typeof arg === "boolean" ? arg : !s.pause.paused }; break;
        case "pause_card_set": { const a = arg || {}; if ("message" in a) s.pauseCard.message = a.message; if ("logo" in a) s.pauseCard.logo = a.logo; if ("countdown_s" in a) s.pauseCard.countdown_to_us = a.countdown_s == null ? null : a.countdown_s * 1e6; break; }
        case "standby_now": doStandby("standby"); break;
        case "standby_resume": doStandby("resume"); break;
        case "standby_undo": undoStandby(); break;
        case "standby_phrases": Object.assign(s.standby.phrases, arg.phrases || {}); if (arg.attention != null) s.standby.attention = arg.attention; if (arg.enabled != null) s.standby.enabled = arg.enabled; break;
        case "record": {
          if (s.recording.on) { s.recording.on = false; s.backup.on = false; s.edit.rendered = false; s.edit.version++; note("Recording saved: program, every camera, and the edit list"); }
          else if (s.recording.phase === "preparing") { s.recording.phase = "idle"; note("Recording cancelled"); }
          else if (opts.slowStart) { s.recording.phase = "preparing"; recStartAt = now + 800; }
          else startRecording();
          break;
        }
        case "stream_key": s.stream.keySet = !!arg; break;
        case "stream_service": s.stream.service = arg; break;
        case "stream": {
          if (s.streamOut) { const S = s.streamOut, on = S.destinations.some((x) => ["live", "connecting", "reconnecting"].includes(x.state)); return api.press(on ? "stream_stop" : "stream_start", {}); }
          if (s.stream.live) { s.stream.live = false; note("Stream ended. The local recording keeps going."); break; }
          if (!s.stream.keySet) throw new Error("Add your stream key first");
          if (!s.recording.on) { s.recording = { on: true, startedAt: now, isos: s.sources.filter((x) => x.kind !== "image").map((x) => x.id) }; s.backup.on = true; s.backup.bytes = 0; s.edit.titles = []; s.edit.events = [{ at: 0, scene: s.program, origin: "manual", transition: "cut" }]; note("Recording started as the local backup"); }
          s.stream.live = true; s.stream.startedAt = now; break;
        }
        case "edit_undo": { const u = editUndo.pop(); if (!u) throw new Error("Nothing to undo"); editRedo.push(editSnap()); editRestore(u); editSync(); break; }
        case "edit_redo": { const r = editRedo.pop(); if (!r) throw new Error("Nothing to redo"); editUndo.push(editSnap()); editRestore(r); editSync(); break; }
        case "edit_delete_range": {
          const { from, to } = arg; const D = s.edit.duration;
          if (!(from >= 0 && from < to && to <= D)) throw new Error("Pick a start before the end, inside the program");
          if (from <= 0 && to >= D) throw new Error("That would remove the whole program");
          editPush(); const cut = to - from;
          let rec = from; for (const r of [...s.edit.removed].sort((a, b) => a.from - b.from)) if (r.from <= rec) rec += r.to - r.from;
          s.edit.removed.push({ from: rec, to: rec + cut });
          const shift = (t) => (t >= to ? t - cut : t > from ? from : t);
          s.edit.events = s.edit.events.map((e) => ({ ...e, at: shift(e.at) })).filter((e, i, a) => i === 0 || e.at > a[i - 1].at);
          s.edit.titles = s.edit.titles.map((t) => ({ ...t, at: shift(t.at), until: t.until == null ? t.until : shift(t.until) })).filter((t) => t.until == null || t.until > t.at);
          s.edit.duration = D - cut; s.edit.rendered = false; editSync(); break;
        }
        case "edit_trim_out": { editPush(); const ev = s.edit.events; const at = arg.at; if (at < ev[ev.length - 1].at + 500) throw new Error("The last shot must stay at least half a second long"); s.edit.duration = Math.min(at, s.edit.recorded ?? at); s.edit.rendered = false; editSync(); break; }
        case "edit_title_move": { editPush(); const T = s.edit.titles[arg.index]; if (!T) throw new Error("No such title"); if (!(arg.end > arg.start)) throw new Error("A title must be on screen for some time"); T.at = arg.start; T.until = arg.end; s.edit.rendered = false; editSync(); break; }
        case "edit_title_delete": { editPush(); if (!s.edit.titles[arg]) throw new Error("No such title"); s.edit.titles.splice(arg, 1); editSync(); break; }
        case "edit_title_add": { editPush(); if (!(arg.end > arg.start)) throw new Error("A title must be on screen for some time"); s.edit.titles.push({ at: arg.start, until: arg.end, template: arg.template, values: arg.values ?? {} }); s.edit.titles.sort((a, b) => a.at - b.at); editSync(); break; }
        case "edit_move_cut": {
          const ev = s.edit.events; const i = arg.index; if (i < 0 || i >= ev.length) throw new Error("No such shot");
          editPush(); ev[i].at = clamp(arg.at, i ? ev[i - 1].at + 500 : 0, (ev[i + 1]?.at ?? s.edit.duration) - 500); s.edit.rendered = false; editSync(); break;
        }
        case "edit_set_shot": { editPush(); editSync(); s.edit.events[arg.index].scene = arg.scene; s.edit.events[arg.index].origin = "edited"; s.edit.rendered = false; break; }
        case "edit_add_cut": { editPush(); editSync(); const ev = s.edit.events; let i = ev.findIndex((e) => e.at > arg.at); if (i < 0) i = ev.length; ev.splice(i, 0, { at: arg.at, scene: arg.scene, origin: "edited", transition: "cut" }); s.edit.rendered = false; break; }
        case "edit_remove_cut": { editPush(); editSync(); if (arg <= 0) throw new Error("The first shot can't be removed"); s.edit.events.splice(arg, 1); s.edit.rendered = false; break; }
        case "edit_render": { if (s.edit.rerender?.state === "running") throw new Error("Already re-rendering"); s.edit.rerender = { state: "running", fraction: 0, path: null, error: null, startedAt: now, upToDate: false, atEdit: editUndo.length }; s.edit.rendered = false; break; }
        case "edit_render_cancel": { if (s.edit.rerender?.state === "running") s.edit.rerender = { state: "cancelled", fraction: 0, path: null, error: null }; break; }
        case "edit_render_demo_fail": s.edit.failNext = true; break;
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
        case "cam_add": {
          const type = arg?.type, id = arg.id || `${type}:${arg.address || arg.device || "local"}`;
          if (!["visca", "onvif", "vendor", "uvc", "digital"].includes(type)) throw new Error("Which kind of camera?");
          if (s.cameras.some((c) => c.id === id)) throw new Error("That camera is already added");
          if ((type === "visca" || type === "onvif" || type === "vendor") && !String(arg.address || "").trim()) throw new Error("Give the camera's address");
          if (type === "vendor" && arg.address === "192.168.1.250") throw new Error("Camera not recognised: add it as an ONVIF camera or a PTZ camera instead");
          if (type === "onvif" && arg.password === "wrong") throw new Error("The camera refused that user name or password");
          const ptz = type === "visca" || type === "onvif" || type === "vendor";
          s.cameras.push(mkCam(id, String(arg.name || "").trim() || `${type} ${arg.address || ""}`.trim(), type === "uvc" ? "uvc" : "ip", { zoom: CTL("Zoom", 1, type === "digital" ? +arg.max_zoom || 4 : 20, 1, null, 1, "x"), ...(ptz ? { focus: CTL("Focus", 0, 100, 50, true) } : {}) }, { ptz: ptz ? { pan: 0, tilt: 0, moving: null } : null }));
          break;
        }
        case "cam_remove": { camOf(arg); s.cameras = s.cameras.filter((c) => c.id !== arg.id); break; }
        case "ip_remove": { camOf(arg); s.cameras = s.cameras.filter((c) => c.id !== arg.id); break; }
        case "ip_trust": { const c = camOf(arg); if (c.ip?.tls?.state !== "needs-trust") throw new Error("Nothing to trust"); c.ip.tls = { state: "pinned", fingerprint: "7C:11:…:0E" }; break; }
        case "cam_offline": camOf(arg).online = !!arg.online; camOf(arg).health = { latencyMs: arg.online ? 120 : null, fps: arg.online ? 30 : 0, level: arg.online ? "good" : "offline" }; break;
        case "match_reference": { camOf(arg); s.match.reference = arg.id; s.match.corr = {}; break; }
        case "match_run": { const ref = s.cameras.find((c) => c.id === s.match.reference); s.match.corr = {}; for (const c of s.cameras) if (c.id !== ref.id) { const a = lookOf(c), b = lookOf(ref); s.match.corr[c.id] = { luma: b.luma - a.luma, warm: b.warm - a.warm, sat: b.sat - a.sat }; } note("Matched the other cameras to " + ref.name); break; }
        case "match_lock": s.match.locked = arg ?? !s.match.locked; if (s.match.locked && !Object.keys(s.match.corr).length) { s.match.locked = false; throw new Error("Match first, then lock"); } break;
        case "match_clear": s.match.corr = {}; s.match.locked = false; break;
        case "auto_arm": { const A = s.presentation.autopilot; const on = arg ?? !A.armed; if (on && !s.presentation.live.item) throw new Error("Put a slide on screen first so Follow speech knows where to start"); A.armed = on; A.holdMs = 0; A.lastAt = now; A.armedAt = now; A.nextIdx = 0; A.position = on ? { item: s.presentation.live.item, slide: s.presentation.live.slide, confidence: 1, why: "Starting here", source: "you" } : null; A.undo = null; A.notice = ""; break; }
        case "auto_undo": { const A = s.presentation.autopilot; if (!A.undo) throw new Error("Nothing to undo"); s.presentation.live = { ...s.presentation.live, item: A.undo.from.item, slide: A.undo.from.slide }; A.undo = null; A.holdMs = A.holdTotal; break; }
        case "auto_resume": case "auto_continue": s.presentation.autopilot.holdMs = 0; break;
        case "auto_hold": s.presentation.autopilot.holdMs = arg?.ms ?? -1; break;
        case "pres_cast_scan": { const P = s.presentation; if (!P.outputs.some((o) => o.id === "cast1")) P.outputs.push({ id: "cast1", name: "Living room TV", kind: "cast", on: false, content: "slides", role: "lead", note: "Found on your network", address: "" }); break; }
        case "auto_sensitivity": { const A = s.presentation.autopilot; if (!(arg.event in A.sensitivity)) throw new Error("Pick lyrics, reference quotes or key points"); A.sensitivity[arg.event] = clamp(arg.value, 0, 1); break; }
        case "auto_test": {
          const A = s.presentation.autopilot, P = s.presentation; const name = String(arg?.recording ?? "").trim(); if (!name) throw new Error("Choose a recording of a past service");
          const flatN = P.playlist.reduce((n, it) => n + it.slides.length, 0); let pos = 0; const results = [];
          for (const [at, conf, why, how] of AUTO_SCRIPT) { const need = 1 - A.sensitivity[how]; const adv = conf >= need; if (adv && pos < flatN - 1) pos++; results.push({ at, confidence: conf, why, event: how, advanced: adv, to: pos }); }
          A.test = { recording: name, results, advances: results.filter((r) => r.advanced).length }; break;
        }
        case "pres_resource_add": { const n = String(arg?.name ?? ""); if (!/\.(xml|json|txt|osis|zefania|cho|opensong)$/i.test(n)) throw new Error("Add a reference or songbook file (XML, JSON or text). Nothing is bundled with SnapEye"); const P = s.presentation; P.resources.push({ id: "res" + ++seq, kind: /bible|\.xml|osis|zefania/i.test(n) ? "bible" : "songbook", name: n }); if (P.resources.at(-1).kind === "bible") P.translations.push({ id: "t" + seq, name: `${n} (your file)` }); break; }
        case "pres_resource_remove": { const P = s.presentation; const r = P.resources.find((x) => x.id === arg); P.resources = P.resources.filter((x) => x.id !== arg); if (r) P.translations = P.translations.filter((t) => !t.name.startsWith(r.name)); break; }
        case "pres_role_lead": { const R = s.presentation.roles.find((x) => x.id === arg.role); if (!R) throw new Error("No such role"); R.lead = { slides: clamp(arg.slides ?? R.lead.slides, 0, 3), lines: clamp(arg.lines ?? R.lead.lines, 0, 6) }; break; }
        case "pres_enable": { if (!s.presentation.available) throw new Error("This engine has no presentations yet"); s.presentation.enabled = arg ?? !s.presentation.enabled; break; }
        case "pres_goto": { const P = s.presentation, it = P.playlist.find((x) => x.id === arg.item); if (!it || !it.slides[arg.slide]) throw new Error("No such slide"); P.live = { item: it.id, slide: arg.slide, cleared: { text: false, media: false, props: false }, black: false }; if (P.autopilot.armed) { P.autopilot.holdMs = P.autopilot.holdTotal; P.autopilot.undo = null; } if (it.kind === "song" && !P.usage.some((u) => u.item === it.id)) P.usage.push({ item: it.id, title: it.name, at: now }); break; }
        case "pres_step": {
          const P = s.presentation, L = P.live; const flat = P.playlist.flatMap((it) => it.slides.map((_, i) => [it.id, i]));
          let k = flat.findIndex(([a, b]) => a === L.item && b === L.slide) + arg; if (L.item === null) k = arg > 0 ? 0 : flat.length - 1;
          if (k < 0 || k >= flat.length) throw new Error(k < 0 ? "That's the first slide" : "That was the last slide");
          P.live = { item: flat[k][0], slide: flat[k][1], cleared: { text: false, media: false, props: false }, black: false }; if (P.autopilot.armed) { P.autopilot.holdMs = P.autopilot.holdTotal; P.autopilot.undo = null; } break;
        }
        case "pres_clear": { const P = s.presentation; if (arg === "all") P.live.cleared = { text: true, media: true, props: true }; else if (arg === "black") P.live.black = !P.live.black; else if (arg in P.live.cleared) P.live.cleared[arg] = !P.live.cleared[arg]; else throw new Error("Clear text, media, props, all or black"); break; }
        case "pres_slide_edit": { const it = s.presentation.playlist.find((x) => x.id === arg.item); const sl = it?.slides[arg.slide]; if (!sl) throw new Error("No such slide"); sl.text = String(arg.text).slice(0, 400); break; }
        case "pres_item_remove": { const P = s.presentation; P.playlist = P.playlist.filter((x) => x.id !== arg); if (P.live.item === arg) P.live = { item: null, slide: null, cleared: { text: false, media: false, props: false }, black: false }; break; }
        case "pres_item_move": { const L = s.presentation.playlist, j = arg.index + arg.by; if (j < 0 || j >= L.length) break; [L[arg.index], L[j]] = [L[j], L[arg.index]]; break; }
        case "pres_announce_add": { const text = String(arg ?? "").trim(); if (!text) throw new Error("Type the announcement"); s.presentation.playlist.push({ id: "i" + ++seq, kind: "announce", name: text.slice(0, 40), slides: [{ id: "sl" + ++seq, text, notes: "" }] }); break; }
        case "pres_import_dismiss": s.presentation.importReport = null; break;
        case "pres_import": if (/\.(pro|pro6|probundle|proplaylist)$/i.test(String(arg?.name ?? ""))) {
          const n = String(arg.name), P = s.presentation; const text = (k) => [1, 2, 3].map((x) => ({ id: "sl" + ++seq, text: `${k} ${x}`, notes: "" }));
          P.playlist.push({ id: "i" + ++seq, kind: "song", name: n.replace(/\.\w+$/, ""), slides: text(n.replace(/\.\w+$/, "")) });
          const items = [{ severity: "Preserved", area: "Slides and text", detail: "3 slides with their text", source: n, count: 3 }, { severity: "Preserved", area: "Arrangements", detail: "Verse, chorus order kept", source: n, count: 1 }, { severity: "Approximated", area: "Fonts", detail: "Font “Proxima Nova” isn't installed; Serif used", source: n, count: 2 }, { severity: "Dropped", area: "Transitions", detail: "A custom slide transition has no equivalent", source: n, count: 1 }, { severity: "Unknown", area: "Macros", detail: "A macro was not understood and was left out", source: n, count: 1 }];
          const counts = { Preserved: 4, Approximated: 2, Dropped: 1, Unknown: 1 };
          P.importReport = { name: n, counts, items, text: items.map((i) => `${i.severity}: ${i.area}: ${i.detail} (${i.source})`).join("\n") }; break;
        } else { const n = String(arg?.name ?? ""); if (!/\.(pptx|pdf)$/i.test(n)) throw new Error("Studio imports PowerPoint (.pptx) and PDF files. Keynote and Google Slides: export to PowerPoint or PDF first"); s.presentation.playlist.push({ id: "i" + ++seq, kind: "deck", name: `${n.replace(/\.\w+$/, "")} (${n})`, slides: [1, 2, 3].map((k) => ({ id: "sl" + ++seq, text: `${n} slide ${k}`, notes: "" })) }); break; }
        case "pres_song_save": {
          const P = s.presentation, sg = arg; if (!String(sg.title || "").trim()) throw new Error("Give the song a title");
          const i = P.songs.findIndex((x) => x.id === sg.id); const rec = { id: sg.id || "song" + ++seq, title: sg.title.trim(), author: sg.author || "", ccli: sg.ccli || "", sections: sg.sections.map((x, k) => ({ id: x.id || "s" + k + ++seq, name: x.name, text: x.text })), arrangement: sg.arrangement };
          if (!rec.arrangement.every((a) => rec.sections.some((x) => x.id === a))) throw new Error("The order uses a section that doesn't exist");
          if (i >= 0) P.songs[i] = rec; else P.songs.push(rec); break;
        }
        case "pres_song_add": { const P = s.presentation, sg = P.songs.find((x) => x.id === arg); if (!sg) throw new Error("No such song"); P.playlist.push({ id: "i" + ++seq, kind: "song", name: sg.title, songId: sg.id, slides: sg.arrangement.map((a) => ({ id: "sl" + ++seq, text: sg.sections.find((x) => x.id === a).text, notes: "" })) }); break; }
        case "pres_scripture_add": { const ref = String(arg.ref || "").trim().toLowerCase(); const v = VERSES[ref]; if (!v) throw new Error(`Couldn't find "${arg.ref}" in that translation. Try a reference like Chapter 3:16 or Reading 23`); const tr = s.presentation.translations.find((x) => x.id === arg.translation); if (!tr) throw new Error("Pick a translation"); s.presentation.playlist.push({ id: "i" + ++seq, kind: "scripture", name: `${arg.ref} (${tr.id.toUpperCase()})`, slides: v.map((text) => ({ id: "sl" + ++seq, text, notes: "" })) }); break; }
        case "pres_look_apply": { if (!s.presentation.looks.some((l) => l.id === arg)) throw new Error("No such look"); s.presentation.look = arg; break; }
        case "pres_look_save": { const P = s.presentation, n = String(arg.name || "").trim(); if (!n) throw new Error("Name the look"); P.looks.push({ id: "l" + ++seq, name: n, font: arg.font, bg: arg.bg, color: arg.color }); P.look = P.looks.at(-1).id; break; }
        case "pres_output": { const o = s.presentation.outputs.find((x) => x.id === arg.id); if (!o) throw new Error("No such output"); if ("on" in arg) o.on = !!arg.on; if (arg.content) { if (!["slides", "stage", "key"].includes(arg.content)) throw new Error("Pick slides, stage or key"); o.content = arg.content; } if (arg.role) { if (!s.presentation.roles.some((r) => r.id === arg.role)) throw new Error("No such role"); o.role = arg.role; } break; }
        case "pres_identify": { const o = s.presentation.outputs.find((x) => x.id === arg); if (!o) throw new Error("No such output"); if (!["display"].includes(o.kind)) throw new Error("Only screens can show their number"); o.identify = true; break; }
        case "pres_identify_stop": { for (const o of s.presentation.outputs) o.identify = false; break; }
        case "pres_stage_set": { const els = arg.elements; if (!Array.isArray(els) || els.some((e) => !Array.isArray(e.rect) || e.rect.length !== 4)) throw new Error("A stage element needs a position"); const R = s.presentation.roles.find((x) => x.id === arg.role); if (!R) throw new Error("No such role"); R.elements = els.map((e) => ({ id: e.id, kind: e.kind, rect: e.rect.map((v) => clamp(v, 0, 1)) })); break; }
        case "pres_program": { const P = s.presentation; if (arg.on !== undefined) P.program.on = !!arg.on; if (arg.mode) { if (!["full", "lower", "luma"].includes(arg.mode)) throw new Error("Pick full screen, lower third or luma key"); P.program.mode = arg.mode; } break; }
        case "pres_trigger": { const tr = s.presentation.triggers.find((x) => x.id === arg); if (!tr) throw new Error("No such trigger"); return api.press("pres_goto", { item: tr.item, slide: tr.slide }); }
        case "pres_countdown": { const sec = +arg; if (!(sec > 0)) { s.presentation.countdown = null; break; } s.presentation.countdown = { endsAt: now + sec * 1000 }; break; }
        case "layout_ms": s.layout.ms = clamp(arg, 0, 3000); break;
        case "layout_easing": if (!["linear", "ease_in_out", "ease_out"].includes(arg)) throw new Error("Pick linear, ease in-out or ease out"); s.layout.easing = arg; break;
        case "layout_clear": s.layout.active = null; s.layout.changedAt = now; break;
        case "layout_save": {
          const n = String(arg.name || "").trim(); if (!n) throw new Error("Name the layout");
          if (!Array.isArray(arg.tiles) || !arg.tiles.length) throw new Error("A layout needs at least one tile");
          const slots = arg.tiles.map((x) => x.slot); if (new Set(slots).size !== slots.length) throw new Error("Each slot can be used once");
          const tiles = arg.tiles.map((x, i) => ({ slot: x.slot, z: x.z ?? i, rect: { x: clamp(x.rect.x, 0, 1), y: clamp(x.rect.y, 0, 1), w: clamp(x.rect.w, 0.02, 1), h: clamp(x.rect.h, 0.02, 1) }, style: { ...ST(), ...x.style } }));
          const ex = arg.id && s.layouts.find((l) => l.id === arg.id && l.custom);
          if (ex) { ex.name = n; ex.tiles = tiles; } else s.layouts.push({ id: "custom" + ++seq, name: n, custom: true, tiles });
          break;
        }
        case "layout_delete": { const l = s.layouts.find((x) => x.id === arg); if (!l) throw new Error("No such layout"); if (!l.custom) throw new Error("Built-in layouts can't be deleted"); s.layouts = s.layouts.filter((x) => x.id !== arg); if (s.layout.active === arg) s.layout.active = null; break; }
        case "layout_assign": { const sl = s.sceneLayouts[arg.scene] ??= { layout: null, slots: {} }; if (arg.source) { if (!s.sources.some((x) => x.id === arg.source)) throw new Error("No such source"); sl.slots[arg.slot] = arg.source; } else delete sl.slots[arg.slot]; break; }
        case "auto_layout": { const AL = s.autoLayout; AL.armed = arg ?? !AL.armed; AL.overridden = false; AL.lastAt = now - 3000; break; }
        case "auto_layout_resume": s.autoLayout.overridden = false; break;
        case "cue_layout": { if (arg.layout && !s.layouts.some((l) => l.id === arg.layout)) throw new Error("No such layout"); cueAct(arg.index, "layout", arg.layout ? { type: "layout", layout: arg.layout } : null); break; }
        case "vcam_on": { const V = s.vcam; if (!V.available) throw new Error("A virtual camera isn't possible on this system"); V.enabled = arg ?? !V.enabled; V.state = V.enabled ? "serving" : "off"; break; }
        case "vcam_source": { const V = s.vcam; if (!["program", "preview", "layout", "slides"].includes(arg.source)) throw new Error("Pick program, preview, a layout or slides only"); if (arg.source === "layout") { if (!s.layouts.some((l) => l.id === arg.layout)) throw new Error("Pick a saved layout"); V.layout = arg.layout; } V.source = arg.source; break; }
        case "vcam_format": { const V = s.vcam; if (!V.formats.some(([k]) => k === arg)) throw new Error("That size isn't offered"); V.format = arg; break; }
        case "vcam_mirror": s.vcam.mirror = arg ?? !s.vcam.mirror; break;
        case "vcam_flip": s.vcam.flip = arg ?? !s.vcam.flip; break;
        case "vmic_on": { const m = s.vcam.mic; if (m.mode !== "switch") throw new Error("On this system the microphone goes through a virtual audio cable you install"); m.on = arg ?? !m.on; break; }
        case "vcam_demo_cable": s.vcam.mic.cable = arg ? { found: true, name: "Virtual Cable Input" } : { found: false, name: null }; break;
        case "vcam_demo_os": { const V = s.vcam; V.os = arg; V.mic = arg === "linux" ? { mode: "switch", on: false, guidance: "" } : { mode: "cable", on: false, cable: { found: false, name: null }, guidance: V.mic.guidance }; V.available = arg !== "phone"; V.capabilityText = arg === "phone" ? "A phone or browser can't offer a camera to other programs." : arg === "macos" ? "Your computer needs a one-time approval of the SnapEye camera extension." : V.capabilityText; V.approval = arg === "macos"; break; }
        // Test hook: sentences as the real engine words them today, names included (crates studio-video,
        // studio-io, studio-vcam, studio-slides, studio-slides-out). The page must show each one neutrally (neutral.js).
        case "neutral_demo": {
          const P = s.presentation, cast = P.outputs.find((o) => o.kind === "cast");
          if (cast) { cast.note = "Verified Chromecast"; cast.problem = "Chromecast Nursery: the screen stopped answering"; }
          const items = [
            { severity: "Approximated", area: "Diagrams", detail: "slide 2: SmartArt is drawn from the picture of it PowerPoint saved (shapes and text, not editable as a diagram)", source: "talk.pptx", count: 1 },
            { severity: "Approximated", area: "Diagrams", detail: "slide 3: SmartArt (Cycle layout) is redrawn from its text and structure; PowerPoint's exact spacing, shapes and colours are not carried", source: "talk.pptx", count: 1 },
            { severity: "Approximated", area: "Tables", detail: "slide 4: the table uses a built-in PowerPoint style that is rebuilt from its known recipe; explicit cell fills, borders and text are exact", source: "talk.pptx", count: 1 },
            { severity: "Dropped", area: "Diagrams", detail: "slide 5: SmartArt diagram is not drawn by the editable import (use the flattened import for this slide)", source: "talk.pptx", count: 1 },
          ];
          P.importReport = { name: "talk.pptx", counts: { Preserved: 0, Approximated: 3, Dropped: 1, Unknown: 0 }, items, text: "" };
          if (s.phone) s.phone.error = "This computer cannot show a phone's or browser's picture yet: it needs the system's H.264 decoder (Media Foundation on Windows, GStreamer on Linux and Mac).";
          if (s.media) s.media.clips.unshift({ id: "clipnd", name: "no-decoder.mp4", path: "no-decoder.mp4", durationMs: 8000, hasVideo: true, hasAudio: true, width: 1920, height: 1080, thumb: "", sceneId: null, state: "idle", positionMs: 0, loop: false, volume: 1, playOnTake: false, onEnd: "hold", preparing: false, readyAt: 0,
            error: "Windows has no decoder for the video in this file. H.264 is part of Windows (on an N edition, add the Media Feature Pack in Settings, Apps, Optional features); HEVC, AV1 and VP9 need their video extensions from the Microsoft Store." });
          break;
        }
        case "wizard_pick": s.wizard.picked = arg; break;
        case "wizard_layout": s.wizard.layout = arg; break;
        case "wizard_done": s.wizard.done = true; break;
        case "dismiss_notice": s.notices = s.notices.filter((n) => n.id !== arg); break;
        default:
          if (id.startsWith("layout:")) { const lid = id.slice(7); if (!s.layouts.some((l) => l.id === lid)) throw new Error(`no layout '${lid}'`); s.layout.active = lid; s.layout.changedAt = now; s.layout.progress = s.layout.ms > 0 ? 0 : null; if (s.autoLayout.armed) s.autoLayout.overridden = true; break; }
          if (id.startsWith("opt:")) { const k = id.slice(4); if (k === "transition_ms") s.transition.ms = clamp(arg, 0, 5000); else if (k === "layout_ms") s.layout.ms = clamp(arg, 0, 3000); else if (k === "layout_easing") return api.press("layout_easing", arg); else throw new Error(`no option '${k}'`); break; }
          throw new Error(`no control called '${id}'`);
      }
      emit();
    },
  };
  function camOf(a) { const c = s.cameras.find((x) => x.id === a.id); if (!c) throw new Error("No such camera"); return c; }
  function resolveMatch() { if (!s.match.locked) return; const ref = s.cameras.find((c) => c.id === s.match.reference); for (const c of s.cameras) if (c.id !== ref.id && s.match.corr[c.id]) { const a = lookOf(c), b = lookOf(ref); s.match.corr[c.id] = { luma: b.luma - a.luma, warm: b.warm - a.warm, sat: b.sat - a.sat }; } }
  function cl(a) { const c = s.cleanup[a.id]; if (!c) throw new Error(`no channel '${a.id}'`); return c; }
  function layerOf(a) { const L = sceneOf(a.scene)?.layers[a.index]; if (!L) throw new Error("no such layer"); return L; }
  function anyTitle(id) { const o = s.overlays.items.find((x) => x.id === id) ?? s.designer?.designs.find((x) => x.id === id); if (!o) throw new Error(`no overlay '${id}'`); return o; }
  function overlay(id) { const o = s.overlays.items.find((x) => x.id === id); if (!o) throw new Error(`no overlay '${id}'`); return o; }
  function design(id) { const o = s.designer.designs.find((x) => x.id === id); if (!o) throw new Error(`no title '${id}'`); return o; }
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
    return `<?xml version="1.0" encoding="UTF-8"?>\n<fcpxml version="1.10"><library><event name="SnapEye Studio"><project name="Show"><sequence><spine>\n${ev.map((e, i) => `  <clip name="${e.scene}" offset="${e.at}ms" duration="${(ev[i + 1]?.at ?? s.edit.duration) - e.at}ms"/>`).join("\n")}\n</spine></sequence></project></event></library></fcpxml>`;
  }
  const tc = (ms) => { const f = Math.floor((ms % 1000) / 33.3333), t = Math.floor(ms / 1000); return [Math.floor(t / 3600), Math.floor(t / 60) % 60, t % 60, f].map((n) => String(n).padStart(2, "0")).join(":"); };
  api.tick(0);
  api.colors = Object.fromEntries(SRC.map((x) => [x.id, x.color]));
  return api;
}
const clamp = (v, a, b) => Math.min(b, Math.max(a, +v));
