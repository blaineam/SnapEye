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
  const phone = await ctx.newPage();
  phone.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
  await phone.goto(`${base}camera/#o=${encodeURIComponent(offer)}`);
  await phone.reload();
  await phone.getByRole("button", { name: "Start the camera" }).click();
  await phone.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }).catch(() => {});
  code = await phone.inputValue("#code");
  r.check(code.length > 50, `the page answers the receiver's offer (${code.length} characters)`, `no answer; the page said: ${await phone.locator("#note").innerText()}`);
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
  }
  await ctx.close();
}
rx.kill();
await browser.close();
server.close();
process.exit(r.done());
