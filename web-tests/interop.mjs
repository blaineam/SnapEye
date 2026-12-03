// A real browser's camera page answering the Rust receiver Studio uses for phone and browser
// sources (crates/studio-io/examples/browser_receiver.rs). Proves browser interoperability:
// the offer code the Rust stack writes is understood by the page, the page's answer code is
// accepted, and H.264 video and Opus audio arrive. Needs fake camera devices (Chromium, Firefox);
// skipped without SNAPEYE_RECEIVER_BIN. Whether the browser can send H.264 is itself asserted.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { engineName, hasFakeDevices, launch, reporter, serve } from "./harness.mjs";

const r = reporter("interop");
const bin = process.env.SNAPEYE_RECEIVER_BIN;
if (!bin || !existsSync(bin)) { r.skip("SNAPEYE_RECEIVER_BIN is not set (build crates/studio-io/examples/browser_receiver)"); process.exit(0); }
if (!hasFakeDevices) { r.skip(`${engineName} has no fake camera, so a phone page cannot be driven`); process.exit(0); }

const { server, base } = await serve();
const browser = await launch();
const rx = spawn(bin, ["12"], { stdio: ["pipe", "pipe", "inherit"] });
let out = "";
const lines = [];
rx.stdout.on("data", (d) => { out += d; });
const waitFor = async (re, ms) => { const t = Date.now(); for (;;) { const m = out.match(re); if (m) return m; if (Date.now() - t > ms) return null; await new Promise((s) => setTimeout(s, 100)); } };

const offer = (await waitFor(/OFFER=(\S+)/, 20000))?.[1];
r.check(!!offer, `the receiver writes an offer code (${offer ? offer.length : 0} characters)`, "no offer from the receiver");
let code = "";
if (offer) {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, permissions: engineName === "chromium" ? ["camera", "microphone"] : [] });
  // A phone that is told the code by scanning it: the "camera" shows a QR code of the offer.
  const scanner = await ctx.newPage();
  scanner.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
  await scanner.addInitScript(() => {
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (c) => (c && c.video && c.video.facingMode === "environment" && window.__qrStream) ? window.__qrStream : real(c);
  });
  await scanner.goto(`${base}camera/`);
  await scanner.getByRole("button", { name: "Scan it with the camera" }).waitFor();
  await scanner.evaluate(async (offerCode) => {
    await new Promise((ok) => { const s = document.createElement("script"); s.src = "../vendor/qrcode-generator-1.4.4.js"; s.onload = ok; document.head.appendChild(s); });
    const q = window.qrcode(0, "L"); q.addData(`${location.origin}/app/camera/#o=${offerCode}`); q.make();
    const n = q.getModuleCount(), px = Math.floor(600 / n), size = n * px + 80;
    const c = document.createElement("canvas"); c.width = c.height = size; const g = c.getContext("2d");
    const paint = () => { g.fillStyle = "#fff"; g.fillRect(0, 0, size, size); g.fillStyle = "#000"; for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (q.isDark(y, x)) g.fillRect(40 + x * px, 40 + y * px, px, px); requestAnimationFrame(paint); };
    paint(); window.__qrStream = c.captureStream(15);
  }, offer);
  await scanner.getByRole("button", { name: "Scan it with the camera" }).click();
  await scanner.waitForFunction(() => !document.getElementById("start").disabled, null, { timeout: 20000 }).catch(() => {});
  r.check(!(await scanner.locator("#start").isDisabled()), "scanning the computer's QR code readies the page", `scan did not give a code; note: ${await scanner.locator("#note").innerText()}`);
  r.check(await scanner.locator("#pair").isHidden(), "and the pairing step goes away", "pairing still shown after a scan");
  await scanner.close();

  // Pasting the code into the page, then starting.
  const phone = await ctx.newPage();
  phone.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
  await phone.goto(`${base}camera/`);
  r.check(await phone.locator("#start").isDisabled(), "without a code the page cannot start", "Start was enabled with no code");
  await phone.fill("#pair-code", "not a code");
  await phone.click("#pair-use");
  r.check(await phone.locator("#start").isDisabled(), "a wrong code is refused", "a wrong code enabled Start");
  await phone.fill("#pair-code", offer);   // pasting a whole code is enough; no extra press needed
  r.check(!(await phone.locator("#start").isDisabled()), "a pasted code readies the page", "pasted code did not enable Start");
  await phone.getByRole("button", { name: "Start the camera" }).click();
  await phone.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }).catch(() => {});
  code = await phone.inputValue("#code");
  r.check(code.length > 50, `the page answers the receiver's offer (${code.length} characters)`, `no answer; the page said: ${await phone.locator("#note").innerText()}`);
  // The answer as a QR code reads back to the same text.
  await phone.waitForFunction(() => !document.getElementById("answer-qr").hidden, null, { timeout: 5000 }).catch(() => {});
  if (await phone.locator("#answer-qr").isVisible()) {
    await phone.addScriptTag({ url: "../vendor/jsqr-1.4.0.js" });
    const back = await phone.evaluate(() => { const c = document.getElementById("answer-qr"); const d = c.getContext("2d").getImageData(0, 0, c.width, c.height); return window.jsQR(d.data, c.width, c.height)?.data || ""; });
    r.check(back === code, "the answer's QR code reads back to the same code", `QR read back ${back.length} characters, wanted ${code.length}`);
  } else r.check(false, "", "the answer showed no QR code");
  if (code) {
    rx.stdin.write(code + "\n");
    r.check(!!(await waitFor(/ACCEPTED/, 10000)), "the receiver accepts the browser's answer", `receiver said: ${out}`);
    const got = (await waitFor(/GOT video=(\d+) audio=(\d+) keyframe=(\w+)/, 30000));
    r.check(!!got, "the receiver reports what arrived", `receiver output: ${out}`);
    if (got) {
      r.check(+got[1] >= 5, `H.264 video arrives (${got[1]} frames)`, `only ${got[1]} video frames`);
      r.check(+got[2] >= 5, `Opus audio arrives (${got[2]} packets)`, `only ${got[2]} audio packets`);
      r.check(got[3] === "true", "a keyframe arrives", "no keyframe seen");
    }
    await phone.waitForFunction(() => document.getElementById("pill-text").textContent === "Connected", null, { timeout: 15000 }).catch(() => {});
    r.check(await phone.locator("#pill-text").innerText() === "Connected", "the page shows it is connected", `page state: ${await phone.locator("#pill-text").innerText()}`);
    await phone.click("#stop");
    r.check(await phone.locator("#pair").isVisible() && await phone.locator("#start").isDisabled(), "Disconnect returns to pairing, ready for a new code", "page did not return to pairing");
  }
  await ctx.close();
}
rx.kill();
await browser.close();
server.close();
process.exit(r.done());
