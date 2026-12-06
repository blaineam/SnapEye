// Pure helpers for the browser client. No DOM, so they are tested with plain Node (web-tests/).

const pad = (n) => String(n).padStart(2, "0");

/** "SnapEye 2026-12-02 at 14.03.09.png": the same names the Windows app uses. */
export function fileName(date, ext) {
  const d = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  const t = `${pad(date.getHours())}.${pad(date.getMinutes())}.${pad(date.getSeconds())}`;
  return `SnapEye ${d} at ${t}.${ext}`;
}

/** A name that is not already taken: "SnapEye ... .png", then "SnapEye ... 2.png", and so on. */
export function uniqueName(name, taken) {
  if (!taken.has(name)) return name;
  const dot = name.lastIndexOf(".");
  const [stem, ext] = [name.slice(0, dot), name.slice(dot)];
  for (let n = 2; ; n++) if (!taken.has(`${stem} ${n}${ext}`)) return `${stem} ${n}${ext}`;
}

const even = (n) => Math.max(2, Math.round(n / 2) * 2);

/** Where the webcam goes on a frame: a corner, `fraction` of the width, 2% margin, even sizes. */
export function overlayRect(frameW, frameH, corner, fraction, camAspect = 16 / 9) {
  const w = even(frameW * fraction);
  const h = even(w / camAspect);
  const m = Math.round(Math.min(frameW, frameH) * 0.02);
  const x = corner.endsWith("left") ? m : frameW - w - m;
  const y = corner.startsWith("top") ? m : frameH - h - m;
  return { x: Math.max(0, x), y: Math.max(0, y), w, h };
}

/**
 * A drag on a picture shown at `shown` size, as a rectangle in the picture's own pixels.
 * Clamped to the picture; null if it is too small to mean anything.
 */
export function cropRect(a, b, shown, actual) {
  const sx = actual.w / shown.w;
  const sy = actual.h / shown.h;
  const clamp = (v, hi) => Math.min(Math.max(v, 0), hi);
  const x0 = clamp(Math.min(a.x, b.x), shown.w);
  const y0 = clamp(Math.min(a.y, b.y), shown.h);
  const x1 = clamp(Math.max(a.x, b.x), shown.w);
  const y1 = clamp(Math.max(a.y, b.y), shown.h);
  const r = { x: Math.round(x0 * sx), y: Math.round(y0 * sy), w: Math.round((x1 - x0) * sx), h: Math.round((y1 - y0) * sy) };
  return r.w < 4 || r.h < 4 ? null : r;
}

const MIME_PREFERENCE = [
  ["video/mp4;codecs=avc1,mp4a.40.2", "mp4"],
  ["video/mp4", "mp4"],
  ["video/webm;codecs=vp9,opus", "webm"],
  ["video/webm;codecs=vp8,opus", "webm"],
  ["video/webm", "webm"],
];

/** The best recording format this browser can write: MP4 where it can, otherwise WebM. */
export function pickMime(isSupported) {
  for (const [mime, ext] of MIME_PREFERENCE) if (isSupported(mime)) return { mime, ext };
  return null;
}

/** 0:07, 12:03, 1:02:03 */
export function clock(seconds) {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return h ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

/**
 * Puts a message into a status line. A message of several sentences becomes one element per
 * sentence, so each sentence is translated on its own (messages are built from parts, e.g. an
 * error plus "Recording without it."). The words, read as a whole, are unchanged.
 */
export function setNote(el, text) {
  const parts = String(text || "").split(/(?<=[.!?])\s+/).filter(Boolean);
  if (parts.length < 2) { el.textContent = text || ""; return; }
  const doc = el.ownerDocument;
  el.replaceChildren(...parts.flatMap((p, i) => { const s = doc.createElement("span"); s.textContent = p; return i ? [doc.createTextNode(" "), s] : [s]; }));
}

/** A plain-words message for the errors the browser's capture and camera calls throw. */
export function friendlyError(e, what) {
  const name = e && e.name;
  if (name === "NotAllowedError" || name === "SecurityError") return `Permission for the ${what} was refused. Allow it and try again.`;
  if (name === "NotFoundError" || name === "OverconstrainedError") return `No ${what} was found on this device.`;
  if (name === "NotReadableError") return `The ${what} is busy in another program.`;
  if (name === "AbortError") return `The ${what} could not be started.`;
  return `The ${what} failed: ${(e && e.message) || e}`;
}

/**
 * What this browser can do. Features are opportunistic: each client offers whatever its platform
 * allows and hides the rest, so the same page is useful on a desktop, a tablet and a phone.
 * `win` is the window (or a stand-in for tests).
 */
export function detectCapabilities(win) {
  const md = win.navigator && win.navigator.mediaDevices;
  const rec = typeof win.MediaRecorder !== "undefined";
  const mime = rec ? pickMime((m) => win.MediaRecorder.isTypeSupported(m)) : null;
  const canvas = !!(win.document && win.document.createElement);
  return {
    screen: !!(md && md.getDisplayMedia),
    camera: !!(md && md.getUserMedia),            // webcam and microphone
    record: rec && !!mime,
    mp4: !!mime && mime.ext === "mp4",
    clipboardImage: !!(win.navigator && win.navigator.clipboard && win.navigator.clipboard.write && win.ClipboardItem),
    audioMix: typeof win.AudioContext !== "undefined",
    rtc: typeof win.RTCPeerConnection !== "undefined",   // a phone can be a camera
    canvas,
    secure: win.isSecureContext !== false,        // capture needs https or localhost
  };
}
