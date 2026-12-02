// Screenshots of the browser client for looking at it: node shot.mjs OUT_DIR [state]
import { chromium } from "playwright-core";
import http from "node:http";
import { readFile, mkdir } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
const root = join(fileURLToPath(new URL(".", import.meta.url)), "..", "docs");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png" };
const server = http.createServer(async (req, res) => {
  const p = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname));
  try { const f = p.endsWith("/") ? join(root, p, "index.html") : join(root, p); res.writeHead(200, { "Content-Type": types[extname(f)] || "application/octet-stream" }).end(await readFile(f)); }
  catch { res.writeHead(404).end(); }
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const base = `http://127.0.0.1:${server.address().port}/app/`;
const out = process.argv[2] || "/tmp/snapeye-shots"; await mkdir(out, { recursive: true });
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined,
  args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--disable-features=WebRtcHideLocalIpsWithMdns"] });
const fakeScreen = () => {
  const c = document.createElement("canvas"); c.width = 1600; c.height = 900; const g = c.getContext("2d");
  const draw = () => { const gr = g.createLinearGradient(0, 0, 1600, 900); gr.addColorStop(0, "#1d2b64"); gr.addColorStop(1, "#f8cdda"); g.fillStyle = gr; g.fillRect(0, 0, 1600, 900);
    g.fillStyle = "rgba(255,255,255,.9)"; g.fillRect(120, 120, 700, 420); g.fillStyle = "#222"; g.font = "48px sans-serif"; g.fillText("A window on the screen", 160, 220); requestAnimationFrame(draw); };
  draw(); navigator.mediaDevices.getDisplayMedia = async () => c.captureStream(30);
};
for (const [name, vw, vh, scheme] of [["desktop-light", 1360, 1000, "light"], ["desktop-dark", 1360, 1000, "dark"], ["mobile", 390, 844, "light"]]) {
  const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, colorScheme: scheme, permissions: ["camera", "microphone"], deviceScaleFactor: 1 });
  const page = await ctx.newPage(); await page.addInitScript(fakeScreen);
  await page.goto(base); await page.waitForSelector("#controls", { state: "attached" }); await page.waitForTimeout(400);
  await page.screenshot({ path: `${out}/${name}-idle.png`, fullPage: true });
  if (name !== "mobile" && process.argv[3] !== "idle") {
    await page.evaluate(() => window.snapeye.press("screenshot")); await page.waitForTimeout(900);
    await page.screenshot({ path: `${out}/${name}-review.png`, fullPage: true });
    await page.evaluate(() => window.snapeye.press("save")); await page.waitForTimeout(300);
    await page.evaluate(() => window.snapeye.setOption("webcam", true));
    await page.evaluate(() => window.snapeye.press("record")); await page.waitForTimeout(2200);
    await page.screenshot({ path: `${out}/${name}-recording.png`, fullPage: true });
    await page.evaluate(() => window.snapeye.press("record")); await page.waitForTimeout(1500);
    await page.screenshot({ path: `${out}/${name}-done.png`, fullPage: true });
  }
  await ctx.close();
}
await browser.close(); server.close();
