// A phone or iPad as a camera: pair with a code, see whether pictures are arriving, close it again.
import { esc } from "./ui-lib.js";

const STATUS = { idle: "Not paired", waiting: "Waiting for the phone's answer", connecting: "Connecting…", connected: "Connected", closed: "The phone disconnected", lost: "Lost the phone", failed: "Can't show the phone" };

export function phoneCard(s, ctx) {
  const P = s.phone; if (!P || ctx.remote) return "";
  const st = P.state, noSignal = st === "connected" && (P.pictureAgeMs == null || P.pictureAgeMs > 3000);
  return `<div class="card" data-testid="phone-card" style="margin-top:16px"><h2>Phone camera <span class="pill ${st === "connected" && !noSignal ? "ok" : ""}" data-testid="phone-status"><i></i>${STATUS[st] ?? esc(st)}${noSignal ? " · no picture" : ""}</span></h2><div class="stack">
    <p class="muted small" style="margin:0">Use a phone or iPad as a wireless camera. It connects directly to this computer on your network.</p>
    ${P.canDecode === false ? `<div class="banner info" style="margin:0" data-testid="phone-nodecode"><span class="grow">This computer can't show a phone's picture yet, so the phone would connect but you would see nothing.</span></div>` : ""}
    ${P.error ? `<div class="banner" style="margin:0" role="alert" data-testid="phone-error"><span class="grow">${esc(P.error)}</span></div>` : ""}
    ${st === "idle" || st === "closed" ? `<div class="row"><button class="btn primary" data-phoneoffer data-testid="phone-pair">Pair a phone</button></div>` : ""}
    ${st === "waiting" ? `${P.qrSvg ? `<div class="qr" role="img" aria-label="QR code for the phone" data-testid="phone-qr">${P.qrSvg}</div>` : ""}<label class="f">1. Scan the code with the phone's camera page, or copy this text to it<textarea readonly rows="3" data-testid="phone-offer" aria-label="Pairing code for the phone">${esc(P.offerCode)}</textarea></label>
      <label class="f">2. Paste the code the phone shows back<textarea rows="3" data-phonecode data-testid="phone-code" aria-label="The phone's answer code"></textarea></label>
      <div class="row"><button class="btn primary" data-phoneanswer data-testid="phone-connect">Connect</button><button class="btn" data-phoneclose>Cancel</button></div>` : ""}
    ${st === "lost" ? `<div class="banner" style="margin:0" role="status" data-testid="phone-lost"><span class="grow">The phone stopped sending. Its scene stays in the show until you disconnect.</span><button class="btn small primary" data-phonereconnect data-testid="phone-reconnect">Make a new code</button></div>
      <div class="row"><button class="btn" data-phoneclose data-testid="phone-close">Disconnect</button></div>` : ""}
    ${st === "failed" ? `<div class="row"><button class="btn" data-phoneclose data-testid="phone-close">Close</button></div>` : ""}
    ${st === "connecting" || st === "connected" ? `<div class="small" data-testid="phone-signal">${P.pictureAgeMs == null ? "No picture yet." : noSignal ? `No picture for ${Math.round(P.pictureAgeMs / 1000)} s. Is the phone still sending?` : "Pictures are arriving."} It appears as the scene <b>Phone camera</b>.</div>
      <div class="row"><button class="btn" data-phoneclose data-testid="phone-close">Disconnect</button></div>` : ""}
  </div></div>`;
}

export function mountPhone(main, s, ctx) {
  main.querySelector("[data-phoneoffer]")?.addEventListener("click", () => ctx.send("phone_offer"));
  main.querySelector("[data-phoneanswer]")?.addEventListener("click", () => ctx.send("phone_answer", { code: main.querySelector("[data-phonecode]").value }));
  main.querySelector("[data-phonereconnect]")?.addEventListener("click", () => ctx.send("phone_reconnect"));
  main.querySelectorAll("[data-phoneclose]").forEach((b) => b.addEventListener("click", () => ctx.send("phone_close")));
}
