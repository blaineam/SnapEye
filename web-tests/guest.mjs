// The guest page (docs/app/guest): a person joins a live show from a link, with no app or account.
// Permissions explained and refused cleanly, a self-view with device pickers, a name, joining a
// real WebRTC offer made by the app itself, the green room, mute and camera off, leaving and
// coming back with a new invite, and the answer returned through a signalling mailbox when the
// link names one. Fake camera and microphone on Chromium and Firefox; WebKit has none, so there
// only the refusal and the page's wording are checked.
import http from "node:http";
import { engineName, fakeScreen, hasFakeDevices, launch, reporter, serve } from "./harness.mjs";
import { inflateRawSync } from "node:zlib";
import { findForbidden } from "./words.mjs";

const r = reporter("guest");
const { check } = r;
const { server, base } = await serve();
const browser = await launch();
const perms = engineName === "chromium" ? ["camera", "microphone"] : [];
const newCtx = (extra = {}) => browser.newContext({ viewport: { width: 390, height: 844 }, permissions: perms, ...extra });
const errs = (p) => p.on("pageerror", (e) => { console.log("page error:", e.message); r.failures++; });
const answerOf = (code) => { const b = Buffer.from(code.slice(1).replace(/-/g, "+").replace(/_/g, "/"), "base64"); return JSON.parse((code[0] === "1" ? inflateRawSync(b) : b).toString()); };

// ---- a refused camera is explained in plain words, and the page does not pretend
{
  const ctx = await newCtx(); const p = await ctx.newPage(); errs(p);
  await p.addInitScript(() => { navigator.mediaDevices.getUserMedia = async () => { throw Object.assign(new Error("x"), { name: "NotAllowedError" }); }; });
  await p.goto(`${base}guest/`);
  check(/Your browser will ask to use your camera and microphone/.test(await p.locator("#why").innerText()), "the page says why it wants the camera and microphone", "no explanation shown");
  const seen = findForbidden(await p.locator("body").innerText());
  check(seen.length === 0, "the words are neutral (nothing from the shared word list)", `forbidden words on the page: ${seen}`);
  await p.getByRole("button", { name: "Allow camera and microphone" }).click();
  await p.waitForFunction(() => /refused/i.test(document.getElementById("note").textContent), null, { timeout: 5000 }).catch(() => {});
  check(/refused/i.test(await p.locator("#note").innerText()) && /site settings/i.test(await p.locator("#note").innerText()), "a refused camera is explained, with where to change it", `note: ${await p.locator("#note").innerText()}`);
  check(await p.locator("#self").isHidden(), "and no self-view is shown", "self-view shown without a camera");
  await ctx.close();
}

if (!hasFakeDevices) {
  r.skip(`${engineName} has no fake camera, so the join flow cannot be driven; the refusal path above is what is checked`);
  await browser.close(); server.close(); process.exit(r.done());
}

// ---- the host: the app itself makes the offer, like a real invite
async function invite(ctx) {
  const host = await ctx.newPage(); errs(host);
  await host.setViewportSize({ width: 1280, height: 900 });
  await host.addInitScript(fakeScreen);
  await host.goto(base);
  await host.waitForSelector("#controls", { state: "attached" });
  await host.evaluate(() => { window.snapeye.setOption("webcam", true); window.snapeye.setOption("phone_camera", true); });
  await host.getByRole("button", { name: "Connect a phone" }).click();
  await host.waitForFunction(() => window.snapeye.state().phone.url);
  const url = await host.evaluate(() => window.snapeye.state().phone.url);
  return { host, offer: decodeURIComponent(url.match(/#o=(.+)$/)[1]) };
}

// ---- a mailbox that stands in for the computer's: takes the answer, CORS as a browser needs
let posted = null;
const mailbox = http.createServer((req, res) => {
  const cors = { "Access-Control-Allow-Origin": req.headers.origin || "*", "Access-Control-Allow-Credentials": "true", "Access-Control-Allow-Headers": "content-type, x-snapeye", "Access-Control-Allow-Methods": "POST, OPTIONS" };
  if (req.method === "OPTIONS") { res.writeHead(204, cors).end(); return; }
  let body = ""; req.on("data", (d) => { body += d; });
  req.on("end", () => { posted = { url: req.url, marked: !!req.headers["x-snapeye"], body: JSON.parse(body || "{}") }; res.writeHead(200, { ...cors, "Content-Type": "application/json" }).end("{}"); });
});
await new Promise((ok) => mailbox.listen(0, "127.0.0.1", ok));
const mailUrl = `http://127.0.0.1:${mailbox.address().port}`;

const ctx = await newCtx();
const { host, offer } = await invite(ctx);
const guest = await ctx.newPage(); errs(guest);
// Two cameras and two microphones to pick from; the page's choice is recorded and honoured.
await guest.addInitScript(() => {
  window.__asked = [];
  const md = navigator.mediaDevices, realGum = md.getUserMedia.bind(md), realEnum = md.enumerateDevices.bind(md);
  md.getUserMedia = (c) => { window.__asked.push(JSON.stringify({ v: c.video && c.video.deviceId, a: c.audio && c.audio.deviceId })); const copy = JSON.parse(JSON.stringify(c)); if (copy.video && copy.video.deviceId) delete copy.video.deviceId; if (copy.audio && copy.audio.deviceId) delete copy.audio.deviceId; return realGum(copy); };
  md.enumerateDevices = async () => { const l = await realEnum(); const mk = (kind, id, label) => ({ kind, deviceId: id, label, groupId: id, toJSON() { return this; } }); return [...l.filter((d) => d.kind === "videoinput").slice(0, 1).map((d) => ({ kind: d.kind, deviceId: d.deviceId, label: "Front camera" })), mk("videoinput", "cam-2", "Back camera"), mk("audioinput", "mic-1", "Built-in microphone"), mk("audioinput", "mic-2", "Headset microphone")]; };
});
await guest.goto(`${base}guest/#o=${encodeURIComponent(offer)}&s=abc123&m=${encodeURIComponent(mailUrl)}`);

check(await guest.locator("#join-row").isHidden(), "Join is not offered before the camera is allowed", "Join shown too early");
await guest.getByRole("button", { name: "Allow camera and microphone" }).click();
await guest.waitForFunction(() => document.getElementById("self").videoWidth > 0, null, { timeout: 15000 });
check(true, "allowing the camera shows a self-view", "");
// The pickers fill in after the self-view starts (the page lists devices once it has permission), so wait for them.
await guest.locator("#pickers").waitFor({ state: "visible", timeout: 10000 }).catch(() => {});
check(await guest.locator("#pickers").isVisible(), "device pickers appear when there is a choice", `no pickers with two cameras and microphones (options: ${await guest.evaluate(() => [...document.querySelectorAll("#cam-pick option, #mic-pick option")].map((o) => o.value + "=" + o.textContent).join(", "))})`);
check(await guest.locator("#join").isDisabled(), "Join waits for a name", "Join enabled without a name");
await guest.locator("#cam-pick").selectOption("cam-2");
await guest.waitForFunction(() => window.__asked.some((a) => a.includes("cam-2")), null, { timeout: 5000 }).catch(() => {});
check(await guest.evaluate(() => window.__asked.some((a) => a.includes("cam-2"))), "choosing another camera asks the browser for it", "the picker did not request the chosen camera");
await guest.locator("#mic-pick").selectOption("mic-2");
check(await guest.evaluate(() => window.__asked.some((a) => a.includes("mic-2"))), "and another microphone the same way", "the picker did not request the chosen microphone");
await guest.waitForFunction(() => document.getElementById("self").videoWidth > 0, null, { timeout: 8000 }).catch(() => {});
check(await guest.evaluate(() => document.getElementById("self").videoWidth > 0), "the self-view keeps playing after a switch", "self-view went blank");

await guest.fill("#name", "Alex");
check(!(await guest.locator("#join").isDisabled()), "a name enables Join", "Join stayed disabled");
await guest.getByRole("button", { name: "Join" }).click();
await guest.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 });
const answer = await guest.inputValue("#code");
check(answerOf(answer).n === "Alex", "the answer carries the guest's name", `answer fields: ${Object.keys(answerOf(answer))}`);
await guest.waitForFunction(() => !document.getElementById("room").hidden, null, { timeout: 5000 }).catch(() => {});
// The link named a mailbox, so the answer went back without anyone copying it.
await new Promise((ok) => setTimeout(ok, 500));
check(posted && posted.url === "/api/signal/answer/abc123" && posted.marked && posted.body.answer === answer, "the answer is sent back through the host's mailbox", `mailbox saw ${JSON.stringify(posted && posted.url)}`);
check(await guest.locator("#reply").isHidden(), "so the page does not ask for copy and paste", "reply box still shown");

// the host collects the answer (the mailbox here is a stand-in, so paste it in)
await host.fill("#phone-code", answer);
await host.getByRole("button", { name: "Connect", exact: true }).click();
await host.waitForFunction(() => window.snapeye.state().phone.status === "connected", null, { timeout: 20000 });
await guest.waitForFunction(() => !document.getElementById("room").hidden, null, { timeout: 15000 });
check(/green room/i.test(await guest.locator("#room-title").innerText()) && /bring you in/i.test(await guest.locator("#room-text").innerText()), "connected, the guest is told they are in the green room", `room text: ${await guest.locator("#room").innerText()}`);
await host.waitForFunction(() => { const v = document.getElementById("phone-video"); return v && v.videoWidth > 0; }, null, { timeout: 15000 });
check(true, "the host receives the guest's picture", "");

// mute and camera off
await guest.getByRole("button", { name: "Mute microphone" }).click();
check(await guest.evaluate(() => document.getElementById("self").srcObject.getAudioTracks().every((t) => !t.enabled)) && (await guest.locator("#mute").getAttribute("aria-pressed")) === "true", "Mute silences the microphone and shows it", "mute did not take");
await guest.getByRole("button", { name: "Unmute microphone" }).click();
check(await guest.evaluate(() => document.getElementById("self").srcObject.getAudioTracks().every((t) => t.enabled)), "and Unmute brings it back", "unmute did not take");
await guest.getByRole("button", { name: "Turn camera off" }).click();
check(await guest.evaluate(() => document.getElementById("self").srcObject.getVideoTracks().every((t) => !t.enabled)), "Camera off stops sending the picture", "camera-off did not take");

// leave, then come back with a new invite
await guest.getByRole("button", { name: "Leave" }).click();
check(await guest.locator("#room").isHidden() && /left/i.test(await guest.locator("#note").innerText()), "Leave ends the call and says so", `after leave: ${await guest.locator("#note").innerText()}`);
const again = await invite(ctx);
await guest.fill("#pair-code", again.offer);
await guest.getByRole("button", { name: "Allow camera and microphone" }).click();
await guest.waitForFunction(() => document.getElementById("self").videoWidth > 0, null, { timeout: 15000 });
check(!(await guest.locator("#join").isDisabled()), "with a new invite the guest can join again (the name is remembered)", "could not rejoin");
await guest.getByRole("button", { name: "Join" }).click();
await guest.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 });
await again.host.fill("#phone-code", await guest.inputValue("#code"));
await again.host.getByRole("button", { name: "Connect", exact: true }).click();
await guest.waitForFunction(() => !document.getElementById("room").hidden, null, { timeout: 20000 }).catch(async () => console.log("rejoin state:", await guest.locator("#note").innerText(), "|", await guest.locator("#pill-text").innerText(), "| host:", await again.host.evaluate(() => JSON.stringify({ s: window.snapeye.state().phone.status, m: window.snapeye.state().message })))); 
check(await guest.locator("#room").isVisible(), "and is back in the green room", "not back in the green room");

await ctx.close(); mailbox.close();
await browser.close(); server.close();
process.exit(r.done());
