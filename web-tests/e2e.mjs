// Drives docs/app in a real Chromium: a screenshot (with a crop), a recording with the webcam
// overlay and a separate camera file, and the page's behaviour when the browser can't capture.
// Chromium's fake camera and microphone stand in for hardware; the screen is a canvas stream (the
// browser's own screen picker cannot be driven headlessly), so what is tested is SnapEye's code.
import { chromium } from "playwright-core";
import http from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(fileURLToPath(new URL(".", import.meta.url)), "..", "docs");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png" };
const server = http.createServer(async (req, res) => {
  const p = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
  try {
    const file = p.endsWith("/") ? join(root, p, "index.html") : join(root, p);
    const body = await readFile(file);
    res.writeHead(200, { "Content-Type": types[extname(file)] || "application/octet-stream" }).end(body);
  } catch { res.writeHead(404).end("not found"); }
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const base = `http://127.0.0.1:${server.address().port}/app/`;

let failures = 0;
const check = (ok, good, bad) => { console.log(`${ok ? "ok  " : "FAIL"}  ${ok ? good : bad}`); if (!ok) failures++; };

// A screen to share: solid red, with a white square moving across it so the picture changes.
const fakeScreen = () => {
  const c = document.createElement("canvas");
  c.width = 1280; c.height = 720;
  const g = c.getContext("2d");
  let t = 0;
  const draw = () => { g.fillStyle = "#c01818"; g.fillRect(0, 0, 1280, 720); g.fillStyle = "#fff"; g.fillRect((t += 6) % 1100, 300, 80, 80); requestAnimationFrame(draw); };
  draw();
  navigator.mediaDevices.getDisplayMedia = async () => c.captureStream(30);
};

const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.CHROMIUM_PATH || undefined,   // CI downloads the matching browser
  args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required", "--disable-features=WebRtcHideLocalIpsWithMdns"],
});

async function newPage(init) {
  const ctx = await browser.newContext({ acceptDownloads: true, viewport: { width: 1280, height: 900 }, permissions: ["camera", "microphone"] });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => { console.log("page error:", e.message); failures++; });
  if (init) await page.addInitScript(init);
  await page.goto(base);
  await page.waitForSelector("#controls", { state: "attached" });
  return page;
}

// ---- screenshot, crop, save
{
  const page = await newPage(fakeScreen);
  check(await page.locator("#controls button").count() >= 2, "the page offers a screenshot and recording", "no controls were offered");
  await page.getByRole("button", { name: "Take a screenshot" }).click();
  await page.waitForSelector("#shot-img[src]");
  await page.waitForFunction(() => document.getElementById("shot-img").naturalWidth > 0);
  const dims = await page.evaluate(() => [document.getElementById("shot-img").naturalWidth, document.getElementById("shot-img").naturalHeight]);
  check(dims[0] === 1280 && dims[1] === 720, `the screenshot is the full ${dims.join("x")}`, `the screenshot is ${dims.join("x")}, wanted 1280x720`);
  const box = await page.locator("#shot-img").boundingBox();
  await page.mouse.move(box.x + box.width * 0.1, box.y + box.height * 0.1);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.6, { steps: 5 });
  await page.mouse.up();
  await page.waitForFunction(() => window.snapeye.state().preview.width < 1280);
  const crop = await page.evaluate(() => { const p = window.snapeye.state().preview; return [p.width, p.height]; });
  check(Math.abs(crop[0] - 512) <= 2 && Math.abs(crop[1] - 360) <= 2, `dragging crops it (${crop.join("x")})`, `the crop is ${crop.join("x")}, wanted about 512x360`);
  const [download] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Save" }).click()]);
  check(/^SnapEye \d{4}-\d\d-\d\d at \d\d\.\d\d\.\d\d\.png$/.test(download.suggestedFilename()), `it saves as "${download.suggestedFilename()}"`, `odd file name ${download.suggestedFilename()}`);
  const path = await download.path();
  const head = (await readFile(path)).subarray(0, 8).toString("hex");
  check(head === "89504e470d0a1a0a", "and the file is a real PNG", `not a PNG: ${head}`);
  await page.context().close();
}

// ---- recording with the webcam overlay, the mic, and a separate camera file
{
  const page = await newPage(fakeScreen);
  const mime = await page.evaluate(() => window.snapeye.state().options.find((o) => o.id === "_note") ? "webm" : "mp4");
  console.log(`    (info) this Chromium records ${mime}`);
  for (const [id, v] of [["webcam", true], ["microphone", true], ["separate_file", true], ["corner", "bottom_right"], ["system_audio", false]]) await page.evaluate(([i, x]) => window.snapeye.setOption(i, x), [id, v]);
  await page.getByRole("button", { name: "Start recording" }).click();
  await page.waitForFunction(() => window.snapeye.state().live, null, { timeout: 15000 });
  check(true, "recording starts with the webcam and microphone", "");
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
    v.currentTime = 1; await new Promise((r) => (v.onseeked = r));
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
{
  const ctx = await browser.newContext({ acceptDownloads: true, viewport: { width: 1280, height: 900 }, permissions: ["camera", "microphone"] });
  const host = await ctx.newPage();
  host.on("pageerror", (e) => { console.log("page error:", e.message); failures++; });
  await host.addInitScript(fakeScreen);
  await host.goto(base);
  await host.waitForSelector("#controls", { state: "attached" });
  await host.evaluate(() => { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); });
  await host.getByRole("button", { name: "Connect a phone" }).click();
  await host.waitForFunction(() => window.snapeye.state().phone.url);
  const url = await host.evaluate(() => window.snapeye.state().phone.url);
  check(/\/app\/camera\/#o=/.test(url), "the computer shows a link for the phone", `odd link ${url.slice(0, 60)}`);
  const phone = await ctx.newPage();
  phone.on("pageerror", (e) => { console.log("phone page error:", e.message); failures++; });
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
  const noScreen = () => { Object.defineProperty(navigator.mediaDevices, "getDisplayMedia", { value: undefined }); };
  const page = await newPage(noScreen);
  check(await page.locator("#controls button").count() === 0, "without screen capture (a phone browser, say) no capture buttons are shown", "capture buttons were shown with no screen capture");
  const status = await page.locator(".empty-state").innerText();
  check(/can't capture the screen/.test(status), `and it says why ("${status.replace(/\s+/g, " ").trim()}")`, `unhelpful message "${status}"`);
  await page.context().close();
}

await browser.close();
server.close();
console.log(failures ? `${failures} check(s) failed` : "all checks passed");
process.exit(failures ? 1 : 0);
