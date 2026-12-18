// The guest page (docs/app/guest): a person joins a live show from a link, with no app or account.
// Permissions explained and refused cleanly, a self-view with device pickers, a name, joining a
// real WebRTC offer made by the app itself, the green room, mute and camera off, leaving and
// coming back with a new invite. The answer goes back by hand; the page posts it nowhere. Fake camera and microphone on Chromium and Firefox; WebKit has none, so there
// only the refusal and the page's wording are checked.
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

const ctx = await newCtx();
const { host, offer } = await invite(ctx);
const guest = await ctx.newPage(); errs(guest);
// An invite from an older host may still name a mailbox (m=); the page must not call anything with it.
const called = []; guest.on("request", (q) => { if (!q.url().startsWith(new URL(base).origin)) called.push(q.url()); });
// Two cameras and two microphones to pick from; the page's choice is recorded and honoured.
await guest.addInitScript(() => {
  window.__asked = [];
  const md = navigator.mediaDevices, realGum = md.getUserMedia.bind(md), realEnum = md.enumerateDevices.bind(md);
  md.getUserMedia = (c) => { window.__asked.push(JSON.stringify({ v: c.video && c.video.deviceId, a: c.audio && c.audio.deviceId })); const copy = JSON.parse(JSON.stringify(c)); if (copy.video && copy.video.deviceId) delete copy.video.deviceId; if (copy.audio && copy.audio.deviceId) delete copy.audio.deviceId; return realGum(copy); };
  md.enumerateDevices = async () => { const l = await realEnum(); const mk = (kind, id, label) => ({ kind, deviceId: id, label, groupId: id, toJSON() { return this; } }); return [...l.filter((d) => d.kind === "videoinput").slice(0, 1).map((d) => ({ kind: d.kind, deviceId: d.deviceId, label: "Front camera" })), mk("videoinput", "cam-2", "Back camera"), mk("audioinput", "mic-1", "Built-in microphone"), mk("audioinput", "mic-2", "Headset microphone")]; };
});
await guest.goto(`${base}guest/#o=${encodeURIComponent(offer)}&s=abc123&m=${encodeURIComponent("http://127.0.0.1:9")}`);

check(await guest.locator("#join-row").isHidden(), "Join is not offered before the camera is allowed", "Join shown too early");
await guest.getByRole("button", { name: "Allow camera and microphone" }).click();
await guest.waitForFunction(() => document.getElementById("self").videoWidth > 0, null, { timeout: 15000 });
check(true, "allowing the camera shows a self-view", "");
// The pickers fill in after the self-view starts (the page lists devices once it has permission), so wait for them.
await guest.locator("#pickers").waitFor({ state: "visible", timeout: 10000 }).catch(() => {});
check(await guest.locator("#pickers").isVisible(), "device pickers appear when there is a choice", `no pickers with two cameras and microphones (options: ${await guest.evaluate(() => [...document.querySelectorAll("#cam-pick option, #mic-pick option")].map((o) => o.value + "=" + o.textContent).join(", "))})`);
check(await guest.locator("#join").isDisabled(), "Join waits for a name", "Join enabled without a name");
// One choice at a time, as a person makes them: each switch is finished (the self-view shows the new stream's
// picture) before the next one is made. Two choices a few milliseconds apart start two switches at once, and
// which of them the page ends on is then a matter of timing, not of this check.
const shown = () => guest.evaluate(() => document.getElementById("self").srcObject?.id ?? "");
const switched = (from) => guest.waitForFunction((was) => { const v = document.getElementById("self"); return !!v.srcObject && v.srcObject.id !== was && v.videoWidth > 0; }, from, { timeout: 15000 }).then(() => true, () => false);
const first = await shown();
await guest.locator("#cam-pick").selectOption("cam-2");
await guest.waitForFunction(() => window.__asked.some((a) => a.includes("cam-2")), null, { timeout: 5000 }).catch(() => {});
check(await guest.evaluate(() => window.__asked.some((a) => a.includes("cam-2"))), "choosing another camera asks the browser for it", "the picker did not request the chosen camera");
const camDone = await switched(first), second = await shown();
await guest.locator("#mic-pick").selectOption("mic-2");
await guest.waitForFunction(() => window.__asked.some((a) => a.includes("mic-2")), null, { timeout: 5000 }).catch(() => {});
check(await guest.evaluate(() => window.__asked.some((a) => a.includes("mic-2"))), "and another microphone the same way", "the picker did not request the chosen microphone");
const micDone = await switched(second);
check(camDone && micDone && await guest.evaluate(() => document.getElementById("self").videoWidth > 0), "the self-view keeps playing after each switch", `self-view went blank: camera switch shown ${camDone}, microphone switch shown ${micDone}, ${await guest.evaluate(() => { const v = document.getElementById("self"), t = v.srcObject?.getTracks() ?? []; return JSON.stringify({ width: v.videoWidth, readyState: v.readyState, paused: v.paused, hidden: v.hidden, visible: document.visibilityState, tracks: t.map((x) => `${x.kind}:${x.readyState}${x.muted ? ":muted" : ""}`), asked: window.__asked.length }); })}`);

// Two choices with no wait between them: the page makes one switch at a time and ends on the newest
// choice of both pickers, with the self-view playing and only that stream's tracks still running.
const before = await shown(), askedBefore = await guest.evaluate(() => window.__asked.length);
// Both choices land in one turn of the page, before any switch can finish. (The fake camera here
// ignores the device asked for, so after a finished switch the picker shows the real one again;
// choosing through two separate browser calls would let the first switch finish in between.)
await guest.evaluate(() => { for (const [id, v] of [["cam-pick", "cam-2"], ["mic-pick", "mic-1"]]) { const el = document.getElementById(id); el.value = v; el.dispatchEvent(new Event("change", { bubbles: true })); } });
await guest.waitForFunction(() => { const a = window.__asked[window.__asked.length - 1] ?? ""; return a.includes("cam-2") && a.includes("mic-1"); }, null, { timeout: 15000 }).catch(() => {});
const quickDone = await switched(before);
await guest.waitForTimeout(500);
const quick = await guest.evaluate((n) => { const v = document.getElementById("self"), last = window.__asked[window.__asked.length - 1] ?? ""; return { last, asked: window.__asked.length - n, width: v.videoWidth, live: (v.srcObject?.getTracks() ?? []).map((t) => `${t.kind}:${t.readyState}`) }; }, askedBefore);
check(quickDone && quick.asked === 1 && quick.last.includes("cam-2") && quick.last.includes("mic-1") && quick.width > 0 && quick.live.length === 2 && quick.live.every((t) => t.endsWith(":live")), "two quick choices end on the newest camera and microphone, still playing", `after two quick choices: ${JSON.stringify(quick)}, switch shown ${quickDone}`);

await guest.fill("#name", "Alex");
check(!(await guest.locator("#join").isDisabled()), "a name enables Join", "Join stayed disabled");
await guest.getByRole("button", { name: "Join" }).click();
await guest.waitForFunction(() => document.getElementById("code").value.length > 50, null, { timeout: 20000 });
const answer = await guest.inputValue("#code");
check(answerOf(answer).n === "Alex", "the answer carries the guest's name", `answer fields: ${Object.keys(answerOf(answer))}`);
await guest.waitForFunction(() => !document.getElementById("room").hidden, null, { timeout: 5000 }).catch(() => {});
check(await guest.locator("#reply").isVisible(), "the page asks for the code to be sent back to the host", "reply box not shown");
await new Promise((ok) => setTimeout(ok, 500));
check(!called.some((u) => u.startsWith("http")), "and posts it nowhere by itself", `the page called ${called.join(", ")}`);

// the person gets the code to the host, who pastes it in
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

await ctx.close();
await browser.close(); server.close();
process.exit(r.done());
