// Shared pieces for the browser tests: a static server for docs/, the three engines Playwright
// drives (BROWSER=chromium|firefox|webkit), and tiny check helpers.
import { chromium, firefox, webkit } from "playwright-core";
import http from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

export const engineName = process.env.BROWSER || "chromium";
export const root = join(fileURLToPath(new URL(".", import.meta.url)), "..", "docs");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".webmanifest": "application/manifest+json" };

/** Serves docs/. `hooks.sw` may rewrite sw.js, so a test can publish "a new version". */
export async function serve(hooks = {}) {
  const server = http.createServer(async (req, res) => {
    const p = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
    if (hooks.down) { req.socket.destroy(); return; }
    try {
      const file = p.endsWith("/") ? join(root, p, "index.html") : join(root, p);
      let body = await readFile(file);
      if (p.endsWith("/app/sw.js") && hooks.sw) body = Buffer.from(hooks.sw(body.toString()));
      res.writeHead(200, { "Content-Type": types[extname(file)] || "application/octet-stream", "Cache-Control": "no-cache" }).end(body);
    } catch { res.writeHead(404).end("not found"); }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { server, hooks, base: `http://127.0.0.1:${server.address().port}/app/`, origin: `http://127.0.0.1:${server.address().port}` };
}

export async function launch() {
  if (engineName === "chromium") {
    return chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined,
      args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required", "--disable-features=WebRtcHideLocalIpsWithMdns"] });
  }
  if (engineName === "firefox") {
    return firefox.launch({ headless: true, firefoxUserPrefs: {
      "media.navigator.streams.fake": true, "media.navigator.permission.disabled": true,
      "media.autoplay.default": 0, "media.peerconnection.ice.obfuscate_host_addresses": false,
      "media.getusermedia.screensharing.enabled": true } });
  }
  if (engineName === "webkit") return webkit.launch({ headless: true });
  throw new Error(`unknown BROWSER ${engineName}`);
}

/** Fake devices exist on Chromium and Firefox only; WebKit has none to switch on. */
export const hasFakeDevices = engineName !== "webkit";

// A screen to share: solid red with a white square moving across it (installed before the page runs).
export const fakeScreen = () => {
  const c = document.createElement("canvas");
  c.width = 1280; c.height = 720;
  const g = c.getContext("2d");
  let t = 0;
  const draw = () => { g.fillStyle = "#c01818"; g.fillRect(0, 0, 1280, 720); g.fillStyle = "#fff"; g.fillRect((t += 6) % 1100, 300, 80, 80); requestAnimationFrame(draw); };
  draw();
  if (navigator.mediaDevices && c.captureStream) navigator.mediaDevices.getDisplayMedia = async () => c.captureStream(30);
};
export const noScreen = () => { if (navigator.mediaDevices) Object.defineProperty(navigator.mediaDevices, "getDisplayMedia", { value: undefined }); };

export function reporter(label) {
  const r = { failures: 0, label };
  r.check = (ok, good, bad) => { console.log(`${ok ? "ok  " : "FAIL"}  [${engineName}] ${ok ? good : bad}`); if (!ok) r.failures++; return ok; };
  r.info = (msg) => console.log(`      [${engineName}] (info) ${msg}`);
  r.skip = (msg) => console.log(`skip  [${engineName}] ${msg}`);
  r.done = () => { console.log(r.failures ? `${r.failures} check(s) failed` : `${label}: all checks passed on ${engineName}`); return r.failures ? 1 : 0; };
  return r;
}

export async function newPage(browser, base, { init, viewport = { width: 1280, height: 900 }, colorScheme, reducedMotion, ctxOpts = {}, path = "", wait = "#controls" } = {}, r) {
  const permissions = engineName === "webkit" ? [] : engineName === "firefox" ? [] : ["camera", "microphone"];
  const ctx = await browser.newContext({ acceptDownloads: true, viewport, colorScheme, reducedMotion, permissions, ...ctxOpts });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => { console.log("page error:", e.message); if (r) r.failures++; });
  if (process.env.TRACE !== "0") {
    // What the page is doing, in the log, so a CI failure explains itself.
    page.on("console", (m) => { if (["error", "warning"].includes(m.type()) || m.text().startsWith("[state]")) console.log(`      [${engineName}] page ${m.type()}: ${m.text().slice(0, 300)}`); });
    await page.addInitScript(() => { let last = ""; setInterval(() => { try { const s = window.snapeye && window.snapeye.state(); if (!s) return; const t = `[state] phase=${s.phase} message="${s.message || ""}" items=${(s.items || []).length}`; if (t !== last) { last = t; console.log(t); } } catch {} }, 300); });
  }
  if (init) await page.addInitScript(init);
  await page.goto(base + path);
  if (wait) await page.waitForSelector(wait, { state: "attached" });
  return page;
}

/** What this engine, in this page, can do (the page's own detection). */
// Does a canvas stream stand in for the screen on this engine? (WebKitGTK on Linux can hand back a stream that never produces a frame.)
export const screenWorks = (page) => page.evaluate(async () => {
  if (!window.snapeye.state().capabilities.screen) return false;
  try {
    const s = await navigator.mediaDevices.getDisplayMedia({ video: true });
    const v = document.createElement("video"); v.muted = true; v.playsInline = true; v.srcObject = s;
    v.play().catch(() => {});
    const ok = await new Promise((res) => { const t = setTimeout(() => res(false), 4000); const poll = () => v.videoWidth ? (clearTimeout(t), res(true)) : setTimeout(poll, 100); poll(); });
    s.getTracks().forEach((x) => x.stop());
    return ok;
  } catch { return false; }
});
export const caps = (page) => page.evaluate(() => window.snapeye.state().capabilities);
