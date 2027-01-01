// Accessibility: automated axe-core checks (light and dark) on every state, keyboard-only
// operation, focus order and focus visibility, the About dialog, and reduced motion.
import { createRequire } from "node:module";
import { engineName, fakeScreen, launch, newPage, noScreen, reporter, screenWorks, serve } from "./harness.mjs";

const axePath = createRequire(import.meta.url).resolve("axe-core/axe.min.js");
const { server, base } = await serve();
const r = reporter("a11y");
const { check } = r;
const browser = await launch();
const mk = (init, extra = {}) => newPage(browser, base, { init, ...extra }, r);

async function axe(page, label) {
  if (!(await page.evaluate(() => !!window.axe))) await page.addScriptTag({ path: axePath });
  const res = await page.evaluate(() => axe.run(document, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] } }));
  const bad = res.violations.map((v) => `${v.id} (${v.impact}): ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(" | ")}`);
  check(bad.length === 0, `${label}: no axe violations`, `${label}: ${bad.join("; ")}`);
}

// Each state, reached the way a person reaches it. A state an engine can't reach says so.
const STATES = {
  idle: async () => ({ page: await mk(fakeScreen) }),
  review: async () => {
    const page = await mk(fakeScreen);
    if (!(await screenWorks(page))) return null;
    await page.getByRole("button", { name: "Take a screenshot" }).click();
    await page.waitForFunction(() => document.getElementById("shot-img")?.naturalWidth > 0);
    return { page };
  },
  recording: async () => {
    const page = await mk(fakeScreen);
    const c = await page.evaluate(() => window.snapeye.state().capabilities);
    if (!c.screen || !c.record) return null;
    await page.evaluate(() => window.snapeye.setOption("system_audio", false));
    await page.getByRole("button", { name: "Start recording" }).click();
    await page.waitForFunction(() => window.snapeye.state().live, null, { timeout: 15000 });
    return { page, stop: () => page.getByRole("button", { name: "Stop recording" }).click() };
  },
  "phone-flow": async () => {
    const page = await mk(fakeScreen);
    const ok = await page.evaluate(() => { try { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); return window.snapeye.state().options.some((o) => o.id === "phone_camera"); } catch { return false; } });
    if (!ok) return null;
    await page.getByRole("button", { name: "Connect a phone" }).click();
    await page.waitForFunction(() => window.snapeye.state().phone.url);
    return { page };
  },
  unsupported: async () => ({ page: await mk(noScreen) }),
  "about-dialog": async () => { const page = await mk(fakeScreen); await page.click("#about-open"); return { page }; },
};

for (const [name, reach] of Object.entries(STATES)) {
  for (const scheme of ["light", "dark"]) {
    const made = await reach();
    if (!made) { r.skip(`${name}/${scheme}: this engine cannot reach the state (no recorder, screen stand-in or WebRTC)`); continue; }
    await made.page.emulateMedia({ colorScheme: scheme });
    await made.page.waitForTimeout(450);
    await axe(made.page, `${name} (${scheme})`);
    if (made.stop) await made.stop();
    await made.page.context().close();
  }
}
// the Settings panel (the small-screen view) and the phone camera page
for (const scheme of ["light", "dark"]) {
  const page = await newPage(browser, base, { init: fakeScreen, viewport: { width: 390, height: 844 }, colorScheme: scheme }, r);
  await page.click('.tabbar button[data-go="settings"]');
  await axe(page, `settings on a phone (${scheme})`);
  await page.context().close();
  const cam = await newPage(browser, base, { viewport: { width: 390, height: 844 }, colorScheme: scheme, path: "camera/", wait: "#start" }, r);
  await axe(cam, `phone camera page (${scheme})`);
  await cam.context().close();
  const guest = await newPage(browser, base, { viewport: { width: 390, height: 844 }, colorScheme: scheme, path: "guest/", wait: "#allow" }, r);
  await axe(guest, `guest page (${scheme})`);
  await guest.context().close();
}

// ---- keyboard only
{
  const page = await mk(fakeScreen);
  const c = await page.evaluate(() => window.snapeye.state().capabilities);
  const order = [];
  const describe = () => page.evaluate(() => { const e = document.activeElement; const cs = getComputedStyle(e); return { name: (e.getAttribute("aria-label") || e.innerText || e.id || e.tagName).trim().replace(/\s+/g, " ").slice(0, 40), ring: (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0) || cs.boxShadow !== "none", tag: e.tagName, visible: !!(e.offsetWidth || e.offsetHeight) }; });
  const tabKey = engineName === "webkit" ? "Alt+Tab" : "Tab";    // Safari/WebKit tabs to links and buttons only with Option held
  for (let i = 0; i < 12; i++) { await page.keyboard.press(tabKey); order.push(await describe()); }
  r.info(`focus order: ${order.map((o) => o.name).join(" > ")}`);
  check(order.slice(0, 3).map((o) => o.name).join("|").startsWith("SnapEye website|About"), "focus starts at the top bar, in reading order (brand, About)", `focus began ${order.slice(0, 3).map((o) => o.name)}`);
  if (c.screen) check(order.some((o) => /Take a screenshot/.test(o.name)), "the capture choices are reachable by Tab", "Take a screenshot was never focused");
  check(order.every((o) => o.visible), "focus never lands on something invisible", `invisible focus: ${order.filter((o) => !o.visible).map((o) => o.name)}`);
  check(order.filter((o) => o.tag === "BUTTON" || o.tag === "A").every((o) => o.ring), "every focused button and link shows a ring", `no ring on: ${order.filter((o) => !o.ring).map((o) => o.name)}`);
  await page.context().close();
}
{
  const page = await mk(fakeScreen);
  const c = await page.evaluate(() => window.snapeye.state().capabilities);
  if (c.screen && await screenWorks(page)) {
    // Tab to the screenshot choice, Enter takes it, focus stays in the stage, Tab to Save, Enter saves.
    const tabKey = engineName === "webkit" ? "Alt+Tab" : "Tab";
    for (let i = 0; i < 12; i++) { await page.keyboard.press(tabKey); if (/Take a screenshot/.test(await page.evaluate(() => document.activeElement.innerText))) break; }
    await page.keyboard.press("Enter");
    await page.waitForFunction(() => window.snapeye.state().phase === "review");
    const inStage = await page.evaluate(() => document.getElementById("controls").contains(document.activeElement));
    check(inStage, "after the screenshot, keyboard focus stays in the stage (not lost)", "focus was lost when the screen changed");
    const [dl] = await Promise.all([page.waitForEvent("download"), page.keyboard.press("Enter")]);
    check(/^SnapEye[ _].*\.png$/.test(dl.suggestedFilename()), "Enter saves it", "Enter did not save");
    await page.waitForFunction(() => window.snapeye.state().phase === "idle");
    // The single-key shortcuts
    await page.locator("body").click({ position: { x: 5, y: 5 } });
    await page.keyboard.press("s");
    await page.waitForFunction(() => window.snapeye.state().phase === "review");
    await page.keyboard.press("Escape");
    await page.waitForFunction(() => window.snapeye.state().phase === "idle");
    check(true, "S takes a screenshot and Esc discards it", "");
  } else r.skip("keyboard flow: no screen stand-in on this engine");
  // About opens with focus inside, closes with Esc, and focus returns to the button.
  await page.focus("#about-open");
  await page.keyboard.press("Enter");
  check(await page.evaluate(() => document.getElementById("about").open && document.getElementById("about").contains(document.activeElement)), "About opens with focus inside it", "About did not take focus");
  await page.keyboard.press("Escape");
  check(await page.evaluate(() => !document.getElementById("about").open && document.activeElement.id === "about-open"), "Esc closes About and focus returns", "focus not restored after closing About");
  await page.context().close();
}

// ---- reduced motion: nothing animates or transitions
{
  const page = await mk(fakeScreen, { reducedMotion: "reduce" });
  const c = await page.evaluate(() => window.snapeye.state().capabilities);
  if (c.screen && await screenWorks(page)) { await page.getByRole("button", { name: "Take a screenshot" }).click(); await page.waitForFunction(() => window.snapeye.state().phase === "review"); }
  const moving = await page.evaluate(() => [...document.querySelectorAll("*")].filter((e) => { const cs = getComputedStyle(e); const secs = (v) => Math.max(...v.split(",").map((x) => parseFloat(x) || 0)); return (cs.animationName !== "none" && secs(cs.animationDuration) > 0.01) || secs(cs.transitionDuration) > 0.01; }).map((e) => e.className || e.tagName).slice(0, 5));
  check(moving.length === 0, "with reduced motion, nothing animates or transitions", `still moving: ${moving}`);
  const normal = await mk(fakeScreen);
  const some = await normal.evaluate(() => [...document.querySelectorAll("*")].some((e) => parseFloat(getComputedStyle(e).transitionDuration) > 0.01));
  check(some, "and without it, the page does have motion (so the check means something)", "no transitions found even without reduced motion");
  await page.context().close(); await normal.context().close();
}

await browser.close();
server.close();
process.exit(r.done());
