import "../i18n/boot.js";   // the person's language, loaded before anything is drawn
import { lensChoices, offersChoice, nextLens } from "./lenses.js";
import { answerOffer } from "../phone.js";
import { friendlyError, setNote } from "../lib.js";

const $ = (id) => document.getElementById(id);
const say = (m, phase) => {
  setNote($("note"), m);
  if (phase) { $("pill").dataset.phase = phase; $("pill-text").textContent = { idle: "Not started", ready: "Ready", scanning: "Scanning", review: "Waiting", connected: "Connected", unsupported: "Unavailable" }[phase]; }
  requestAnimationFrame(fitPanels);
};

// A panel never clips a line and never scrolls: the least important lines are dropped, one at a time, until the rest fits
// (index.html: .drop-*). Run again whenever the window, the panel or the note above it changes.
const DROPS = { intro: ["drop-open", "drop-foot", "drop-title", "drop-sub"], answer: ["drop-qr", "drop-detail"] };
function fitPanels() {
  for (const [id, steps] of Object.entries(DROPS)) {
    const p = document.getElementById(id);
    if (!p || p.hidden) continue;
    p.classList.remove(...steps);
    for (const step of steps) { if (p.scrollHeight <= p.clientHeight + 1) break; p.classList.add(step); }
  }
}
if (window.ResizeObserver) new ResizeObserver(fitPanels).observe(document.querySelector(".free"));
addEventListener("resize", fitPanels);
if (document.fonts && document.fonts.ready) document.fonts.ready.then(fitPanels);
const fromHash = () => decodeURIComponent((location.hash.match(/[#&]o=([^&]+)/) || [])[1] || "");
let offerCode = fromHash();

let stream = null, link = null, facing = "user", wake = null, scanning = null;
const body = document.body;
const FIT_KEY = "snapeye.camera.fit";
// What the page is doing, for the layout: idle (no code), ready (a code, camera off), live (camera
// on, waiting for the computer), connected. The picture's mirror and Fit are drawn by CSS only.
const show = (state) => { body.dataset.state = state; };
const setFacing = (f) => { facing = f; body.dataset.facing = f; };
function setFit(on) {
  body.classList.toggle("fit", on);
  $("fit").setAttribute("aria-pressed", String(on));
  try { localStorage.setItem(FIT_KEY, on ? "1" : "0"); } catch { /* private mode */ }
}
try { setFit(localStorage.getItem(FIT_KEY) === "1"); } catch { setFit(false); }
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
  $("intro").hidden = !!link;
  if (!link) show(offerCode && canCamera ? "ready" : "idle");
  // The panel and the round control say what to do; the pill says where things stand. No third line repeating them.
  if (!canCamera) say("This browser can't use the camera here.", "unsupported");
  else if (!link) say("", offerCode ? "ready" : "idle");
  usePrimary();
}
// "Use this code" is the loud button only once the field holds a code; until then the round Start is the one that waits.
function usePrimary() { $("pair-use").classList.toggle("primary", !!codeFrom($("pair-code").value)); }
ready();

let lenses = [], lensId = null;   // the phone's lenses, once the camera is allowed (labels come with the permission); the one chosen by id
const videoWant = () => ({ ...(lensId ? { deviceId: { exact: lensId } } : { facingMode: facing }), width: { ideal: 1920 }, height: { ideal: 1080 } });
// More than front and back: the flip button steps through the lenses and says which one it is on.
async function findLenses() {
  try { lenses = lensChoices(await navigator.mediaDevices.enumerateDevices()); } catch { lenses = []; }
  showLens();
}
function showLens() {
  const cap = document.querySelector("#flip .cap");
  if (!cap) return;
  const now = stream && stream.getVideoTracks()[0] ? stream.getVideoTracks()[0].getSettings().deviceId : null;
  const cur = lenses.find((x) => x.id === now);
  cap.textContent = offersChoice(lenses) && cur ? cur.lens : "Switch camera";
}
async function camera() {
  if (stream) stream.getTracks().forEach((t) => t.stop());
  stream = await navigator.mediaDevices.getUserMedia({ video: videoWant(), audio: { echoCancellation: false, noiseSuppression: false } });
  $("preview").srcObject = stream;
}
// A new camera only: the sound track keeps going (and keeps its on or off), so a flip never cuts the sound.
async function newVideo() {
  const got = await navigator.mediaDevices.getUserMedia({ video: videoWant() });
  const v = got.getVideoTracks()[0];
  const old = stream ? stream.getVideoTracks() : [];
  stream = new MediaStream([v, ...(stream ? stream.getAudioTracks() : [])]);
  old.forEach((t) => t.stop());
  $("preview").srcObject = stream;
  return v;
}
function setMic(on) {
  if (stream) stream.getAudioTracks().forEach((t) => { t.enabled = on; });
  $("mic").setAttribute("aria-checked", String(on));
}

// ---- pairing: paste or scan
$("pair-use").onclick = () => {
  const c = codeFrom($("pair-code").value);
  if (!c) return say("That doesn't look like a SnapEye code. Copy the whole code from SnapEye on your computer.");
  offerCode = c; ready();
};
$("pair-code").addEventListener("input", () => { const c = codeFrom($("pair-code").value); usePrimary(); if (c && c.length > 100) { offerCode = c; ready(); } });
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
function stopScan() {
  const was = scanning; scanning = null; body.classList.remove("scanning"); $("scan-stop").hidden = true;
  const v = $("scan-view"); if (v.srcObject) v.srcObject.getTracks().forEach((t) => t.stop()); v.srcObject = null; v.hidden = true;
  if (was) ready();   // the pill and the first screen come back as they were
}
$("scan-stop").onclick = stopScan;
$("scan").onclick = async () => {
  if (scanning) return stopScan();
  try {
    const v = $("scan-view");
    v.srcObject = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "environment" } });
    v.hidden = false; await v.play().catch(() => {});
    scanning = true; body.classList.add("scanning"); $("scan-stop").hidden = false; say("Point the camera at the code on your computer.", "scanning");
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
  fitPanels();
}

function reset(message) {
  if (link) { try { link.pc.close(); } catch { /* already closed */ } }
  if (stream) stream.getTracks().forEach((t) => t.stop());
  if (wake) { wake.release?.().catch?.(() => {}); wake = null; }
  link = null; stream = null; offerCode = ""; $("preview").srcObject = null;
  $("answer").hidden = true; $("flip").hidden = true; $("stop").hidden = true; $("start").hidden = false; $("answer-qr").hidden = true;
  $("mic").hidden = true; $("fit").hidden = true; $("mic").setAttribute("aria-checked", "true");
  if (location.hash) history.replaceState(null, "", location.pathname);
  $("pair-code").value = "";
  ready();
  if (message) say(message + " Paste or scan a new code from SnapEye to connect again.", "idle");
}

$("start").onclick = async () => {
  $("start").disabled = true;
  try {
    await camera();
    await findLenses();
    say("Connecting...");
    link = await answerOffer(offerCode, stream);
    $("code").value = link.code;
    drawQr(link.code);
    $("answer").hidden = false;
    $("flip").hidden = false; $("stop").hidden = false; $("mic").hidden = false; $("fit").hidden = false;
    $("start").hidden = true; $("pair").hidden = true; $("intro").hidden = true;
    show("live");
    fitPanels();
    $("stop").focus({ preventScroll: true });
    say("Camera on. Paste the code into SnapEye on your computer.", "review");
    link.pc.onconnectionstatechange = () => {
      const s = link.pc.connectionState;
      if (s === "connected") { say("", "connected"); $("answer").hidden = true; show("connected"); }   // the pill says it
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
  const was = facing, wasLens = lensId;
  if (offersChoice(lenses)) {
    const now = stream && stream.getVideoTracks()[0] ? stream.getVideoTracks()[0].getSettings().deviceId : null;
    lensId = nextLens(lenses, now).id;
  } else { lensId = null; setFacing(facing === "user" ? "environment" : "user"); }
  try {
    const v = await newVideo();
    if (link && link.senders.video) await link.senders.video.replaceTrack(v);   // the computer keeps receiving
    showLens();
  } catch (e) { setFacing(was); lensId = wasLens; say(friendlyError(e, "camera")); }
};
$("mic").onclick = () => setMic($("mic").getAttribute("aria-checked") !== "true");
$("fit").onclick = () => setFit(!body.classList.contains("fit"));

$("copy").onclick = async () => {
  try { await navigator.clipboard.writeText($("code").value); say("Copied. Paste it into SnapEye on your computer."); }
  catch { $("code").select(); say("Select the code and copy it."); }
};
if (navigator.share) { $("share").hidden = false; $("share").onclick = () => navigator.share({ text: $("code").value }).catch(() => {}); }
