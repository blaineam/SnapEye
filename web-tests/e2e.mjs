// Drives docs/app in a real browser (BROWSER=chromium|firefox|webkit): a screenshot (with a crop),
// a recording with the webcam overlay and a separate camera file, a phone as the camera, and the
// page's behaviour when the browser can't capture. Fake devices stand in for hardware on Chromium
// and Firefox; the screen is a canvas stream (a browser's own screen picker cannot be driven
// headlessly), so what is tested is SnapEye's code. Where an engine lacks a piece (WebKit has no
// fake camera; any engine may lack MediaRecorder or MP4), the test asserts the page degrades:
// the unsupported control is hidden and the page says why. See web-tests/README.md.
import { readFile } from "node:fs/promises";
import { engineName, fakeScreen, hasFakeDevices, launch, newPage as np, noScreen, reporter, serve, caps, screenWorks } from "./harness.mjs";

const { server, base } = await serve();
const r = reporter("e2e");
const { check } = r;
const browser = await launch();
const newPage = (init) => np(browser, base, { init }, r);

// ---- screenshot, crop, save
{
  const page = await newPage(fakeScreen);
  const c = await caps(page);
  r.info(`capabilities: ${JSON.stringify(c)}`);
  if (!c.screen || !(await screenWorks(page))) {
    const hasScreen = c.screen;
    r.skip("screenshot flow: this engine cannot make a canvas stream that produces frames to stand in for the screen");
    if (hasScreen) r.info("the page still offers screen capture here; only the canvas stand-in is unusable, so the flow cannot be driven");
    else check(await page.locator("#controls .choice").count() === 0, "so the page offers no capture and says why", "capture offered without screen capture");
  } else {
  check(await page.locator("#controls button").count() >= 1, "the page offers a screenshot", "no controls were offered");
  await page.getByRole("button", { name: "Take a screenshot" }).click();
  await page.waitForSelector("#shot-img[src]");
  await page.waitForFunction(() => document.getElementById("shot-img").naturalWidth > 0);
  const dims = await page.evaluate(() => [document.getElementById("shot-img").naturalWidth, document.getElementById("shot-img").naturalHeight]);
  // Some engines (WebKit) hand back the canvas stream at their own size, so only the 16:9 shape is fixed.
  check(Math.abs(dims[0] / dims[1] - 16 / 9) < 0.01 && dims[0] >= 1280, `the screenshot is the full ${dims.join("x")}`, `the screenshot is ${dims.join("x")}, wanted 16:9 and at least 1280 wide`);
  const fullW = dims[0];
  const box = await page.locator("#shot-img").boundingBox();
  await page.evaluate(() => { window.__ptr = []; for (const t of ["pointerdown", "pointermove", "pointerup", "pointercancel"]) document.querySelector(".shot").addEventListener(t, (e) => window.__ptr.push(t)); });
  await page.mouse.move(box.x + box.width * 0.1, box.y + box.height * 0.1);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.6, { steps: 5 });
  await page.mouse.up();
  await page.waitForFunction((w) => window.snapeye.state().preview.width < w, fullW, { timeout: 10000 }).catch(async () => r.info(`crop did not happen; pointer events seen: ${JSON.stringify(await page.evaluate(() => window.__ptr))}`));
  const crop = await page.evaluate(() => { const p = window.snapeye.state().preview; return [p.width, p.height]; });
  const want = [dims[0] * 0.4, dims[1] * 0.5];
  check(Math.abs(crop[0] - want[0]) <= 3 && Math.abs(crop[1] - want[1]) <= 3, `dragging crops it (${crop.join("x")})`, `the crop is ${crop.join("x")}, wanted about ${Math.round(want[0])}x${Math.round(want[1])}`);
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Save" }).click()]);
  check(/^SnapEye[ _]\d{4}-\d\d-\d\d[ _]at[ _]\d\d\.\d\d\.\d\d\.png$/.test(download.suggestedFilename()), `it saves as "${download.suggestedFilename()}"`, `odd file name ${download.suggestedFilename()}`);
  const path = await download.path();
  const head = (await readFile(path)).subarray(0, 8).toString("hex");
  check(head === "89504e470d0a1a0a", "and the file is a real PNG", `not a PNG: ${head}`);
  }
  if (!c.record) {
    check(await page.getByRole("button", { name: "Start recording" }).count() === 0, "no recorder here, so recording is hidden", "recording is offered without a recorder");
    check(/Not available here:.*recording/i.test(await page.locator("#caps").innerText()), "and the footer says recording is unavailable", `the footer says "${await page.locator("#caps").innerText()}"`);
  }
  await page.context().close();
}

// ---- recording with the webcam overlay, the mic, and a separate camera file
const recordable = await (async () => { const p = await newPage(fakeScreen); const c = await caps(p); const ok = c.screen && c.record && hasFakeDevices && await screenWorks(p); await p.context().close(); return ok; })();
if (!recordable) r.skip("recording, webcam overlay and phone camera: needs MediaRecorder, a screen stand-in and fake camera devices, which this engine lacks");
if (recordable) {
  const page = await newPage(fakeScreen);
  const mime = await page.evaluate(() => window.snapeye.state().options.find((o) => o.id === "_note") ? "webm" : "mp4");
  console.log(`    (info) this Chromium records ${mime}`);
  for (const [id, v] of [["webcam", true], ["microphone", true], ["separate_file", true], ["corner", "bottom_right"], ["system_audio", false]]) await page.evaluate(([i, x]) => window.snapeye.setOption(i, x), [id, v]);
  await page.evaluate(() => { window.__gum = []; const g = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices); navigator.mediaDevices.getUserMedia = (c) => { window.__gum.push(c); return g(c); }; });
  await page.getByRole("button", { name: "Start recording" }).click();
  await page.waitForFunction(() => window.snapeye.state().live, null, { timeout: 15000 });
  check(true, "recording starts with the webcam and microphone", "");
  const audioAsk = await page.evaluate(() => (window.__gum.find((c) => c.audio) || {}).audio);
  check(audioAsk && audioAsk.noiseSuppression === true && audioAsk.echoCancellation === true, "the microphone is asked for with the browser's clean-up on", `microphone constraints were ${JSON.stringify(audioAsk)}`);
  await page.waitForTimeout(3500);
  const during = await page.evaluate(() => window.snapeye.state().status);
  check(/^Recording 0:0[2-9]/.test(during), `the clock runs (${during})`, `the clock says "${during}"`);
  await page.getByRole("button", { name: "Stop recording" }).click();
  await page.waitForFunction(() => window.snapeye.state().items.length >= 2, null, { timeout: 20000 });
  const items = await page.evaluate(() => window.snapeye.state().items.map((i) => ({ name: i.name, size: i.size })));
  check(items.length === 2 && items.some((i) => i.name.includes(" webcam.")), `two files: ${items.map((i) => i.name).join(" and ")}`, `unexpected files: ${JSON.stringify(items)}`);
  check(items.every((i) => i.size > 20000), `both have content (${items.map((i) => i.size).join(", ")} bytes)`, "a file is nearly empty");

  // Decode the main recording and look at it: red screen, with the camera in the bottom-right corner.
  const probe = await page.evaluate(async () => {
    const it = window.snapeye.state().items.find((i) => !i.name.includes(" webcam."));
    const v = document.createElement("video");
    v.muted = true; v.src = it.url;
    await new Promise((r, j) => { v.onloadeddata = r; v.onerror = () => j(new Error("the recording does not decode")); });
    // `seeked` fires before the frame at the new position is decoded and presented, so drawing right then can read a black canvas.
    // Ask for the next presented frame before seeking, then draw it (a 5 s ceiling only so a browser without the API cannot hang the run).
    const presented = new Promise((r) => { if (v.requestVideoFrameCallback) v.requestVideoFrameCallback(() => r()); setTimeout(r, 5000); });
    v.currentTime = 1; await new Promise((r) => (v.onseeked = r)); await presented;
    const c = document.createElement("canvas"); c.width = v.videoWidth; c.height = v.videoHeight;
    const g = c.getContext("2d"); g.drawImage(v, 0, 0);
    const px = (x, y) => Array.from(g.getImageData(x, y, 1, 1).data.slice(0, 3));
    return { w: v.videoWidth, h: v.videoHeight, topLeft: px(40, 40), camera: px(c.width - 120, c.height - 80) };
  });
  const near = (a, b) => a.every((v, i) => Math.abs(v - b[i]) < 60);
  check(probe.w === 1280 && probe.h === 720, `the recording is ${probe.w}x${probe.h}`, `the recording is ${probe.w}x${probe.h}`);
  check(near(probe.topLeft, [192, 24, 24]), `the screen is there (${probe.topLeft})`, `top-left is ${probe.topLeft}, wanted red`);
  check(!near(probe.camera, [192, 24, 24]), `the webcam is drawn in the corner (${probe.camera})`, `the corner is still the screen colour ${probe.camera}`);
  await page.context().close();
}

// ---- a phone as the camera: link, code back, connected, then recorded as the webcam
if (recordable) {
  const ctx = await browser.newContext({ acceptDownloads: true, viewport: { width: 1280, height: 900 }, permissions: engineName === "chromium" ? ["camera", "microphone"] : [] });
  const host = await ctx.newPage();
  host.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
  await host.addInitScript(fakeScreen);
  await host.goto(base);
  await host.waitForSelector("#controls", { state: "attached" });
  await host.evaluate(() => { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); });
  await host.getByRole("button", { name: "Connect a phone" }).click();
  await host.waitForFunction(() => window.snapeye.state().phone.url);
  const url = await host.evaluate(() => window.snapeye.state().phone.url);
  check(/\/app\/camera\/#o=/.test(url), "the computer shows a link for the phone", `odd link ${url.slice(0, 60)}`);
  const phone = await ctx.newPage();
  phone.on("pageerror", (e) => { console.log("phone page error:", e.message); r.failures++; });
  await phone.goto(url);
  await phone.getByRole("button", { name: "Start the camera" }).click();
  await phone.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 15000 });
  const code = await phone.inputValue("#code");
  check(code.length > 50, `the phone shows a code (${code.length} characters)`, "the phone showed no code");
  await host.fill("#phone-code", code);
  await host.getByRole("button", { name: "Connect", exact: true }).click();
  await host.waitForFunction(() => window.snapeye.state().phone.status === "connected", null, { timeout: 20000 });
  check(true, "the computer and phone connect", "");
  await host.waitForFunction(() => { const v = document.getElementById("phone-video"); return v.videoWidth > 0; }, null, { timeout: 15000 });
  const feed = await host.evaluate(() => { const v = document.getElementById("phone-video"); return [v.videoWidth, v.videoHeight, window.snapeye.state().phone.stream.getAudioTracks().length]; });
  check(feed[0] > 0 && feed[2] === 1, `the phone's picture arrives (${feed[0]}x${feed[1]}) with sound`, `feed ${feed}`);

  // Record with the phone as the webcam (and its microphone); the page must not ask this computer for a camera.
  await host.evaluate(() => { navigator.mediaDevices.getUserMedia = async () => { throw Object.assign(new Error("not here"), { name: "NotFoundError" }); }; });
  for (const [id, v] of [["webcam", true], ["microphone", true], ["system_audio", false]]) await host.evaluate(([i, x]) => window.snapeye.setOption(i, x), [id, v]);
  await host.getByRole("button", { name: "Start recording" }).click();
  await host.waitForFunction(() => window.snapeye.state().live, null, { timeout: 15000 });
  await host.waitForTimeout(3000);
  await host.getByRole("button", { name: "Stop recording" }).click();
  await host.waitForFunction(() => window.snapeye.state().items.length >= 1, null, { timeout: 20000 });
  const probe = await host.evaluate(async () => {
    const it = window.snapeye.state().items[0];
    const v = document.createElement("video"); v.muted = true; v.src = it.url;
    await new Promise((r, j) => { v.onloadeddata = r; v.onerror = () => j(new Error("does not decode")); });
    v.currentTime = 1; await new Promise((r) => (v.onseeked = r));
    const c = document.createElement("canvas"); c.width = v.videoWidth; c.height = v.videoHeight;
    const g = c.getContext("2d"); g.drawImage(v, 0, 0);
    return { size: it.size, camera: Array.from(g.getImageData(c.width - 120, c.height - 80, 1, 1).data.slice(0, 3)) };
  });
  check(probe.size > 20000 && probe.camera.some((x, i) => Math.abs(x - [192, 24, 24][i]) > 60), `the phone's picture is in the recording (${probe.camera})`, `corner is ${probe.camera}, size ${probe.size}`);
  await ctx.close();
}

// ---- opportunistic: features appear only where the platform has them
{
  const page = await newPage(noScreen);
  check(await page.locator("#controls button").count() === 0, "without screen capture (a phone browser, say) no capture buttons are shown", "capture buttons were shown with no screen capture");
  const status = await page.locator(".empty-state").innerText();
  check(await page.locator(".empty-state").isVisible(), "the unsupported state is shown", "no unsupported state");
  check(/can't capture the screen/.test(status), `and it says why ("${status.replace(/\s+/g, " ").trim()}")`, `unhelpful message "${status}"`);
  await page.context().close();
}

await browser.close();
server.close();
process.exit(r.done());
