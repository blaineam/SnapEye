// Installable, offline after the first visit, and updates cleanly: the manifest, the service worker,
// and the page loading with the network gone. (BROWSER=chromium|firefox|webkit)
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { engineName, launch, newPage, reporter, root, serve } from "./harness.mjs";

const hooks = {};
const { server, base, origin } = await serve(hooks);
const r = reporter("pwa");
const { check } = r;
const browser = await launch();

// ---- the manifest
{
  const page = await newPage(browser, base, {}, r);
  const href = await page.locator('link[rel="manifest"]').getAttribute("href");
  check(href === "manifest.webmanifest", "the page links its manifest", `manifest link is ${href}`);
  const res = await page.request.get(new URL(href, base).href);
  check(res.ok() && /manifest\+json/.test(res.headers()["content-type"] || ""), "the manifest is served as a manifest", `manifest answered ${res.status()} ${res.headers()["content-type"]}`);
  const m = await res.json();
  check(m.name === "SnapEye" && m.short_name === "SnapEye", "it has a name and short name", `names: ${m.name}/${m.short_name}`);
  check(m.display === "standalone" && m.start_url === "./" && m.scope === "./", "it opens standalone inside its own scope", `display ${m.display}, start ${m.start_url}, scope ${m.scope}`);
  check(/^#[0-9a-f]{6}$/i.test(m.theme_color) && /^#[0-9a-f]{6}$/i.test(m.background_color), "it has theme and background colours", "missing colours");
  const sizes = m.icons.map((i) => i.sizes);
  check(sizes.includes("192x192") && sizes.includes("512x512"), "it has 192 and 512 pixel icons", `icons ${sizes}`);
  for (const icon of m.icons) {
    const bytes = await readFile(join(root, "app", icon.src));
    const [w, h] = [bytes.readUInt32BE(16), bytes.readUInt32BE(20)];
    check(`${w}x${h}` === icon.sizes && bytes.subarray(1, 4).toString() === "PNG", `${icon.src} really is ${icon.sizes}`, `${icon.src} is ${w}x${h}, manifest says ${icon.sizes}`);
  }
  check(await page.locator('meta[name="theme-color"]').count() === 1, "the page sets a theme colour", "no theme-color meta");
  if (engineName === "chromium") {
    const cdp = await page.context().newCDPSession(page);
    const all = (await cdp.send("Page.getInstallabilityErrors")).installabilityErrors;
    // Playwright contexts are incognito, so Chromium always adds "in-incognito"; it says nothing about the manifest, icons or service worker.
    const installabilityErrors = all.filter((e) => e.errorId !== "in-incognito");
    check(installabilityErrors.length === 0, "Chromium finds no reason it can't be installed", `installability: ${JSON.stringify(installabilityErrors)}`);
  } else r.info("installability is Chromium's own check; here the manifest fields above are what can be tested");
  await page.context().close();
}

// ---- the service worker, offline, and an update
{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
  await page.goto(base);
  await page.waitForSelector("#controls", { state: "attached" });
  const scope = await page.evaluate(async () => (await navigator.serviceWorker.ready).scope);
  check(scope === base, `the service worker is active, scoped to the app (${scope})`, `scope is ${scope}`);
  await page.reload();   // now the worker controls the page
  await page.waitForFunction(() => !!navigator.serviceWorker.controller);
  const files = await page.evaluate(async () => { const out = {}; for (const k of await caches.keys()) out[k] = (await (await caches.open(k)).keys()).map((q) => new URL(q.url).pathname); return out; });
  const names = Object.keys(files);
  check(names.length === 1 && /^snapeye-app-/.test(names[0]), `one cache holds the app (${names})`, `caches: ${names}`);
  const have = files[names[0]].map((p) => p.replace(/.*\/app\//, "app/"));
  for (const need of ["app.js", "engine.js", "lib.js", "phone.js", "app.css", "camera/camera.js"]) check(have.some((p) => p.endsWith(need)), `${need} is kept for offline use`, `${need} missing from ${have}`);

  // The network goes away: the browser's offline switch, and the server hanging up on everything.
  await ctx.setOffline(true);
  hooks.down = true;
  await page.goto(base);
  await page.waitForSelector("#controls", { state: "attached" });
  check(await page.locator("#controls .choice, #controls .empty-state").count() > 0, "offline, the app still opens and draws its screen", "the offline page is empty");
  check(await page.title() === "SnapEye in your browser", "with its own title, not an error page", `title is "${await page.title()}"`);
  await page.goto(base + "camera/");
  check(await page.locator("#start").count() === 1, "and the phone camera page opens offline too", "the phone camera page failed offline");
  await page.goto(origin + "/app/app.css");
  check((await page.content()).includes("appshell") || (await page.content()).includes(".choice"), "its stylesheet comes from the cache", "the stylesheet was not cached");
  hooks.down = false;
  await ctx.setOffline(false);

  // An update: the server now has a new worker (a new cache name); the old cache is cleaned out.
  hooks.sw = (src) => src.replace("snapeye-app-v1", "snapeye-app-v2");
  await page.goto(base);
  await page.evaluate(async () => { const reg = await navigator.serviceWorker.ready; await reg.update(); });
  const keys = () => page.evaluate(async () => (await caches.keys()).join());
  for (let i = 0; i < 60 && (await keys()) !== "snapeye-app-v2"; i++) await page.waitForTimeout(250);
  const after = await keys();
  check(after === "snapeye-app-v2", "an updated worker takes over and removes the old cache", `caches after update: ${after}`);
  await page.reload();
  await page.waitForSelector("#controls", { state: "attached" });
  check(await page.locator("#controls .choice, #controls .empty-state").count() > 0, "and the app still works after the update", "the app broke after the update");
  await ctx.close();
}

await browser.close();
server.close();
process.exit(r.done());
