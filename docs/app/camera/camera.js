import { answerOffer } from "../phone.js";
import { friendlyError } from "../lib.js";

const $ = (id) => document.getElementById(id);
const say = (m, phase) => {
  $("note").textContent = m;
  if (phase) { $("pill").dataset.phase = phase; $("pill-text").textContent = { idle: "Not started", review: "Waiting for the computer", connected: "Connected", unsupported: "Unavailable" }[phase]; }
};
const offerCode = decodeURIComponent((location.hash.match(/[#&]o=([^&]+)/) || [])[1] || "");

let stream = null, link = null, facing = "user", wake = null;

if (!offerCode) {
  say("This page needs the link from SnapEye on your computer. Open that link on this phone.", "unsupported");
  $("start").disabled = true;
} else if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia || !window.RTCPeerConnection) {
  say("This browser can't use the camera here.", "unsupported");
  $("start").disabled = true;
}

async function camera() {
  if (stream) stream.getTracks().forEach((t) => t.stop());
  stream = await navigator.mediaDevices.getUserMedia({
    video: { facingMode: facing, width: { ideal: 1920 }, height: { ideal: 1080 } },
    audio: { echoCancellation: false, noiseSuppression: false },
  });
  $("preview").srcObject = stream;
}

$("start").onclick = async () => {
  $("start").disabled = true;
  try {
    await camera();
    say("Connecting...");
    link = await answerOffer(offerCode, stream);
    $("code").value = link.code;
    $("answer").hidden = false;
    $("flip").hidden = false;
    $("start").hidden = true;
    say("Camera on. Paste the code into SnapEye on your computer.", "review");
    link.pc.onconnectionstatechange = () => {
      const s = link.pc.connectionState;
      if (s === "connected") { say("Your computer is receiving the camera.", "connected"); $("answer").hidden = true; }
      else if (s === "failed") say("Couldn't connect. Both devices must be on the same network. Reload and try again.");
      else if (s === "disconnected") say("Disconnected.");
    };
    try { wake = await navigator.wakeLock?.request("screen"); } catch { /* optional */ }
  } catch (e) {
    $("start").disabled = false;
    say(e && e.name ? friendlyError(e, "camera") : String(e.message || e));
  }
};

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
