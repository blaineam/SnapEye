import "../i18n/boot.js";   // the person's language, loaded before anything is drawn
import { answerOffer } from "../phone.js";
import { friendlyError, setNote } from "../lib.js";

const $ = (id) => document.getElementById(id);
const say = (m, phase) => {
  setNote($("note"), m);
  if (phase) { $("pill").dataset.phase = phase; $("pill-text").textContent = { idle: "Not started", review: "Waiting", connected: "Connected", unsupported: "Unavailable" }[phase]; }
};
const fromHash = () => decodeURIComponent((location.hash.match(/[#&]o=([^&]+)/) || [])[1] || "");
let offerCode = fromHash();

let stream = null, link = null, facing = "user", wake = null, scanning = null;
const canCamera = !!(navigator.mediaDevices && navigator.mediaDevices.getUserMedia && window.RTCPeerConnection);

// A pairing code has the shape SnapEye writes: 0 or 1, then URL-safe base64. A link from SnapEye
// (".../camera/#o=<code>") is accepted too, so a scanned or pasted link works.
export function codeFrom(text) {
  const t = String(text || "").trim();
  const m = t.match(/[#&]o=([^&\s]+)/);
  const c = decodeURIComponent(m ? m[1] : t).replace(/\s+/g, "");
  return /^[01][A-Za-z0-9_-]{20,}$/.test(c) ? c : "";
}

function ready() {
  const ok = !!offerCode && canCamera;
  $("start").disabled = !ok;
  $("pair").hidden = !!offerCode || !canCamera || !!link;
  if (!canCamera) say("This browser can't use the camera here.", "unsupported");
  else if (!offerCode && !link) say("Paste the code from SnapEye on your computer, or scan it.", "idle");
  else if (!link) say("Ready. Start the camera.", "idle");
}
ready();

async function camera() {
  if (stream) stream.getTracks().forEach((t) => t.stop());
  stream = await navigator.mediaDevices.getUserMedia({
    video: { facingMode: facing, width: { ideal: 1920 }, height: { ideal: 1080 } },
    audio: { echoCancellation: false, noiseSuppression: false },
  });
  $("preview").srcObject = stream;
}

// ---- pairing: paste or scan
$("pair-use").onclick = () => {
  const c = codeFrom($("pair-code").value);
  if (!c) return say("That doesn't look like a SnapEye code. Copy the whole code from SnapEye on your computer.");
  offerCode = c; ready();
};
$("pair-code").addEventListener("input", () => { const c = codeFrom($("pair-code").value); if (c && c.length > 100) { offerCode = c; ready(); } });
addEventListener("hashchange", () => { const c = fromHash(); if (c) { offerCode = c; ready(); } });

const loadScript = (src) => new Promise((ok, no) => { const s = document.createElement("script"); s.src = src; s.onload = ok; s.onerror = () => no(new Error("could not load " + src)); document.head.appendChild(s); });

async function scanLoop(video) {
  const detector = "BarcodeDetector" in window ? new window.BarcodeDetector({ formats: ["qr_code"] }) : null;
  if (!detector) await loadScript("../vendor/jsqr-1.4.0.js");
  const canvas = document.createElement("canvas"), g = canvas.getContext("2d", { willReadFrequently: true });
  while (scanning) {
    if (video.videoWidth) {
      let text = "";
      if (detector) { try { text = (await detector.detect(video))[0]?.rawValue || ""; } catch { /* next frame */ } }
      else {
        canvas.width = video.videoWidth; canvas.height = video.videoHeight; g.drawImage(video, 0, 0);
        text = window.jsQR(g.getImageData(0, 0, canvas.width, canvas.height).data, canvas.width, canvas.height)?.data || "";
      }
      const c = codeFrom(text);
      if (c) return c;
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  return "";
}
function stopScan() { scanning = null; const v = $("scan-view"); if (v.srcObject) v.srcObject.getTracks().forEach((t) => t.stop()); v.srcObject = null; v.hidden = true; $("scan").textContent = "Scan it with the camera"; }
$("scan").onclick = async () => {
  if (scanning) return stopScan();
  try {
    const v = $("scan-view");
    v.srcObject = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" } });
    v.hidden = false; await v.play().catch(() => {});
    scanning = true; $("scan").textContent = "Stop scanning"; say("Point the camera at the code on your computer.");
    const c = await scanLoop(v);
    stopScan();
    if (c) { offerCode = c; ready(); }
  } catch (e) { stopScan(); say(friendlyError(e, "camera")); }
};

// ---- the answer as text and as a QR code
async function drawQr(text) {
  const cv = $("answer-qr");
  try {
    await loadScript("../vendor/qrcode-generator-1.4.4.js");
    let q = window.qrcode(0, "L"); q.addData(text); q.make();
    // Version 23 (109 modules) is the one size jsQR cannot read back; the next size up is the same
    // code with more room, so use that (found by scanning every length from 100 to 2200 characters).
    if (q.getModuleCount() === 109) { q = window.qrcode(24, "L"); q.addData(text); q.make(); }
    // Four modules of white all round (the quiet zone scanners need) and at least 3 pixels a module.
    const n = q.getModuleCount(), quiet = 4, px = Math.max(3, Math.floor(360 / (n + 2 * quiet)));
    cv.width = cv.height = (n + 2 * quiet) * px; const g = cv.getContext("2d");
    g.fillStyle = "#fff"; g.fillRect(0, 0, cv.width, cv.height); g.fillStyle = "#000";
    for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (q.isDark(y, x)) g.fillRect((x + quiet) * px, (y + quiet) * px, px, px);
    cv.hidden = false;
  } catch { cv.hidden = true; }
}

function reset(message) {
  if (link) { try { link.pc.close(); } catch { /* already closed */ } }
  if (stream) stream.getTracks().forEach((t) => t.stop());
  if (wake) { wake.release?.().catch?.(() => {}); wake = null; }
  link = null; stream = null; offerCode = ""; $("preview").srcObject = null;
  $("answer").hidden = true; $("flip").hidden = true; $("stop").hidden = true; $("start").hidden = false; $("answer-qr").hidden = true;
  if (location.hash) history.replaceState(null, "", location.pathname);
  $("pair-code").value = "";
  ready();
  if (message) say(message + " Paste or scan a new code from SnapEye to connect again.", "idle");
}

$("start").onclick = async () => {
  $("start").disabled = true;
  try {
    await camera();
    say("Connecting...");
    link = await answerOffer(offerCode, stream);
    $("code").value = link.code;
    drawQr(link.code);
    $("answer").hidden = false;
    $("flip").hidden = false; $("stop").hidden = false;
    $("start").hidden = true; $("pair").hidden = true;
    say("Camera on. Paste the code into SnapEye on your computer.", "review");
    link.pc.onconnectionstatechange = () => {
      const s = link.pc.connectionState;
      if (s === "connected") { say("Your computer is receiving the camera.", "connected"); $("answer").hidden = true; }
      else if (s === "failed") reset("Couldn't connect. Both devices must be on the same network.");
      else if (s === "disconnected") say("Disconnected. Waiting to see if it comes back.");
      else if (s === "closed") say("Disconnected.");
    };
    try { wake = await navigator.wakeLock?.request("screen"); } catch { /* optional */ }
  } catch (e) {
    $("start").disabled = false;
    say(e && e.name ? friendlyError(e, "camera") : String(e.message || e));
  }
};

$("stop").onclick = () => reset("Disconnected.");

$("flip").onclick = async () => {
  facing = facing === "user" ? "environment" : "user";
  try {
    await camera();
    const v = stream.getVideoTracks()[0];
    if (link && link.senders.video) await link.senders.video.replaceTrack(v);   // the computer keeps receiving
  } catch (e) { say(friendlyError(e, "camera")); }
};

$("copy").onclick = async () => {
  try { await navigator.clipboard.writeText($("code").value); say("Copied. Paste it into SnapEye on your computer."); }
  catch { $("code").select(); say("Select the code and copy it."); }
};
if (navigator.share) { $("share").hidden = false; $("share").onclick = () => navigator.share({ text: $("code").value }).catch(() => {}); }
