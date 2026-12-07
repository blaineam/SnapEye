import "../i18n/boot.js";   // the person's language, loaded before anything is drawn
import { answerOffer } from "../phone.js";
import { friendlyError, setNote } from "../lib.js";

const $ = (id) => document.getElementById(id);
const hashParam = (k) => decodeURIComponent((location.hash.match(new RegExp(`[#&]${k}=([^&]+)`)) || [])[1] || "");
const PILL = { idle: "Not joined", review: "Waiting", connected: "In the green room", unsupported: "Unavailable" };
const say = (m, phase) => {
  setNote($("note"), m);
  if (phase) { $("pill").dataset.phase = phase; $("pill-text").textContent = PILL[phase]; }
};

let offerCode = hashParam("o");
const mailbox = { base: hashParam("m"), id: hashParam("s") };
let stream = null, link = null, wake = null;
const canCall = !!(navigator.mediaDevices && navigator.mediaDevices.getUserMedia && window.RTCPeerConnection);

try { $("name").value = localStorage.getItem("snapeye-guest-name") || ""; } catch { /* private window */ }

// A code, or a whole invite link with the code at its end.
export function codeFrom(text) {
  const t = String(text || "").trim();
  const m = t.match(/[#&]o=([^&\s]+)/);
  const c = decodeURIComponent(m ? m[1] : t).replace(/\s+/g, "");
  return /^[01][A-Za-z0-9_-]{20,}$/.test(c) ? c : "";
}

function sync(keepNote = false) {
  const has = !!stream;
  $("step-code").hidden = !!offerCode || !!link;
  $("join-row").hidden = !(has && offerCode) || !!link;
  $("join").disabled = !$("name").value.trim();
  $("allow").hidden = has;
  $("self").hidden = !has;
  if (!canCall) { say("This browser can't use the camera here. Try Chrome, Safari or Firefox.", "unsupported"); $("allow").disabled = true; $("join").disabled = true; return; }
  if (link || keepNote) return;
  if (!has) say("Allow your camera and microphone so you can check how you look and sound.", "idle");
  else if (!offerCode) say("Paste the invite code from the host.", "idle");
  else if (!$("name").value.trim()) say("Add your name, then press Join.", "idle");
  else say("Looking good. Press Join when you are ready.", "idle");
}

// ---- camera and microphone, with pickers
async function fillPickers() {
  const list = await navigator.mediaDevices.enumerateDevices();
  const fill = (sel, kind, current) => {
    const el = $(sel); el.textContent = "";
    for (const d of list.filter((x) => x.kind === kind)) {
      const o = document.createElement("option"); o.value = d.deviceId; o.textContent = d.label || (kind === "videoinput" ? "Camera" : "Microphone");
      if (d.label) o.setAttribute("data-no-i18n", "");   // the device's own name
      el.appendChild(o);
    }
    if (current) el.value = current;
  };
  const cur = (kind) => stream?.getTracks().find((t) => t.kind === kind)?.getSettings().deviceId;
  fill("cam-pick", "videoinput", cur("video")); fill("mic-pick", "audioinput", cur("audio"));
  $("pickers").hidden = list.filter((x) => x.kind === "videoinput").length < 2 && list.filter((x) => x.kind === "audioinput").length < 2;
}

async function open(videoId, audioId) {
  const next = await navigator.mediaDevices.getUserMedia({
    video: videoId ? { deviceId: { exact: videoId }, width: { ideal: 1280 }, height: { ideal: 720 } } : { facingMode: "user", width: { ideal: 1280 }, height: { ideal: 720 } },
    audio: audioId ? { deviceId: { exact: audioId }, echoCancellation: true, noiseSuppression: true, autoGainControl: true } : { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  const old = stream; stream = next;
  $("self").srcObject = next;
  // A connected call keeps going: hand the new pictures and sound to the same senders.
  if (link) for (const t of next.getTracks()) { const s = link.senders[t.kind]; if (s) await s.replaceTrack(t); }
  if (old) old.getTracks().forEach((t) => t.stop());
  applyToggles();
  await fillPickers();
}

$("allow").onclick = async () => {
  $("allow").disabled = true;
  let failed = false;
  try { await open(); say(""); }
  catch (e) { failed = true; say(`${friendlyError(e, "camera and microphone")} You can change this in your browser's site settings, then try again.`); }
  $("allow").disabled = false;
  sync(failed);
};
const repick = async () => { try { await open($("cam-pick").value, $("mic-pick").value); } catch (e) { say(friendlyError(e, "camera")); } };
$("cam-pick").onchange = repick; $("mic-pick").onchange = repick;

// ---- the invite code, if the link did not carry it
$("pair-use").onclick = () => {
  const c = codeFrom($("pair-code").value);
  if (!c) return say("That doesn't look like an invite code. Copy the whole code from the host.");
  offerCode = c; sync();
};
$("pair-code").addEventListener("input", () => { const c = codeFrom($("pair-code").value); if (c.length > 100) { offerCode = c; sync(); } });
$("name").addEventListener("input", sync);
addEventListener("hashchange", () => { const c = hashParam("o"); if (c) { offerCode = c; sync(); } });

// ---- join
async function sendBack(code) {
  if (!mailbox.base || !mailbox.id) return false;
  try {
    const r = await fetch(`${mailbox.base.replace(/\/$/, "")}/api/signal/answer/${encodeURIComponent(mailbox.id)}`, {
      method: "POST", credentials: "include", headers: { "Content-Type": "application/json", "X-SnapEye": "1" }, body: JSON.stringify({ answer: code }),
    });
    return r.ok;
  } catch { return false; }
}

$("join").onclick = async () => {
  const name = $("name").value.trim();
  try { localStorage.setItem("snapeye-guest-name", name); } catch { /* optional */ }
  $("join").disabled = true;
  try {
    say("Connecting...");
    link = await answerOffer(offerCode, stream, window, { n: name });
    $("code").value = link.code;
    const sent = await sendBack(link.code);
    $("join-row").hidden = true;
    $("reply").hidden = sent;
    $("step-code").hidden = true;
    say(sent ? "Sent to the host. Connecting..." : "Send this code back to the host.", "review");
    link.pc.onconnectionstatechange = () => {
      const s = link.pc.connectionState;
      if (s === "connected") enterRoom();
      else if (s === "failed") lost("The connection failed. Both of you need a working internet or the same network.");
      else if (s === "disconnected") say("Connection interrupted. Waiting to see if it comes back.");
      else if (s === "closed") say("You left the call.");
    };
    try { wake = await navigator.wakeLock?.request("screen"); } catch { /* optional */ }
  } catch (e) {
    link = null; $("join").disabled = false;
    say(e && e.name ? friendlyError(e, "camera") : String(e.message || e));
  }
};

function enterRoom() {
  $("reply").hidden = true; $("room").hidden = false; $("live-row").hidden = false;
  $("title").textContent = "You're connected";
  $("sub").textContent = "The host can see and hear you. They will bring you into the show when it's time.";
  say("", "connected");
}

function teardown() {
  if (link) { try { link.pc.close(); } catch { /* closed */ } }
  link = null;
  if (wake) { wake.release?.().catch?.(() => {}); wake = null; }
  $("room").hidden = true; $("live-row").hidden = true; $("reply").hidden = true;
  $("title").textContent = "Join the call";
  $("sub").textContent = "You are joining a live show. The host sees and hears you only after you press Join, and may record or stream the show.";
  offerCode = ""; $("pair-code").value = "";
  $("code").value = ""; mailbox.base = ""; mailbox.id = "";   // an invite and its mailbox slot work once
  if (location.hash) history.replaceState(null, "", location.pathname);
}
// An invite works once, so coming back means the host sends a new one; the camera, microphone and name stay ready.
function lost(message) { teardown(); sync(); say(`${message} Ask the host for a new invite link, or paste the new code here.`, "idle"); }
$("leave").onclick = () => { teardown(); if (stream) stream.getTracks().forEach((t) => t.stop()); stream = null; $("self").srcObject = null; sync(); say("You left the call.", "idle"); };

// ---- mute and camera off
const flags = { mute: false, camOff: false };
function applyToggles() {
  stream?.getAudioTracks().forEach((t) => { t.enabled = !flags.mute; });
  stream?.getVideoTracks().forEach((t) => { t.enabled = !flags.camOff; });
  $("mute").setAttribute("aria-pressed", String(flags.mute)); $("mute").textContent = flags.mute ? "Unmute microphone" : "Mute microphone";
  $("cam-off").setAttribute("aria-pressed", String(flags.camOff)); $("cam-off").textContent = flags.camOff ? "Turn camera on" : "Turn camera off";
}
$("mute").onclick = () => { flags.mute = !flags.mute; applyToggles(); };
$("cam-off").onclick = () => { flags.camOff = !flags.camOff; applyToggles(); };

$("copy").onclick = async () => {
  try { await navigator.clipboard.writeText($("code").value); say("Copied. Send it to the host."); }
  catch { $("code").select(); say("Select the code and copy it."); }
};
if (navigator.share) { $("share").hidden = false; $("share").onclick = () => navigator.share({ text: $("code").value }).catch(() => {}); }

sync();
