// Phone-sized screens: the tab bar, both panels, no sideways scrolling, tap targets big enough,
// and the phone camera page. (BROWSER=chromium|firefox|webkit)
import { engineName, fakeScreen, hasFakeDevices, launch, newPage, reporter, screenWorks, serve } from "./harness.mjs";

const { server, base } = await serve();
const r = reporter("mobile");
const { check } = r;
const browser = await launch();
// Firefox cannot emulate a touch phone (isMobile); it still gets the narrow viewport.
const touch = engineName === "firefox" ? {} : { isMobile: true, hasTouch: true };
const overflow = (page) => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

// A real link from a host page, so the camera page has an offer to answer.
async function phoneLink() {
  const host = await newPage(browser, base, { init: fakeScreen }, r);
  await host.evaluate(() => { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); });
  if (!(await host.getByRole("button", { name: "Connect a phone" }).count())) { await host.context().close(); return null; }   // no recorder here, so no phone option
  await host.getByRole("button", { name: "Connect a phone" }).click();
  await host.waitForFunction(() => window.snapeye.state().phone.url);
  return { host, link: await host.evaluate(() => window.snapeye.state().phone.url) };
}
const box = (page, sel) => page.locator(sel).first().boundingBox();

for (const [label, width, height] of [["phone", 390, 844], ["small phone", 320, 568], ["tablet", 768, 1024]]) {
  const page = await newPage(browser, base, { init: fakeScreen, viewport: { width, height }, ctxOpts: touch }, r);
  const tabs = page.locator(".tabbar");
  check(await tabs.isVisible(), `${label} (${width}px): the tab bar is shown`, `${label}: no tab bar`);
  check(await overflow(page) <= 0, `${label}: nothing scrolls sideways`, `${label}: ${await overflow(page)}px of sideways overflow`);
  const tb = await box(page, ".tabbar button");
  check(tb.height >= 44 && tb.width >= 44, `${label}: tab buttons are at least 44px (${Math.round(tb.width)}x${Math.round(tb.height)})`, `${label}: tab button ${tb.width}x${tb.height}`);
  const bar = await box(page, ".tabbar");
  check(Math.abs(bar.y + bar.height - height) <= 1, `${label}: the tab bar sits at the bottom edge`, `${label}: tab bar ends at ${bar.y + bar.height} of ${height}`);
  const c = await page.evaluate(() => window.snapeye.state().capabilities);
  if (c.screen) {
    const ch = await box(page, ".choice");
    check(ch.height >= 44 && ch.x >= 0 && ch.x + ch.width <= width, `${label}: capture choices fit and are tall enough`, `${label}: choice box ${JSON.stringify(ch)}`);
  }
  // Settings
  await (touch.hasTouch ? page.tap('.tabbar button[data-go="settings"]') : page.click('.tabbar button[data-go="settings"]'));
  check(await page.locator("#inspector").isVisible() && !(await page.locator("#p-capture").isVisible()), `${label}: Settings replaces Capture`, `${label}: Settings did not take over`);
  check(await page.locator('.tabbar button[data-go="settings"]').getAttribute("aria-pressed") === "true" && await page.locator('.tabbar button[data-go="capture"]').getAttribute("aria-pressed") === "false", `${label}: the tab bar shows where you are`, `${label}: aria-pressed wrong`);
  check(await overflow(page) <= 0, `${label}: Settings does not scroll sideways`, `${label}: Settings overflows by ${await overflow(page)}px`);
  const sw = page.locator("#inspector input[type=checkbox]").first();
  if (await sw.count()) { const sb = await page.locator("#inspector .switch").first().boundingBox(); check(sb.height >= 24 && sb.width >= 24, `${label}: switches are big enough to hit`, `${label}: switch ${sb.width}x${sb.height}`); }
  await page.click('.tabbar button[data-go="capture"]');
  check(await page.locator("#p-capture").isVisible() && !(await page.locator("#inspector").isVisible()), `${label}: Capture comes back`, `${label}: Capture did not return`);
  await page.context().close();
}

// A desktop window has no tab bar and shows both panels.
{
  const page = await newPage(browser, base, { init: fakeScreen, viewport: { width: 1280, height: 800 } }, r);
  check(!(await page.locator(".tabbar").isVisible()), "desktop: no tab bar", "desktop: the tab bar is shown");
  check(await page.locator("#inspector").isVisible() && await page.locator("#p-capture").isVisible(), "desktop: capture and settings side by side", "desktop: a panel is missing");
  await page.context().close();
}

// The screenshot review and the library on a phone
{
  const page = await newPage(browser, base, { init: fakeScreen, viewport: { width: 390, height: 844 }, ctxOpts: touch }, r);
  const c = await page.evaluate(() => window.snapeye.state().capabilities);
  if (c.screen && await screenWorks(page)) {
    await page.getByRole("button", { name: "Take a screenshot" }).click();
    await page.waitForFunction(() => document.getElementById("shot-img")?.naturalWidth > 0);
    check(await overflow(page) <= 0, "review on a phone does not scroll sideways", `review overflows by ${await overflow(page)}px`);
    const save = await box(page, ".review-foot .btn2.primary");
    check(save.height >= 40 && save.x + save.width <= 390, `Save is easy to hit and on screen (${Math.round(save.width)}x${Math.round(save.height)})`, `Save box ${JSON.stringify(save)}`);
  } else r.skip("review on a phone: no screen stand-in on this engine");
  await page.context().close();
}

// The guest page (opened from an invite link)
for (const [w, h] of [[390, 844], [320, 568]]) {
  const page = await newPage(browser, base, { viewport: { width: w, height: h }, ctxOpts: touch, path: "guest/", wait: "#allow" }, r);
  check(await page.locator("h1").innerText() === "Join the call", `guest page (${w}px): says what it is for`, "guest page: wrong heading");
  check(await overflow(page) <= 0, `guest page (${w}px): nothing scrolls sideways`, `guest page overflows by ${await overflow(page)}px`);
  const al = await box(page, "#allow");
  check(al.height >= 44 && al.x >= 0 && al.x + al.width <= w, `guest page (${w}px): the allow button is big and on screen (${Math.round(al.width)}x${Math.round(al.height)})`, `allow box ${JSON.stringify(al)}`);
  const nm = await box(page, "#name");
  check(nm.height >= 44 && nm.x >= 0 && nm.x + nm.width <= w, `guest page (${w}px): the name field is easy to hit`, `name box ${JSON.stringify(nm)}`);
  await page.context().close();
}

// The phone camera page (opened from the link on the computer)
{
  const page = await newPage(browser, base, { viewport: { width: 390, height: 844 }, ctxOpts: touch, path: "camera/", wait: "#start" }, r);
  check(await page.locator("h1").innerText() === "Use this phone as a camera", "camera page: says what it is for", "camera page: wrong heading");
  check(await overflow(page) <= 0, "camera page: nothing scrolls sideways", `camera page overflows by ${await overflow(page)}px`);
  const st = await box(page, "#start");
  check(st.height >= 44 && st.x >= 0 && st.x + st.width <= 390, `camera page: Start the camera is big and on screen (${Math.round(st.width)}x${Math.round(st.height)})`, `Start box ${JSON.stringify(st)}`);
  if (hasFakeDevices) {
    const { link } = await phoneLink();
    await page.goto(link);
    await page.reload();
    await page.waitForFunction(() => !document.getElementById("start").disabled);
    await page.context().grantPermissions(["camera", "microphone"]).catch(() => {});
    await page.click("#start");
    await page.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }).catch(() => {});
    const code = await page.inputValue("#code");
    check(code.length > 50 && await page.locator("#answer").isVisible(), "camera page: starting the camera shows the code to copy", "camera page: no code appeared");
    check(await overflow(page) <= 0, "camera page: the code step fits the screen too", `code step overflows by ${await overflow(page)}px`);
    const cp = await box(page, "#copy");
    check(cp.x + cp.width <= 390, "camera page: Copy the code is on screen", `Copy box ${JSON.stringify(cp)}`);
  } else r.skip("camera page start flow: needs a fake camera, which WebKit does not have; the page's refusal message is checked instead");
  await page.context().close();
}
// With the camera refused, the page says so in plain words
{
  const page = await newPage(browser, base, { init: () => { navigator.mediaDevices.getUserMedia = async () => { throw Object.assign(new Error("x"), { name: "NotAllowedError" }); }; }, viewport: { width: 390, height: 844 }, ctxOpts: touch, path: "camera/", wait: "#start" }, r);
  const made = await phoneLink();
  if (!made) r.skip("camera page refusal: this engine cannot host a phone link (no recorder), so the page has no offer to answer");
  else {
  await page.goto(made.link); await page.reload(); await page.waitForFunction(() => !document.getElementById("start").disabled);
  await page.click("#start");
  await page.waitForFunction(() => /refused/i.test(document.getElementById("note").textContent), null, { timeout: 8000 }).catch(() => {});
  check(/refused/i.test(await page.locator("#note").innerText()), "camera page: a refused camera is explained", `camera page note: "${await page.locator("#note").innerText()}"`);
  }
  await page.context().close();
}

await browser.close();
server.close();
process.exit(r.done());
