// The two engines a SnapEye page can talk to. Both have the same shape, so one page works for both:
//
//   engine.state()            -> { title, status, live, controls[], options[], items[], preview }
//   engine.press(id, arg)     -> Promise
//   engine.setOption(id, v)   -> Promise
//   engine.subscribe(fn)      -> unsubscribe; fn is called whenever the state changes
//
// The local engine captures in this browser. The remote engine drives SnapEye running elsewhere
// (the Windows app serves this same interface).

import { createHostLink } from "./phone.js";
import { clock, cropRect, detectCapabilities, fileName, friendlyError, overlayRect, pickMime, uniqueName } from "./lib.js";

const DEFAULTS = {
  format: "png",
  system_audio: true,
  microphone: false,
  mic_cleanup: true,
  webcam: false,
  corner: "bottom_right",
  size: 20,
  mirror: true,
  separate_file: false,
  fps: 30,
  phone_camera: false,
  phone_mic: true,
  phone_stun: false,
};

// Each option lists what it needs; it is shown only when this browser has it.
const OPTIONS = (o, cap) => [
  { id: "format", label: "Picture format", type: "select", value: o.format, choices: [["png", "PNG"], ["jpeg", "JPEG"], ["webp", "WebP"]], needs: ["screen"] },
  { id: "system_audio", label: "Record sound from the screen", hint: "Where the browser offers it (Chromium, for a tab or the whole screen)", type: "toggle", value: o.system_audio, needs: ["screen", "record"] },
  { id: "microphone", label: "Record the microphone", type: "toggle", value: o.microphone, needs: ["camera", "record"] },
  { id: "mic_cleanup", label: "Clean up the microphone", hint: "The browser's own noise reduction, echo cancelling and level control. Applied on this device, nothing is uploaded.", type: "toggle", value: o.mic_cleanup, needs: ["camera", "record"] },
  { id: "webcam", label: "Show the webcam in the recording", type: "toggle", value: o.webcam, needs: ["screen", "camera", "record", "canvas"] },
  { id: "corner", label: "Webcam corner", type: "select", value: o.corner, choices: [["bottom_right", "Bottom right"], ["bottom_left", "Bottom left"], ["top_right", "Top right"], ["top_left", "Top left"]], needs: ["screen", "camera", "record", "canvas"] },
  { id: "size", label: "Webcam size", type: "range", value: o.size, min: 10, max: 40, needs: ["screen", "camera", "record", "canvas"] },
  { id: "mirror", label: "Mirror the webcam", type: "toggle", value: o.mirror, needs: ["screen", "camera", "record", "canvas"] },
  { id: "separate_file", label: "Also save the camera's own video", hint: "Full resolution, in a separate file", type: "toggle", value: o.separate_file, needs: ["screen", "camera", "record"] },
  { id: "phone_camera", label: "Use the phone as the webcam", hint: "When a phone is connected", type: "toggle", value: o.phone_camera, needs: ["rtc", "record"] },
  { id: "phone_mic", label: "Use the phone's microphone", hint: "When a phone is connected", type: "toggle", value: o.phone_mic, needs: ["rtc", "record"] },
  { id: "phone_stun", label: "Let a phone connect from another network", hint: "Asks a public server (Google's) for your address. Off keeps everything on your own network.", type: "toggle", value: o.phone_stun, needs: ["rtc"] },
  { id: "fps", label: "Frame rate", type: "select", value: String(o.fps), choices: [["24", "24"], ["30", "30"], ["60", "60"]], needs: ["screen", "record"] },
]
  .filter((x) => x.needs.every((k) => cap[k]))
  .map(({ needs, ...x }) => x)
  .concat(cap.record && !cap.mp4 ? [{ id: "_note", label: "This browser saves recordings as WebM.", type: "note" }] : []);

/** Why a feature is missing, in plain words, for the status line. */
const MISSING = (cap) =>
  !cap.secure ? "Capture needs a secure page (https or localhost)."
  : !cap.screen && !cap.camera ? "This browser can't capture the screen or the camera."
  : !cap.screen ? "This browser can't capture the screen (most phone browsers can't). Camera features still work."
  : "";

/** Microphone settings: the browser's own clean-up (noise, echo, level) on, or the raw signal. */
export const micConstraints = (cleanup) => ({ echoCancellation: !!cleanup, noiseSuppression: !!cleanup, autoGainControl: !!cleanup });

/** A timer that keeps ticking when the tab is in the background (page timers are slowed there). */
function makeTicker(win, ms, fn) {
  try {
    const src = `let t;onmessage=e=>{clearInterval(t);if(e.data)t=setInterval(()=>postMessage(0),e.data)}`;
    const url = win.URL.createObjectURL(new win.Blob([src], { type: "text/javascript" }));
    const w = new win.Worker(url);
    w.onmessage = fn;
    w.postMessage(ms);
    return () => { w.postMessage(0); w.terminate(); win.URL.revokeObjectURL(url); };
  } catch {
    const t = win.setInterval(fn, ms);
    return () => win.clearInterval(t);
  }
}

export function createLocalEngine(win = window) {
  const doc = win.document;
  const md = win.navigator.mediaDevices;
  const opts = { ...DEFAULTS };
  const cap = detectCapabilities(win);
  const listeners = new Set();
  const names = new Set();
  const items = [];
  let message = "";
  let pending = null;       // a screenshot waiting to be saved: { canvas, url }
  let rec = null;           // the recording in progress
  let tick = null;          // updates the clock while recording
  let phone = null;         // the phone camera link, made when asked for
  let phoneUrl = "";
  const phoneLink = () => (phone ||= createHostLink(win, { stun: opts.phone_stun }));
  const supports = (m) => typeof win.MediaRecorder !== "undefined" && win.MediaRecorder.isTypeSupported(m);
  const format = () => pickMime(supports);

  const emit = () => listeners.forEach((fn) => fn());
  const say = (m) => { message = m; emit(); };

  function addItem(blob, name, kind) {
    const n = uniqueName(name, names);
    names.add(n);
    items.unshift({ name: n, url: win.URL.createObjectURL(blob), kind, size: blob.size });
    emit();
  }

  function video(stream) {
    const v = doc.createElement("video");
    v.muted = true; v.playsInline = true; v.srcObject = stream;
    return v.play().then(() => v).catch(() => v);
  }
  const once = (target, ev) => new Promise((r) => target.addEventListener(ev, r, { once: true }));

  async function share(audio) {
    if (!md || !md.getDisplayMedia) throw Object.assign(new Error("This browser cannot capture the screen."), { name: "NotFoundError" });
    return md.getDisplayMedia({ video: { frameRate: { ideal: Number(opts.fps) } }, audio });
  }

  // ---- screenshots
  async function screenshot() {
    discard();
    let stream;
    try { stream = await share(false); } catch (e) { return say(friendlyError(e, "screen capture")); }
    try {
      const v = await video(stream);
      if (!v.videoWidth) await Promise.race([once(v, "loadeddata"), new Promise((r) => win.setTimeout(r, 8000))]);
      if (!v.videoWidth) return say("The screen didn't produce a picture. Try again.");
      await new Promise((r) => win.requestAnimationFrame(() => r()));   // a first real frame
      const c = doc.createElement("canvas");
      c.width = v.videoWidth; c.height = v.videoHeight;
      c.getContext("2d").drawImage(v, 0, 0);
      pending = { canvas: c, url: null };
      pending.url = await toUrl(c);
      say("");
    } finally { stream.getTracks().forEach((t) => t.stop()); }
  }

  const MIME = { png: "image/png", jpeg: "image/jpeg", webp: "image/webp" };
  const toBlob = (canvas, fmt = opts.format) => new Promise((res, rej) => canvas.toBlob((b) => (b ? res(b) : rej(new Error("could not encode the picture"))), MIME[fmt], 0.92));
  async function toUrl(canvas) { return win.URL.createObjectURL(await toBlob(canvas, "png")); }

  function discard() {
    if (pending) win.URL.revokeObjectURL(pending.url);
    pending = null;
  }

  function crop(r) {
    if (!pending || !r) return;
    const c = doc.createElement("canvas");
    c.width = r.w; c.height = r.h;
    c.getContext("2d").drawImage(pending.canvas, r.x, r.y, r.w, r.h, 0, 0, r.w, r.h);
    discard();
    pending = { canvas: c, url: null };
    return toUrl(c).then((u) => { pending.url = u; emit(); });
  }

  async function savePending() {
    if (!pending) return;
    const blob = await toBlob(pending.canvas);
    const ext = opts.format === "jpeg" ? "jpg" : opts.format;
    addItem(blob, fileName(new Date(), ext), "image");
    download(items[0]);
    discard();
    say("Saved.");
  }

  async function copyPending() {
    if (!pending) return;
    try {
      const blob = await toBlob(pending.canvas, "png");
      await win.navigator.clipboard.write([new win.ClipboardItem({ "image/png": blob })]);
      say("Copied to the clipboard.");
    } catch (e) { say(friendlyError(e, "clipboard")); }
  }

  function download(item) {
    const a = doc.createElement("a");
    a.href = item.url; a.download = item.name;
    doc.body.appendChild(a); a.click(); a.remove();
  }

  // ---- recording
  async function start() {
    discard();
    const f = format();
    if (!f) return say("This browser cannot record video.");
    const streams = [];
    const stopAll = () => streams.forEach((s) => s.getTracks().forEach((t) => t.stop()));
    try {
      let display, cam = null, mic = null;
      try { display = await share(opts.system_audio); streams.push(display); } catch (e) { return say(friendlyError(e, "screen capture")); }
      const phoneOn = phone && phone.status === "connected" && phone.stream;
      if ((opts.webcam || opts.separate_file) && phoneOn && opts.phone_camera && phone.stream.getVideoTracks().length) {
        cam = new win.MediaStream(phone.stream.getVideoTracks());       // not in `streams`: the phone stays connected
      } else if (opts.webcam || opts.separate_file) {
        try { cam = await md.getUserMedia({ video: { width: { ideal: 1920 }, height: { ideal: 1080 } } }); streams.push(cam); }
        catch (e) { say(friendlyError(e, "webcam") + " Recording without it."); }
      }
      if (opts.microphone && phoneOn && opts.phone_mic && phone.stream.getAudioTracks().length) {
        mic = new win.MediaStream(phone.stream.getAudioTracks());
      } else if (opts.microphone) {
        try { mic = await md.getUserMedia({ audio: micConstraints(opts.mic_cleanup) }); streams.push(mic); }
        catch (e) { say(friendlyError(e, "microphone") + " Recording without it."); }
      }

      // Sound: the screen's and the microphone's, mixed onto one track.
      const audioIn = [...display.getAudioTracks(), ...(mic ? mic.getAudioTracks() : [])];
      let actx = null, audioTrack = null;
      if (audioIn.length) {
        actx = new win.AudioContext();
        const dest = actx.createMediaStreamDestination();
        audioIn.forEach((t) => actx.createMediaStreamSource(new win.MediaStream([t])).connect(dest));
        audioTrack = dest.stream.getAudioTracks()[0];
      }

      // Picture: the screen as it is, or drawn with the webcam on top.
      const vtrack = display.getVideoTracks()[0];
      const screenV = await video(new win.MediaStream([vtrack]));
      if (!screenV.videoWidth) await once(screenV, "loadeddata");
      let outTrack = vtrack, stopDraw = null;
      const overlay = opts.webcam && cam;
      if (overlay) {
        const camV = await video(new win.MediaStream(cam.getVideoTracks()));
        if (!camV.videoWidth) await once(camV, "loadeddata");
        const canvas = doc.createElement("canvas");
        canvas.width = screenV.videoWidth; canvas.height = screenV.videoHeight;
        const g = canvas.getContext("2d");
        const rect = () => overlayRect(canvas.width, canvas.height, opts.corner, opts.size / 100, camV.videoWidth / camV.videoHeight);
        const draw = () => {
          if (canvas.width !== screenV.videoWidth && screenV.videoWidth) { canvas.width = screenV.videoWidth; canvas.height = screenV.videoHeight; }
          g.drawImage(screenV, 0, 0, canvas.width, canvas.height);
          const r = rect();
          if (opts.mirror) { g.save(); g.translate(r.x + r.w, r.y); g.scale(-1, 1); g.drawImage(camV, 0, 0, r.w, r.h); g.restore(); }
          else g.drawImage(camV, r.x, r.y, r.w, r.h);
        };
        draw();
        stopDraw = makeTicker(win, Math.round(1000 / Number(opts.fps)), draw);
        outTrack = canvas.captureStream(Number(opts.fps)).getVideoTracks()[0];
      }

      const out = new win.MediaStream([outTrack, ...(audioTrack ? [audioTrack] : [])]);
      const chunks = [];
      const recorder = new win.MediaRecorder(out, { mimeType: f.mime, videoBitsPerSecond: 8_000_000 });
      recorder.ondataavailable = (e) => e.data && e.data.size && chunks.push(e.data);

      let camRec = null;
      const camChunks = [];
      if (opts.separate_file && cam) {
        const camStream = new win.MediaStream([...cam.getVideoTracks(), ...(mic ? mic.getAudioTracks().map((t) => t.clone()) : [])]);
        camRec = new win.MediaRecorder(camStream, { mimeType: f.mime, videoBitsPerSecond: 12_000_000 });
        camRec.ondataavailable = (e) => e.data && e.data.size && camChunks.push(e.data);
      }

      rec = { recorder, camRec, chunks, camChunks, ext: f.ext, mime: f.mime, started: Date.now(), cleanup: () => { stopDraw && stopDraw(); stopAll(); actx && actx.close(); } };
      // The user can end it from the browser's own "Stop sharing" bar.
      vtrack.addEventListener("ended", () => stop());
      recorder.start(1000);
      camRec && camRec.start(1000);
      tick = win.setInterval(emit, 500);
      say("");
    } catch (e) {
      stopAll();
      say(friendlyError(e, "recording"));
    }
  }

  async function stop() {
    if (!rec) return;
    const r = rec;
    rec = null;
    win.clearInterval(tick);
    const done = (x) => (x && x.state !== "inactive" ? new Promise((res) => { x.onstop = res; x.stop(); }) : Promise.resolve());
    await Promise.all([done(r.recorder), done(r.camRec)]);
    r.cleanup();
    const stamp = new Date();
    addItem(new win.Blob(r.chunks, { type: r.mime }), fileName(stamp, r.ext), "video");
    download(items[0]);
    if (r.camRec) {
      const name = fileName(stamp, r.ext).replace(/\.(\w+)$/, " webcam.$1");
      addItem(new win.Blob(r.camChunks, { type: r.mime }), name, "video");
      download(items[0]);
    }
    say("Saved.");
  }

  const press = async (id, arg) => {
    switch (id) {
      case "screenshot": return screenshot();
      case "record": return rec ? stop() : start();
      case "save": return savePending();
      case "copy": return copyPending();
      case "crop": return crop(arg);
      case "discard": discard(); return say("");
      case "phone-connect": {
        if (!cap.rtc) return say("This browser can't connect a phone.");
        if (phone && phone.status !== "idle") phone.close();
        phone = null; phoneLink().subscribe(emit);
        const code = await phone.offer();
        phoneUrl = new URL("camera/", win.location.href).href + "#o=" + encodeURIComponent(code);
        return emit();
      }
      case "phone-answer":
        try { await phoneLink().answer(arg); say(""); } catch (e) { say(e.message || String(e)); }
        return;
      case "phone-disconnect": if (phone) phone.close(); phoneUrl = ""; return emit();
      case "download": { const it = items.find((i) => i.name === arg); if (it) download(it); return; }
      default: throw new Error(`there is no button called ${id}`);
    }
  };

  return {
    canOptions: true,
    subscribe(fn) { listeners.add(fn); return () => listeners.delete(fn); },
    state() {
      const recording = !!rec;
      const secs = recording ? (Date.now() - rec.started) / 1000 : 0;
      const canCapture = cap.screen && cap.secure;
      const controls = pending
        ? [{ id: "save", label: "Save", primary: true }, ...(cap.clipboardImage ? [{ id: "copy", label: "Copy" }] : []), { id: "discard", label: "Discard" }]
        : [
            ...(canCapture ? [{ id: "screenshot", label: "Take a screenshot", primary: true, disabled: recording }] : []),
            ...(canCapture && cap.record ? [{ id: "record", label: recording ? "Stop recording" : "Start recording", active: recording }] : []),
          ];
      const phase = recording ? "recording" : pending ? "review" : controls.length ? "idle" : "unsupported";
      return {
        title: "SnapEye",
        status: message || (!controls.length ? MISSING(cap) : recording ? `Recording ${clock(secs)}` : pending ? "Drag on the picture to crop it" : "Ready"),
        message,
        phase,
        elapsed: secs,
        live: recording,
        locked: recording,
        controls,
        options: OPTIONS(opts, cap),
        capabilities: cap,
        unsupported: phase === "unsupported" ? MISSING(cap) : "",
        phone: cap.rtc ? { status: phone ? phone.status : "idle", url: phone && phone.status !== "idle" ? phoneUrl : "", stream: phone && phone.status === "connected" ? phone.stream : null } : null,
        items: items.slice(),
        preview: pending ? { url: pending.url, width: pending.canvas.width, height: pending.canvas.height } : null,
      };
    },
    press,
    async setOption(id, value) {
      if (!(id in opts)) throw new Error(`no option ${id}`);
      opts[id] = typeof DEFAULTS[id] === "boolean" ? !!value : typeof DEFAULTS[id] === "number" ? Number(value) : value;
      emit();
    },
    cropFromDrag(a, b, shown) { if (pending) return crop(cropRect(a, b, shown, { w: pending.canvas.width, h: pending.canvas.height })); },
  };
}

/** SnapEye running somewhere else (the Windows app's phone remote): same shape, over HTTP. */
export function createRemoteEngine(base = "", fetchFn = (...a) => fetch(...a)) {
  const listeners = new Set();
  let current = { title: "SnapEye", status: "Connecting...", live: false, controls: [], options: [], items: [], preview: null };
  const get = async () => {
    try {
      const r = await fetchFn(`${base}/api/state`, { cache: "no-store" });
      current = r.status === 401 ? { ...current, status: "Not paired. Scan the code in SnapEye's settings again.", controls: [] } : { options: [], items: [], preview: null, ...(await r.json()) };
    } catch { current = { ...current, status: "Can't reach SnapEye", controls: [] }; }
    listeners.forEach((fn) => fn());
  };
  get();
  const timer = setInterval(get, 1000);
  return {
    canOptions: false,
    stop() { clearInterval(timer); },
    subscribe(fn) { listeners.add(fn); return () => listeners.delete(fn); },
    state: () => current,
    async press(id, arg) {
      const r = await fetchFn(`${base}/api/press`, { method: "POST", headers: { "X-SnapEye": "1", "Content-Type": "application/json" }, body: JSON.stringify({ id, arg }) });
      const j = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(j.error || "That didn't work.");
      return get();
    },
    async setOption() { throw new Error("options are set in SnapEye itself"); },
  };
}
