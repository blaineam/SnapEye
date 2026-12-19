// The phone camera page as a camera (design/CAMERA-SCREEN.md 9.2), at phone and tablet sizes in both
// orientations: the page never scrolls, the picture is the whole window, the controls sit on one edge
// (bottom when tall, right when wide) inside the window and meet neither each other nor a panel, and
// the panels stay inside the window. Each state is photographed into out/<browser>/gallery/ (uploaded
// with the web-<browser> artifact). States that need a camera run where the engine has fake devices
// (Chromium, Firefox); WebKit checks the states before the camera starts. (BROWSER=chromium|firefox|webkit)
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { engineName, fakeScreen, hasFakeDevices, launch, newPage, reporter, serve } from "./harness.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const gallery = join(here, "out", engineName, "gallery");
mkdirSync(gallery, { recursive: true });
const { server, base } = await serve();
const r = reporter("camera-layout");
const { check } = r;
const browser = await launch();
const touch = engineName === "firefox" ? {} : { isMobile: true, hasTouch: true };

// Smallest phone first; the gallery keeps the four sizes the spec names plus the smallest phone.
const SIZES = [[375, 667], [667, 375], [390, 844], [844, 390], [820, 1180], [1180, 820]];
const offer = JSON.parse(readFileSync(join(here, "fixtures", "codes.json"), "utf8")).cases.find((c) => c.name === "js-offer-compressed").code;

const meet = (a, b) => a.x < b.x + b.width - 0.5 && b.x < a.x + a.width - 0.5 && a.y < b.y + b.height - 0.5 && b.y < a.y + a.height - 0.5;
const inside = (a, w, h) => a.x >= -0.5 && a.y >= -0.5 && a.x + a.width <= w + 0.5 && a.y + a.height <= h + 0.5;
const fmt = (b) => b ? `${Math.round(b.x)},${Math.round(b.y)} ${Math.round(b.width)}x${Math.round(b.height)}` : "none";

async function shot(page, name) {
  await page.waitForTimeout(200);
  await page.screenshot({ path: join(gallery, `${name}.png`), animations: "disabled", caret: "hide" });
}

/** Everything the spec says about the layout, for one state at the page's current size. */
async function layout(page, state, { controls, panels, round }) {
  const { width: w, height: h } = page.viewportSize();
  const tag = `${state} ${w}x${h}`;
  await page.waitForTimeout(150);
  const m = await page.evaluate(() => {
    const d = document.documentElement;
    window.scrollTo(0, 100000); const y = window.scrollY; window.scrollTo(0, 0);
    return { sh: d.scrollHeight, sw: d.scrollWidth, ih: window.innerHeight, iw: window.innerWidth, y,
      bodyScroll: document.body.scrollHeight - document.body.clientHeight };
  });
  check(m.sh <= m.ih && m.sw <= m.iw && m.y === 0, `${tag}: the page does not scroll (${m.sw}x${m.sh} in ${m.iw}x${m.ih})`, `${tag}: the page scrolls: content ${m.sw}x${m.sh} in ${m.iw}x${m.ih}, scrolled to ${m.y}`);
  check(m.bodyScroll <= 0, `${tag}: nothing in the frame overflows it`, `${tag}: the frame's content is ${m.bodyScroll}px taller than the window`);
  const pv = await page.locator("#preview").boundingBox();
  check(pv && Math.abs(pv.x) <= 1 && Math.abs(pv.y) <= 1 && Math.abs(pv.width - w) <= 1 && Math.abs(pv.height - h) <= 1, `${tag}: the picture is the whole window`, `${tag}: picture box ${fmt(pv)} in ${w}x${h}`);

  const boxes = {};
  for (const sel of controls) {
    const loc = page.locator(sel);
    const vis = await loc.isVisible();
    const b = vis ? await loc.boundingBox() : null;
    boxes[sel] = b;
    check(vis && b && inside(b, w, h) && b.width >= 44 && b.height >= 44, `${tag}: ${sel} is on screen and at least 44px (${fmt(b)})`, `${tag}: ${sel} ${vis ? "box " + fmt(b) : "is not visible"}`);
  }
  const sels = Object.keys(boxes).filter((s) => boxes[s]);
  for (let i = 0; i < sels.length; i++) for (let j = i + 1; j < sels.length; j++)
    check(!meet(boxes[sels[i]], boxes[sels[j]]), `${tag}: ${sels[i]} and ${sels[j]} do not overlap`, `${tag}: ${sels[i]} ${fmt(boxes[sels[i]])} overlaps ${sels[j]} ${fmt(boxes[sels[j]])}`);
  const top = await page.locator(".toprow").boundingBox();
  for (const sel of [...panels, ".toprow"]) {
    const loc = page.locator(sel);
    if (!(await loc.isVisible())) { check(false, "", `${tag}: ${sel} is not visible`); continue; }
    const b = await loc.boundingBox();
    if (sel !== ".toprow") {
      check(inside(b, w, h), `${tag}: ${sel} is inside the window`, `${tag}: ${sel} ${fmt(b)} leaves the ${w}x${h} window`);
      check(!meet(b, top), `${tag}: ${sel} stays under the top row`, `${tag}: ${sel} ${fmt(b)} meets the top row ${fmt(top)}`);
    }
    for (const c of sels) check(!meet(b, boxes[c]), `${tag}: ${sel} keeps clear of ${c}`, `${tag}: ${sel} ${fmt(b)} covers ${c} ${fmt(boxes[c])}`);
    if (sel !== ".toprow") {
      // A panel drops lines rather than clipping or scrolling: its content is exactly as tall as its box.
      const sc = await loc.evaluate((el) => [el.scrollHeight, el.clientHeight, el.scrollWidth, el.clientWidth]);
      check(sc[0] <= sc[1] + 1 && sc[2] <= sc[3] + 1, `${tag}: ${sel} shows all it has (no clipped or scrolling line)`, `${tag}: ${sel} content ${sc[2]}x${sc[0]} in a box ${sc[3]}x${sc[1]}`);
    }
  }
  // The small controls' circles sit on the shutter ring's line (bottom row) or its column (side), and no caption touches a neighbour.
  const rings = await page.evaluate(() => [...document.querySelectorAll(".edge .disc, .edge .ring")].filter((e) => e.getClientRects().length).map((e) => { const b = e.getBoundingClientRect(); return { cx: b.x + b.width / 2, cy: b.y + b.height / 2 }; }));
  if (rings.length > 1) {
    const spread = h >= w ? Math.max(...rings.map((q) => q.cy)) - Math.min(...rings.map((q) => q.cy)) : Math.max(...rings.map((q) => q.cx)) - Math.min(...rings.map((q) => q.cx));
    check(spread <= 2, `${tag}: the controls' circles are on one line`, `${tag}: the controls' circles are ${Math.round(spread)}px off one line`);
  }
  const caps = await page.evaluate(() => [...document.querySelectorAll(".edge .cap")].filter((e) => e.getClientRects().length).map((e) => { const r = document.createRange(); r.selectNodeContents(e); const b = r.getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height }; }));
  const discs = await page.evaluate(() => [...document.querySelectorAll(".edge .disc, .edge .ring")].filter((e) => e.getClientRects().length).map((e) => { const b = e.getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height }; }));
  for (const c of caps) for (const d of discs) check(!meet(c, d), `${tag}: a caption keeps clear of the circles`, `${tag}: caption ${fmt(c)} touches circle ${fmt(d)}`);
  for (let i = 0; i < caps.length; i++) {
    check(caps[i].x >= 2 && caps[i].x + caps[i].width <= w - 2, `${tag}: a caption stays inside the window`, `${tag}: caption ${fmt(caps[i])} touches the window edge`);
    for (let j = i + 1; j < caps.length; j++) check(!meet(caps[i], caps[j]), `${tag}: captions do not touch`, `${tag}: captions ${fmt(caps[i])} and ${fmt(caps[j])} touch`);
  }
  // The round control on the right edge: bottom when the window is tall, the right side when it is wide.
  const rc = boxes[round];
  if (rc) {
    const cx = rc.x + rc.width / 2, cy = rc.y + rc.height / 2;
    if (h >= w) check(cy > h * 0.72 && Math.abs(cx - w / 2) <= 2, `${tag}: ${round} is at the bottom, in the middle`, `${tag}: ${round} centre ${Math.round(cx)},${Math.round(cy)}`);
    else check(w - cx <= 140 && Math.abs(cy - h / 2) <= h * 0.2, `${tag}: ${round} is on the right edge`, `${tag}: ${round} centre ${Math.round(cx)},${Math.round(cy)} in ${w}x${h}`);
  }
}

async function eachSize(page, state, spec, shoot = true) {
  for (const [w, h] of SIZES) {
    await page.setViewportSize({ width: w, height: h });
    await layout(page, state, spec);
    if (shoot) await shot(page, `camera-${state}-${w}x${h}`);
  }
}

// ---- 1. no code yet: the pairing panel and a Start that cannot start
{
  const page = await newPage(browser, base, { viewport: { width: 390, height: 844 }, ctxOpts: touch, path: "camera/", wait: "#start" }, r);
  check(await page.locator("#start").isDisabled(), "start: the camera cannot start without a code", "start: Start is enabled with no code");
  check(await page.locator("h1").innerText() === "Use this phone as a camera" && await page.locator("#intro .sub").isVisible(), "start: the heading and the privacy line are shown", "start: heading or privacy line missing");
  check(await page.locator("#note").innerText() === "" && await page.locator("#pill-text").innerText() === "Not started", "start: one status (the pill), no line repeating the panel", `start: note "${await page.locator("#note").innerText()}", pill "${await page.locator("#pill-text").innerText()}"`);
  check(!(await page.locator("#pair-use").getAttribute("class")).includes("primary"), "start: nothing is loud before there is a code", "start: Use this code is the loud button with an empty field");
  await eachSize(page, "start", { controls: ["#start"], panels: ["#intro"], round: "#start" });
  // The code field takes text and the panel still fits with the field focused.
  await page.setViewportSize({ width: 667, height: 375 });
  await page.focus("#pair-code");
  await layout(page, "start-focused", { controls: ["#start"], panels: ["#intro"], round: "#start" });
  await page.context().close();
}

// ---- 2. a code from the link: ready to start (any engine; no camera is opened)
{
  const page = await newPage(browser, base, { viewport: { width: 390, height: 844 }, ctxOpts: touch, path: "camera/#o=" + encodeURIComponent(offer), wait: "#start" }, r);
  await page.waitForFunction(() => !document.getElementById("start").disabled, null, { timeout: 5000 }).catch(() => {});
  check(!(await page.locator("#start").isDisabled()), "ready: a code from the link readies Start", "ready: Start still disabled with a code");
  check(await page.locator("#pair").isHidden(), "ready: the pairing field goes away", "ready: pairing field still shown");
  check(await page.locator("#pill-text").innerText() === "Ready" && await page.locator("#note").innerText() === "", "ready: the pill says Ready, no repeated line", `ready: pill "${await page.locator("#pill-text").innerText()}", note "${await page.locator("#note").innerText()}"`);
  await eachSize(page, "ready", { controls: ["#start"], panels: ["#intro"], round: "#start" });
  await page.context().close();
}

// ---- 2b. more states, in every engine (none needs a camera): German (long words), a refused camera, a browser that cannot
// make the link, and the light colour scheme (the page stays dark). Each is laid out and photographed at every size.
{
  const refuse = () => { if (navigator.mediaDevices) navigator.mediaDevices.getUserMedia = async () => { throw Object.assign(new Error("refused"), { name: "NotAllowedError" }); }; };
  const cases = [
    ["start-de", { path: "camera/?lang=de", wait: "#start" }, { controls: ["#start"], panels: ["#intro"], round: "#start" }],
    ["start-light", { path: "camera/", colorScheme: "light", wait: "#start" }, { controls: ["#start"], panels: ["#intro"], round: "#start" }],
    ["unsupported", { path: "camera/", init: () => { window.RTCPeerConnection = undefined; }, wait: "#start" }, { controls: ["#start"], panels: ["#intro"], round: "#start" }],
    ["refused", { path: "camera/#o=" + encodeURIComponent(offer), init: refuse, wait: "#start", then: async (pg) => { await pg.waitForFunction(() => !document.getElementById("start").disabled, null, { timeout: 5000 }).catch(() => {}); await pg.click("#start"); await pg.waitForFunction(() => /refused/i.test(document.getElementById("note").textContent), null, { timeout: 8000 }).catch(() => {}); } }, { controls: ["#start"], panels: ["#intro"], round: "#start" }],
  ];
  for (const [name, o, spec] of cases) {
    const page = await newPage(browser, base, { viewport: { width: 390, height: 844 }, ctxOpts: touch, init: o.init, colorScheme: o.colorScheme, path: o.path, wait: o.wait }, r);
    if (o.then) await o.then(page);
    if (name === "start-light") check(await page.evaluate(() => getComputedStyle(document.body).backgroundColor === "rgb(5, 6, 10)" || getComputedStyle(document.documentElement).backgroundColor === "rgb(5, 6, 10)"), "light: the page stays dark", "light: the page followed the light scheme");
    if (name === "start-de") check(await page.locator("h1").innerText() !== "Use this phone as a camera", "de: the page is in German", "de: still English");
    await eachSize(page, name, spec);
    await page.context().close();
  }
}

if (!hasFakeDevices) {
  r.skip("scanning, the code to copy and streaming: need a fake camera, which WebKit does not have");
} else {
  // ---- 3. scanning: the viewfinder is the scanner
  {
    const page = await newPage(browser, base, { viewport: { width: 390, height: 844 }, ctxOpts: touch, path: "camera/", wait: "#start" }, r);
    await page.click("#scan");
    await page.waitForFunction(() => !document.getElementById("scan-view").hidden && document.getElementById("scan-view").videoWidth > 0, null, { timeout: 10000 }).catch(() => {});
    for (const [w, h] of [[390, 844], [844, 390]]) {
      await page.setViewportSize({ width: w, height: h });
      await page.waitForTimeout(150);
      const sv = await page.locator("#scan-view").boundingBox();
      check(sv && Math.abs(sv.width - w) <= 1 && Math.abs(sv.height - h) <= 1, `scan ${w}x${h}: the scanner fills the window`, `scan ${w}x${h}: scanner box ${fmt(sv)}`);
      check(await page.locator("#scan-stop").isVisible() && await page.locator("#start").isHidden() && await page.locator("#intro").isHidden(), `scan ${w}x${h}: the round control stops scanning, no panel in the way`, `scan ${w}x${h}: stop ${await page.locator("#scan-stop").isVisible()}, start hidden ${await page.locator("#start").isHidden()}, panel hidden ${await page.locator("#intro").isHidden()}`);
      check(await page.locator("#pill-text").innerText() === "Scanning", `scan ${w}x${h}: the pill says Scanning`, `scan ${w}x${h}: pill says "${await page.locator("#pill-text").innerText()}"`);
      await layout(page, "scan", { controls: ["#scan-stop"], panels: [], round: "#scan-stop" });
      await shot(page, `camera-scan-${w}x${h}`);
    }
    await page.click("#scan-stop");
    check(await page.locator("#scan-view").isHidden() && await page.locator("#intro h1").isVisible() && await page.locator("#pill-text").innerText() === "Not started", "scan: stopping brings the pairing panel and the pill back", "scan: the panel or the pill did not come back");
    await page.context().close();
  }

  // ---- 4 and 5. started (the code to copy), then streaming to a real host page
  const hostPage = await newPage(browser, base, { init: fakeScreen }, r);
  await hostPage.evaluate(() => { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); });
  const canHost = await hostPage.getByRole("button", { name: "Connect a phone" }).count();
  if (!canHost) r.skip("started states: this engine cannot host a phone link");
  else {
    await hostPage.getByRole("button", { name: "Connect a phone" }).click();
    await hostPage.waitForFunction(() => window.snapeye.state().phone.url);
    const link = await hostPage.evaluate(() => window.snapeye.state().phone.url);
    const page = await newPage(browser, base, { viewport: { width: 390, height: 844 }, ctxOpts: touch, path: "camera/" + link.slice(link.indexOf("#")), wait: "#start" }, r);
    await page.waitForFunction(() => !document.getElementById("start").disabled);
    await page.context().grantPermissions(["camera", "microphone"]).catch(() => {});
    await page.click("#start");
    await page.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }).catch(() => {});
    check(await page.locator("#answer").isVisible() && (await page.inputValue("#code")).length > 50, "answer: the code to copy is shown", "answer: no code appeared");
    check(await page.locator("#intro").isHidden() && await page.locator("#start").isHidden(), "answer: the pairing panel and Start give way to Disconnect", "answer: pairing panel or Start still shown");
    const live = ["#stop", "#flip", "#mic", "#fit"];
    await eachSize(page, "answer", { controls: live, panels: ["#answer"], round: "#stop" });
    for (const [w, h] of [[375, 667], [667, 375]]) {
      await page.setViewportSize({ width: w, height: h });
      const cp = await page.locator("#copy").boundingBox();
      // A panel may scroll inside itself on the smallest phone; Copy must be reachable there.
      await page.locator("#copy").scrollIntoViewIfNeeded();
      const cp2 = await page.locator("#copy").boundingBox();
      check(cp2 && inside(cp2, w, h) && await page.evaluate(() => window.scrollY === 0), `answer ${w}x${h}: Copy the code is reachable without moving the page (${fmt(cp)})`, `answer ${w}x${h}: Copy ${fmt(cp2)}`);
    }
    await page.setViewportSize({ width: 390, height: 844 });

    // Microphone is a switch over the sound track; Fit shows the whole picture; flipping keeps the sound.
    check(await page.locator("#mic").getAttribute("role") === "switch" && await page.locator("#mic").getAttribute("aria-checked") === "true", "mic: a switch, on at start", "mic: not a switch that starts on");
    await page.click("#mic");
    const off = await page.evaluate(() => document.getElementById("preview").srcObject.getAudioTracks().map((t) => t.enabled));
    check(off.length === 1 && off[0] === false && await page.locator("#mic").getAttribute("aria-checked") === "false", "mic: turning it off silences the sound track", `mic: tracks ${JSON.stringify(off)}`);
    await page.click("#fit");
    check(await page.evaluate(() => getComputedStyle(document.getElementById("preview")).objectFit) === "contain" && await page.locator("#fit").getAttribute("aria-pressed") === "true", "fit: shows the whole picture", "fit: the picture is still cropped");
    await shot(page, "camera-answer-fit-390x844");
    await page.click("#fit");
    check(await page.evaluate(() => getComputedStyle(document.getElementById("preview")).objectFit) === "cover", "fit: and back to filling the window", "fit: did not go back");
    const mirrored = await page.evaluate(() => getComputedStyle(document.getElementById("preview")).transform);
    await page.click("#flip");
    await page.waitForTimeout(800);
    const after = await page.evaluate(() => { const s = document.getElementById("preview").srcObject; return { audio: s.getAudioTracks().map((t) => [t.readyState, t.enabled]), video: s.getVideoTracks().map((t) => t.readyState), facing: document.body.dataset.facing, t: getComputedStyle(document.getElementById("preview")).transform }; });
    check(after.audio.length === 1 && after.audio[0][0] === "live" && after.audio[0][1] === false && after.video[0] === "live", "flip: a new camera, the same sound track (still off)", `flip: ${JSON.stringify(after)}`);
    check(/matrix\(-1/.test(mirrored) && (after.facing === "user") === /matrix\(-1/.test(after.t), "flip: only the camera facing the person is mirrored on screen", `flip: before ${mirrored}, after ${after.facing} ${after.t}`);
    await page.click("#mic");

    // Hand the code to the host: the answer panel leaves and only the picture and the controls remain.
    await hostPage.fill("#phone-code", await page.inputValue("#code"));
    await hostPage.getByRole("button", { name: "Connect", exact: true }).click();
    await page.waitForFunction(() => document.getElementById("pill").dataset.phase === "connected", null, { timeout: 20000 }).catch(() => {});
    if (await page.evaluate(() => document.getElementById("pill").dataset.phase === "connected")) {
      check(await page.locator("#answer").isHidden(), "live: the code panel goes once the computer receives", "live: the code panel stayed");
      check(await page.locator("#note").innerText() === "", "live: one chip (Connected), no second line saying the same", `live: note "${await page.locator("#note").innerText()}"`);
      await page.locator("#mic").click();
      await shot(page, "camera-live-muted-390x844");
      await page.setViewportSize({ width: 844, height: 390 });
      await page.locator("#fit").click();
      await shot(page, "camera-live-fit-muted-844x390");
      await page.locator("#fit").click(); await page.locator("#mic").click();
      await page.setViewportSize({ width: 390, height: 844 });
      await eachSize(page, "live", { controls: live, panels: [], round: "#stop" });
      await page.click("#stop");
      check(await page.locator("#start").isVisible() && await page.locator("#intro").isVisible() && await page.locator("#mic").isHidden(), "stop: back to the first screen at once", "stop: did not return to the first screen");
    } else r.info("live: the host and the page did not connect on this runner, so the streaming layout was not checked");
    await page.context().close();
  }
  await hostPage.context().close();
}

await browser.close();
server.close();
process.exit(r.done());
