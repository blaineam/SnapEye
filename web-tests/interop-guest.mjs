// A real browser as a guest (docs/app/guest) invited by the real Studio host
// (crates/studio-host/examples/guest_host.rs): the guest types a name, joins, waits in the green room
// (the host sees the name and a preview), is brought in, and the program shows their picture while the
// mixer hears them; muting silences the meter. Skipped without SNAPEYE_GUEST_BIN, without a fake camera,
// or when the machine has no graphics adapter.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { engineName, hasFakeDevices, launch, reporter, serve } from "./harness.mjs";

const r = reporter("interop-guest");
const bin = process.env.SNAPEYE_GUEST_BIN;
if (!bin || !existsSync(bin)) { r.skip("SNAPEYE_GUEST_BIN is not set (build crates/studio-host/examples/guest_host)"); process.exit(0); }
if (!hasFakeDevices) { r.skip(`${engineName} has no fake camera`); process.exit(0); }

const { server, base } = await serve();
const browser = await launch();
const host = spawn(bin, [], { stdio: ["pipe", "pipe", "inherit"] });
let out = "";
host.stdout.on("data", (d) => { out += d; });
const waitFor = async (re, ms) => { const t = Date.now(); for (;;) { const m = out.match(re); if (m) return m; if (Date.now() - t > ms) return null; await new Promise((s) => setTimeout(s, 100)); } };

const first = await waitFor(/OFFER=(\S+)|NO_ADAPTER/, 60000);
if (first && first[0] === "NO_ADAPTER") {
  if (process.env.STUDIO_REQUIRE_ADAPTER) r.check(false, "", "the host has no graphics adapter"); else r.skip("no graphics adapter on this machine");
} else {
  const offer = first?.[1];
  r.check(!!offer, `the host makes an invite (${offer ? offer.length : 0} characters)`, "no invite from the host");
  if (offer) {
    const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, permissions: engineName === "chromium" ? ["camera", "microphone"] : [] });
    const page = await ctx.newPage();
    page.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
    await page.goto(`${base}guest/#o=${encodeURIComponent(offer)}`);
    await page.fill("#name", "Ann Guest");
    await page.click("#allow");
    await page.waitForSelector("#join:not([disabled])", { timeout: 20000 }).catch(() => {});
    await page.click("#join");
    await page.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }).catch(() => {});
    const code = await page.inputValue("#code");
    r.check(code.length > 50, `the guest page answers the invite (${code.length} characters)`, `no answer; the page said: ${await page.locator("#note").innerText()}`);
    if (code) {
      host.stdin.write(code + "\n");
      r.check(!!(await waitFor(/ACCEPTED/, 10000)), "the host accepts the guest's answer", `host said: ${out}`);
      const green = await waitFor(/GREEN name=(\S+) thumb=true/, 60000);
      r.check(!!green, "the guest waits in the green room with a preview", `host output: ${out}`);
      if (green) r.check(green[1] === "Ann_Guest", "the host shows the name the guest typed", green[1]);
      const res = await waitFor(/RESULT (.+)/, 90000);
      r.check(!!res, "the host reports what the show got", `host output: ${out}`);
      if (res) {
        r.check(/scene=true/.test(res[1]), "admitting the guest makes a scene", res[1]);
        r.check(/program_varies=true/.test(res[1]), "the program shows the guest's picture", res[1]);
        const db = parseFloat((res[1].match(/meter_db=(-?[\d.]+)/) || [])[1]);
        r.check(db > -40, `the guest's mixer meter moves (${db} dB)`, res[1]);
        r.check(/muted_ok=true/.test(res[1]), "muting the guest silences the meter", res[1]);
      }
    }
    await ctx.close();
  }
}
host.kill();
await browser.close();
server.close();
process.exit(r.done());
