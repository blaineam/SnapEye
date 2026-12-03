// A real browser's camera page paired with the real Studio host (crates/studio-host/examples/phone_host.rs):
// the page answers the pairing code the host made, and the host reports that the browser's picture became
// the "phone" scene and decoded into the program, and that its microphone moved the Phone mic meter.
// Skipped without SNAPEYE_STUDIO_BIN, with no fake camera, or when the machine has no graphics adapter.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { engineName, hasFakeDevices, launch, reporter, serve } from "./harness.mjs";

const r = reporter("interop-studio");
const bin = process.env.SNAPEYE_STUDIO_BIN;
if (!bin || !existsSync(bin)) { r.skip("SNAPEYE_STUDIO_BIN is not set (build crates/studio-host/examples/phone_host)"); process.exit(0); }
if (!hasFakeDevices) { r.skip(`${engineName} has no fake camera`); process.exit(0); }

const { server, base } = await serve();
const browser = await launch();
const host = spawn(bin, ["25"], { stdio: ["pipe", "pipe", "inherit"] });
let out = "";
host.stdout.on("data", (d) => { out += d; });
const waitFor = async (re, ms) => { const t = Date.now(); for (;;) { const m = out.match(re); if (m) return m; if (Date.now() - t > ms) return null; await new Promise((s) => setTimeout(s, 100)); } };

const first = await waitFor(/OFFER=(\S+)|NO_ADAPTER/, 60000);
if (first && first[0] === "NO_ADAPTER") {
  if (process.env.STUDIO_REQUIRE_ADAPTER) { r.check(false, "", "the host has no graphics adapter"); } else { r.skip("no graphics adapter on this machine"); }
} else {
  const offer = first?.[1];
  r.check(!!offer, `the host makes a pairing code (${offer ? offer.length : 0} characters)`, "no offer from the host");
  if (offer) {
    const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, permissions: engineName === "chromium" ? ["camera", "microphone"] : [] });
    const phone = await ctx.newPage();
    phone.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
    await phone.goto(`${base}camera/#o=${encodeURIComponent(offer)}`);
    await phone.reload();
    await phone.getByRole("button", { name: "Start the camera" }).click();
    await phone.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }).catch(() => {});
    const code = await phone.inputValue("#code");
    r.check(code.length > 50, `the page answers the pairing code (${code.length} characters)`, `no answer; the page said: ${await phone.locator("#note").innerText()}`);
    if (code) {
      host.stdin.write(code + "\n");
      r.check(!!(await waitFor(/ACCEPTED/, 10000)), "the host accepts the browser's answer", `host said: ${out}`);
      const res = await waitFor(/RESULT (.+)/, 60000);
      r.check(!!res, "the host reports what the show got", `host output: ${out}`);
      if (res) {
        r.check(/picture=true/.test(res[1]), "the browser's picture reached the show", res[1]);
        r.check(/scene=true/.test(res[1]), "it became the phone scene", res[1]);
        r.check(/program_varies=true/.test(res[1]), "the program shows the browser's picture", res[1]);
        const db = parseFloat((res[1].match(/meter_db=(-?[\d.]+)/) || [])[1]);
        r.check(db > -40, `the Phone mic meter moves (${db} dB)`, res[1]);
      }
    }
    await ctx.close();
  }
}
host.kill();
await browser.close();
server.close();
process.exit(r.done());
