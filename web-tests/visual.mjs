// A visual regression guard: screenshots of the key states compared with baselines in
// web-tests/baselines/<browser>/, with a tolerance (anti-aliasing and font smoothing differ a little
// between runs, so a few stray pixels are fine; a moved button is not).
//
// Baselines are made on the CI runner, never on a developer's Mac: where one is missing, CI writes it
// and uploads the folder as an artifact (commit those). Elsewhere a missing baseline is a skip.
import { mkdirSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { PNG } from "pngjs";
import pixelmatch from "pixelmatch";
import { engineName, launch, newPage, noScreen, reporter, serve } from "./harness.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const baselines = join(here, "baselines", engineName);
const outDir = join(here, "out", engineName);
mkdirSync(outDir, { recursive: true });
const onCI = !!process.env.CI;
const TOLERANCE = { perPixel: 0.12, share: 0.004 };   // colour distance per pixel; share of pixels allowed to differ

const { server, base } = await serve();
const r = reporter("visual");
const browser = await launch();

// A still screen, so a screenshot is the same every time.
const stillScreen = () => {
  const c = document.createElement("canvas"); c.width = 1280; c.height = 720;
  const g = c.getContext("2d");
  const draw = () => { g.fillStyle = "#c01818"; g.fillRect(0, 0, 1280, 720); g.fillStyle = "#fff"; g.fillRect(300, 300, 80, 80); requestAnimationFrame(draw); };   // redrawn so the stream keeps delivering frames, but identical each time
  draw();
  if (navigator.mediaDevices && c.captureStream) navigator.mediaDevices.getDisplayMedia = async () => c.captureStream(30);
};

async function compare(name, page) {
  await page.waitForTimeout(250);
  const shot = await page.screenshot({ animations: "disabled", caret: "hide" });
  const file = join(baselines, `${name}.png`);
  if (!existsSync(file)) {
    if (onCI) { mkdirSync(baselines, { recursive: true }); writeFileSync(file, shot); r.info(`new baseline written: ${name}`); }
    else r.skip(`${name}: no baseline yet (they are made on CI)`);
    return;
  }
  const a = PNG.sync.read(readFileSync(file)), b = PNG.sync.read(shot);
  if (a.width !== b.width || a.height !== b.height) { writeFileSync(join(outDir, `${name}.actual.png`), shot); r.check(false, "", `${name}: size changed ${a.width}x${a.height} -> ${b.width}x${b.height}`); return; }
  const diff = new PNG({ width: a.width, height: a.height });
  const n = pixelmatch(a.data, b.data, diff.data, a.width, a.height, { threshold: TOLERANCE.perPixel });
  const share = n / (a.width * a.height);
  if (share > TOLERANCE.share) { writeFileSync(join(outDir, `${name}.actual.png`), shot); writeFileSync(join(outDir, `${name}.diff.png`), PNG.sync.write(diff)); }
  r.check(share <= TOLERANCE.share, `${name} matches its baseline (${(share * 100).toFixed(3)}% differ)`, `${name} differs from its baseline by ${(share * 100).toFixed(2)}% (limit ${TOLERANCE.share * 100}%); see web-tests/out/${engineName}/`);
}

for (const scheme of ["light", "dark"]) {
  const opts = (extra = {}) => ({ viewport: { width: 1280, height: 800 }, colorScheme: scheme, reducedMotion: "reduce", ...extra });
  let page = await newPage(browser, base, { init: stillScreen, ...opts() }, r);
  await compare(`idle-${scheme}`, page);
  if (await page.evaluate(() => window.snapeye.state().capabilities.screen)) {
    await page.getByRole("button", { name: "Take a screenshot" }).click();
    await page.waitForFunction(() => document.getElementById("shot-img")?.naturalWidth > 0);
    await compare(`review-${scheme}`, page);
  }
  await page.context().close();
  page = await newPage(browser, base, { init: noScreen, ...opts() }, r);
  await compare(`unsupported-${scheme}`, page);
  await page.context().close();
  page = await newPage(browser, base, { init: stillScreen, ...opts({ viewport: { width: 390, height: 844 } }) }, r);
  await compare(`phone-capture-${scheme}`, page);
  await page.click('.tabbar button[data-go="settings"]');
  await compare(`phone-settings-${scheme}`, page);
  await page.context().close();
  page = await newPage(browser, base, { ...opts({ viewport: { width: 390, height: 844 } }), path: "camera/", wait: "#start" }, r);
  await compare(`phone-camera-${scheme}`, page);
  await page.context().close();
}

await browser.close();
server.close();
process.exit(r.done());
