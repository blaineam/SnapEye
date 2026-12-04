// A phone as a camera and microphone, over WebRTC, with no server in between.
//
// The computer ("host") makes an offer and shows it as a link. The phone opens the link, shows its
// camera, and makes an answer, shown as a short code. The code goes back to the computer. After
// that the picture and sound flow directly between the two devices, on the local network.
// Nothing is uploaded and no account or relay is involved; the price is passing one code back by hand
// (the Windows app will later carry it for you).

/** Wait until the browser has found its network addresses (there is no server to trickle them to). */
function gathered(pc, ms = 3000) {
  if (pc.iceGatheringState === "complete") return Promise.resolve();
  return new Promise((res) => {
    const done = () => { pc.removeEventListener("icegatheringstatechange", on); clearTimeout(t); res(); };
    const on = () => pc.iceGatheringState === "complete" && done();
    const t = setTimeout(done, ms);
    pc.addEventListener("icegatheringstatechange", on);
  });
}

const toB64 = (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const fromB64 = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

async function squash(bytes, mode) {
  if (typeof CompressionStream === "undefined") return bytes;
  const s = new Blob([bytes]).stream().pipeThrough(mode === "z" ? new CompressionStream("deflate-raw") : new DecompressionStream("deflate-raw"));
  return new Uint8Array(await new Response(s).arrayBuffer());
}

/**
 * A session description as a short piece of text safe for a link or a message.
 * Starts with "1" (compressed) or "0" (plain) so either side can read the other's.
 */
export async function encodeCode(description, extra = {}) {
  // `extra` rides along in the JSON ("n": a guest's name); readers that don't know a field ignore it.
  const raw = new TextEncoder().encode(JSON.stringify({ t: description.type, s: description.sdp, ...extra }));
  const small = await squash(raw, "z");
  return (small !== raw ? "1" : "0") + toB64(small);
}

export async function decodeCode(code) {
  const text = String(code || "").trim().replace(/\s+/g, "");
  const m = text.match(/([01])([A-Za-z0-9_-]+)$/);
  if (!m) throw new Error("That doesn't look like a SnapEye code.");
  let bytes;
  try {
    bytes = fromB64(m[2]);
    if (m[1] === "1") bytes = await squash(bytes, "u");
    const o = JSON.parse(new TextDecoder().decode(bytes));
    if (!o.t || !o.s) throw new Error("incomplete");
    return { type: o.t, sdp: o.s };
  } catch {
    throw new Error("That code is damaged or incomplete. Copy it again in full.");
  }
}

/** The computer's side: receives a phone's camera and microphone. */
export function createHostLink(win = window, { stun = false } = {}) {
  const listeners = new Set();
  let pc = null;
  let status = "idle";   // idle | waiting | connecting | connected | failed
  let stream = null;
  const emit = () => listeners.forEach((f) => f());
  const set = (s) => { status = s; emit(); };

  function close() {
    if (pc) pc.close();
    pc = null; stream = null;
    set("idle");
  }

  return {
    subscribe(f) { listeners.add(f); return () => listeners.delete(f); },
    get status() { return status; },
    get stream() { return stream; },
    close,
    /** Start a connection. Returns the code to put in the link for the phone. */
    async offer() {
      close();
      pc = new win.RTCPeerConnection({ iceServers: stun ? [{ urls: "stun:stun.l.google.com:19302" }] : [] });
      pc.addTransceiver("video", { direction: "recvonly" });
      pc.addTransceiver("audio", { direction: "recvonly" });
      const incoming = new win.MediaStream();
      pc.ontrack = (e) => { incoming.addTrack(e.track); stream = incoming; emit(); };
      pc.onconnectionstatechange = () => {
        if (!pc) return;
        const s = pc.connectionState;
        if (s === "connected") set("connected");
        else if (s === "failed") set("failed");
        else if (s === "disconnected" || s === "closed") set(status === "connected" ? "idle" : status);
      };
      await pc.setLocalDescription(await pc.createOffer());
      await gathered(pc);
      set("waiting");
      return encodeCode(pc.localDescription);
    },
    /** The phone's answer code came back. */
    async answer(code) {
      if (!pc) throw new Error("Start a connection first.");
      const d = await decodeCode(code);
      if (d.type !== "answer") throw new Error("That is the computer's own code. Paste the one the phone shows.");
      set("connecting");
      await pc.setRemoteDescription(d);
    },
  };
}

/** The phone's side: sends its camera and microphone to the computer that made `offerCode`. */
export async function answerOffer(offerCode, localStream, win = window, extra = {}) {
  const offer = await decodeCode(offerCode);
  if (offer.type !== "offer") throw new Error("That is not a connection link from SnapEye.");
  const pc = new win.RTCPeerConnection({ iceServers: offer.sdp.includes("srflx") ? [{ urls: "stun:stun.l.google.com:19302" }] : [] });
  await pc.setRemoteDescription(offer);
  preferH264(pc);
  const senders = {};
  for (const t of localStream.getTracks()) {
    const tr = pc.getTransceivers().find((x) => x.receiver.track.kind === t.kind && !x.sender.track);
    if (tr) { tr.direction = "sendonly"; await tr.sender.replaceTrack(t); senders[t.kind] = tr.sender; }
  }
  await pc.setLocalDescription(await pc.createAnswer());
  await gathered(pc);
  return { pc, code: await encodeCode(pc.localDescription, extra), senders };
}

/** H.264 first for the picture, so a computer that decodes only H.264 (Studio) can take it; the
 *  rest stay in the list as fallbacks. A browser without codec preferences keeps its own order. */
export function preferH264(pc) {
  for (const tr of pc.getTransceivers()) {
    try {
      if (tr.receiver.track.kind !== "video" || !tr.setCodecPreferences || !RTCRtpReceiver.getCapabilities) continue;
      const codecs = RTCRtpReceiver.getCapabilities("video")?.codecs || [];
      const rank = (c) => (/h264/i.test(c.mimeType) ? 0 : 1);
      tr.setCodecPreferences([...codecs].sort((a, b) => rank(a) - rank(b)));
    } catch { /* keep the browser's own order */ }
  }
}
