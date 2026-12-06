// Localisation of the browser client (docs/app: the app, the phone camera page, the guest page;
// tables in docs/app/i18n/<lang>.json). Four things are proven:
//  1. every table has the same keys and a translation for each, with the same {n} placeholders;
//  2. the messages the scripts build (errors, status lines) are all covered by the tables;
//  3. driving every visible state of the three pages in audit mode finds no English text without an
//     entry (a new string fails here until all nine languages carry it);
//  4. a translated page really shows the translation, including a message made of several sentences.
// `node i18n-app.test.mjs --harvest out.json` writes the English strings the pages show that have no
// entry yet (the starting point for new tables). CHROMIUM_PATH picks the browser, as for the other suites.
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fakeScreen, launch, newPage, noScreen, reporter, root, serve } from "./harness.mjs";
import { friendlyError } from "../docs/app/lib.js";
import { compile } from "../docs/app/i18n/i18n.js";

const LANGS = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"];
const harvest = process.argv.includes("--harvest") ? process.argv[process.argv.indexOf("--harvest") + 1] : null;
const r = reporter("i18n-app");
const { check } = r;

// ---- 1. the tables
const tables = {};
for (const l of LANGS) tables[l] = JSON.parse(await readFile(join(root, "app", "i18n", `${l}.json`), "utf8"));
const keys = Object.keys(tables.en);
const ph = (s) => (String(s).match(/\{\d+\}/g) || []).sort().join(",");
if (!harvest) {
  check(keys.length > 0, `the English table lists ${keys.length} strings`, "the English table is empty");
  check(Object.entries(tables.en).every(([k, v]) => k === v), "en.json maps every key to itself", "en.json has a key that differs from its value");
  for (const l of LANGS.slice(1)) {
    const t = tables[l];
    const lacking = keys.filter((k) => typeof t[k] !== "string" || !t[k].trim());
    const extra = Object.keys(t).filter((k) => !(k in tables.en));
    const bad = keys.filter((k) => typeof t[k] === "string" && ph(t[k]) !== ph(k));
    check(!lacking.length, `${l} translates all ${keys.length} strings`, `${l} lacks ${lacking.length}: ${lacking.slice(0, 8).join(" | ")}`);
    check(!extra.length, `${l} has no stray keys`, `${l} has keys the English table lacks: ${extra.slice(0, 8).join(" | ")}`);
    check(!bad.length, `${l} keeps every {n} placeholder`, `${l} changes placeholders in: ${bad.slice(0, 5).join(" | ")}`);
  }
}

// ---- 2. the messages the scripts build, sentence by sentence (the pages split a message at its full stops)
const sentences = (text) => String(text).split(/(?<=[.!?])\s+/).filter(Boolean);
const wanted = new Set();
for (const name of ["NotAllowedError", "SecurityError", "NotFoundError", "OverconstrainedError", "NotReadableError", "AbortError", "WeirdError"])
  for (const what of ["screen capture", "clipboard", "webcam", "microphone", "recording", "camera", "camera and microphone"])
    for (const s of sentences(friendlyError({ name, message: "boom" }, what))) wanted.add(s.replace("boom", "{1}"));
const bits = [
  "The screen didn't produce a picture.", "Try again.", "Saved.", "Copied to the clipboard.", "This browser cannot record video.", "This browser can't connect a phone.",
  "Recording without it.", "Start a connection first.", "That is the computer's own code.", "Paste the one the phone shows.", "That doesn't look like a SnapEye code.",
  "That code is damaged or incomplete.", "Copy it again in full.", "That is not a connection link from SnapEye.", "could not encode the picture", "Link copied.",
  "Capture needs a secure page (https or localhost).", "This browser can't capture the screen or the camera.", "This browser can't capture the screen (most phone browsers can't). Camera features still work.",
  "Couldn't connect. Both devices need to be on the same network.",
  "This browser can't use the camera here.", "Paste the code from SnapEye on your computer, or scan it.", "Ready.", "Start the camera.", "Copy the whole code from SnapEye on your computer.",
  "Point the camera at the code on your computer.", "Connecting...", "Camera on.", "Paste the code into SnapEye on your computer.", "Your computer is receiving the camera.", "Couldn't connect.",
  "Both devices must be on the same network.", "Disconnected.", "Waiting to see if it comes back.", "Paste or scan a new code from SnapEye to connect again.", "Copied.",
  "Paste it into SnapEye on your computer.", "Select the code and copy it.",
  "Try Chrome, Safari or Firefox.", "Allow your camera and microphone so you can check how you look and sound.", "Paste the invite code from the host.", "Add your name, then press Join.",
  "Looking good.", "Press Join when you are ready.", "You can change this in your browser's site settings, then try again.", "That doesn't look like an invite code.", "Copy the whole code from the host.",
  "Sent to the host.", "Send this code back to the host.", "The connection failed.", "Both of you need a working internet or the same network.",
  "Ask the host for a new invite link, or paste the new code here.", "Connection interrupted.", "You left the call.", "Send it to the host.",
  "Allow it and try again.", "You're connected", "The host can see and hear you. They will bring you into the show when it's time.",
];
for (const b of bits) wanted.add(b);
if (!harvest) {
  for (const l of LANGS.slice(1)) {
    const t = compile(tables[l]);
    const none = [...wanted].filter((s) => t.t(s) === undefined);
    check(!none.length, `${l}: every message the scripts build is translated`, `${l} lacks ${none.length}: ${none.slice(0, 6).join(" | ")}`);
  }
}

// ---- 3. drive the pages, look for English with no entry
const { server, base } = await serve();
const browser = await launch();
const found = new Set();
const isData = (s) => /^SnapEye \d{4}-\d\d-\d\d at /.test(s) || /^Download SnapEye \d{4}/.test(s) || /^SnapEye \d{4}-.* webcam/.test(s);
const grab = async (page) => { for (const s of await page.evaluate(() => [...(window.__i18n?.missing || [])])) if (!isData(s)) found.add(s); };
// `soft` steps need real camera or recorder frames, which some machines' headless Chromium does not produce: a failure is reported, not counted.
async function step(name, fn, soft = false) { try { await fn(); } catch (e) { const m = `step "${name}" failed: ${String(e.message).split("\n")[0]}`; if (soft) r.info(m); else check(false, "", m); } }
const audit = "?i18n=audit&lang=en";
const open = (init, path = audit, extra = {}) => newPage(browser, base, { init, path, ...extra }, r);
const throwing = (name, message = "x") => `navigator.mediaDevices.getUserMedia = async () => { throw Object.assign(new Error(${JSON.stringify(message)}), { name: ${JSON.stringify(name)} }); };`;
// A camera and microphone made of a canvas and an oscillator, so the pages can be driven on a machine whose headless browser has no fake devices.
const fakeCam = () => {
  navigator.mediaDevices.getUserMedia = async (c) => {
    const cv = document.createElement("canvas"); cv.width = 640; cv.height = 360;
    const g = cv.getContext("2d"); const draw = () => { g.fillStyle = "#246"; g.fillRect(0, 0, 640, 360); g.fillStyle = "#fff"; g.fillRect(Date.now() / 5 % 500, 100, 60, 60); };
    draw(); setInterval(draw, 50);
    const s = cv.captureStream(20);
    if (c && c.audio) { const a = new AudioContext(); const d = a.createMediaStreamDestination(); const o = a.createOscillator(); o.connect(d); o.start(); d.stream.getAudioTracks().forEach((t) => s.addTrack(t)); }
    return s;
  };
};
const initWith = (...fns) => `(${fakeScreen.toString()})();(${fakeCam.toString()})();${fns.join(";")}`;

// the app: idle, About, settings, the phone card, screenshot, crop, copy, save, recording
{
  const page = await open(initWith());
  await step("idle", () => grab(page));
  await step("about", async () => { await page.click("#about-open"); await grab(page); await page.keyboard.press("Escape"); });
  await step("settings", async () => {
    await page.evaluate(() => { const e = window.snapeye; for (const [k, v] of [["webcam", true], ["microphone", true], ["separate_file", true], ["system_audio", true], ["phone_camera", true]]) e.setOption(k, v); });
    await page.waitForSelector("#phone-connect"); await grab(page);
  });
  await step("phone link", async () => {
    await page.click("#phone-connect"); await page.waitForSelector("#phone-code"); await grab(page);
    await page.fill("#phone-code", "abc"); await page.click("text=Connect >> nth=-1").catch(() => {});
    await page.getByRole("button", { name: "Connect", exact: true }).click(); await page.waitForTimeout(150); await grab(page);
    await page.fill("#phone-code", "0" + "A".repeat(40)); await page.getByRole("button", { name: "Connect", exact: true }).click(); await page.waitForTimeout(150); await grab(page);
    await page.getByRole("button", { name: "Copy link" }).click(); await page.waitForTimeout(100); await grab(page);
    await page.getByRole("button", { name: "Cancel" }).click(); await grab(page);
  });
  await step("screenshot", async () => {
    await page.evaluate(() => { const e = window.snapeye; e.setOption("webcam", false); e.setOption("phone_camera", false); });
    await page.getByRole("button", { name: "Take a screenshot" }).click();
    await page.waitForSelector("#shot-img[src]"); await page.waitForFunction(() => document.getElementById("shot-img").naturalWidth > 0);
    const box = await page.locator("#shot-img").boundingBox();
    await page.mouse.move(box.x + box.width * 0.1, box.y + box.height * 0.1); await page.mouse.down();
    await page.mouse.move(box.x + box.width * 0.5, box.y + box.height * 0.6, { steps: 4 }); await grab(page); await page.mouse.up();
    await grab(page);
    const copy = page.getByRole("button", { name: "Copy", exact: true });
    if (await copy.count()) { await copy.click(); await page.waitForTimeout(150); await grab(page); }
    const [dl] = await Promise.all([page.waitForEvent("download"), page.getByRole("button", { name: "Save" }).click()]);
    await dl.path(); await page.waitForSelector("#items li"); await grab(page);
  });
  await step("recording", async () => {
    await page.evaluate(() => window.snapeye.setOption("webcam", true));
    await page.getByRole("button", { name: "Start recording" }).click();
    await page.waitForSelector(".live .timer", { timeout: 8000 }); await page.waitForTimeout(600); await grab(page);
    await page.getByRole("button", { name: "Stop recording" }).click();
    await page.waitForSelector("#items li:nth-child(2)", { timeout: 15000 }).catch(() => {}); await grab(page);
  }, true);
  await page.context().close();
}
// refusals and failures of the browser's own calls, each with the wording the page shows
for (const [name, msg] of [["NotAllowedError", "x"], ["NotFoundError", "x"], ["NotReadableError", "x"], ["AbortError", "x"], ["TypeError", "Something odd happened"]]) {
  const page = await open(initWith(`navigator.mediaDevices.getDisplayMedia = async () => { throw Object.assign(new Error(${JSON.stringify(msg)}), { name: ${JSON.stringify(name)} }); }`));
  await step(`screen ${name}`, async () => { await page.getByRole("button", { name: "Take a screenshot" }).click(); await page.waitForFunction(() => document.getElementById("note").textContent); await grab(page); });
  await page.context().close();
}
{
  const page = await open(initWith(throwing("NotAllowedError")));
  await step("recording without the camera", async () => {
    await page.evaluate(() => { const e = window.snapeye; e.setOption("webcam", true); e.setOption("microphone", true); });
    await page.getByRole("button", { name: "Start recording" }).click();
    await page.waitForFunction(() => /without it/.test(document.getElementById("note").textContent)); await grab(page);
    await page.getByRole("button", { name: "Stop recording" }).click(); await page.waitForTimeout(300); await grab(page);
  });
  await page.context().close();
}
// browsers that cannot do it
for (const [label, init] of [
  ["no screen capture", noScreen],
  ["no capture, no camera, no recorder", () => { Object.defineProperty(navigator, "mediaDevices", { value: undefined }); window.MediaRecorder = undefined; window.RTCPeerConnection = undefined; }],
  ["no clipboard, no recorder", () => { window.ClipboardItem = undefined; window.MediaRecorder = undefined; }],
]) {
  const page = await open(init);
  await step(label, () => grab(page));
  await page.context().close();
}

// the phone camera page
let offer = "";
const host = await open(initWith());
await step("host makes an offer", async () => {
  await host.evaluate(() => { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); });
  await host.getByRole("button", { name: "Connect a phone" }).click();
  await host.waitForFunction(() => window.snapeye.state().phone.url);
  offer = decodeURIComponent((await host.evaluate(() => window.snapeye.state().phone.url)).match(/#o=(.+)$/)[1]);
});
{
  const page = await open(initWith(), "camera/" + audit, { wait: "#start" });
  await step("camera page, no code", async () => {
    await grab(page);
    await page.fill("#pair-code", "nonsense"); await page.click("#pair-use"); await grab(page);
    await page.click("#scan"); await page.waitForTimeout(500); await grab(page); await page.click("#scan"); await grab(page);
  });
  await page.context().close();
  const p2 = await open(initWith(), "camera/" + audit + "#o=" + encodeURIComponent(offer), { wait: "#start" });
  await step("camera page, connecting", async () => {
    await grab(p2);
    await p2.click("#start"); await p2.waitForFunction(() => !document.getElementById("answer").hidden, null, { timeout: 15000 }); await grab(p2);
    await p2.click("#flip"); await p2.waitForTimeout(300); await p2.click("#copy"); await p2.waitForTimeout(150); await grab(p2);
    await p2.click("#stop"); await grab(p2);
  }, true);
  await p2.context().close();
  const p3 = await open(initWith(throwing("NotAllowedError")), "camera/" + audit + "#o=" + encodeURIComponent(offer), { wait: "#start" });
  await step("camera page, refused", async () => { await p3.click("#start"); await p3.waitForFunction(() => /refused/.test(document.getElementById("note").textContent)); await grab(p3); });
  await p3.context().close();
  const p4 = await open(() => { window.RTCPeerConnection = undefined; }, "camera/" + audit, { wait: "#start" });
  await step("camera page, unsupported", () => grab(p4));
  await p4.context().close();
}
// the guest page
{
  const page = await open(initWith(throwing("NotAllowedError")), "guest/" + audit, { wait: "#allow" });
  await step("guest page, refused", async () => { await grab(page); await page.click("#allow"); await page.waitForFunction(() => /refused/.test(document.getElementById("note").textContent)); await grab(page); });
  await page.context().close();
  const g = await open(initWith(), "guest/" + audit, { wait: "#allow" });
  await step("guest page, allowed", async () => {
    await g.click("#allow"); await g.waitForFunction(() => !document.getElementById("self").hidden, null, { timeout: 15000 }); await grab(g);
    await g.fill("#pair-code", "nonsense"); await g.click("#pair-use"); await grab(g);
    await g.fill("#name", "Alex"); await grab(g);
  });
  await step("guest page, joined", async () => {
    await g.fill("#pair-code", offer); await g.waitForFunction(() => !document.getElementById("join").disabled); await grab(g);
    await g.click("#join"); await g.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 }); await grab(g);
    await host.fill("#phone-code", await g.inputValue("#code")); await host.getByRole("button", { name: "Connect", exact: true }).click();
    await g.waitForFunction(() => !document.getElementById("room").hidden, null, { timeout: 20000 }); await grab(g);
    await g.click("#mute"); await grab(g); await g.click("#cam-off"); await grab(g);
    await g.click("#leave"); await grab(g);
  }, true);
  await g.context().close();
}
await host.context().close();
const findings = [...found].sort();

// ---- 4. a translated page shows the translation
if (!harvest) {
  const unknown = findings.filter((s) => !(s in tables.en));
  check(!unknown.length, "every English string the pages show has a table entry", `${unknown.length} English strings have no entry: ${unknown.slice(0, 12).join(" | ")}`);
  for (const [lang, ready, title] of [["de", "Bereit", "SnapEye im Browser"], ["ja", "準備完了", "ブラウザで使う SnapEye"], ["pt-BR", "Pronto", "SnapEye no navegador"]]) {
    const page = await open(initWith(`navigator.mediaDevices.getDisplayMedia = async () => { throw Object.assign(new Error("x"), { name: "NotAllowedError" }); }`), `?lang=${lang}`);
    await step(`${lang} page`, async () => {
      check(await page.title() === title, `${lang}: the title is translated`, `${lang}: title is "${await page.title()}"`);
      check(await page.locator("#pill-text").innerText() === ready, `${lang}: the status pill is translated`, `${lang}: pill says "${await page.locator("#pill-text").innerText()}"`);
      check(await page.locator("html").getAttribute("lang") === lang, `${lang}: the page declares its language`, "html lang not set");
      await page.locator(".choice").first().click(); await page.waitForFunction(() => document.getElementById("note").textContent);
      const note = await page.locator("#note").innerText();
      check(!/[A-Za-z]{4,} [a-z]+ [a-z]+ (was|refused)/.test(note) && !/Allow it/.test(note), `${lang}: a message of two sentences is translated`, `${lang}: note says "${note}"`);
      const caps = await page.locator("#caps").innerText();
      check(!/This browser|Not available/.test(caps), `${lang}: the footer is translated`, `${lang}: footer says "${caps}"`);
    });
    await page.context().close();
  }
}
await browser.close(); server.close();
if (harvest) { await writeFile(harvest, JSON.stringify(findings, null, 1)); console.log(`harvested ${findings.length} strings to ${harvest}`); process.exit(0); }
process.exit(r.done());
