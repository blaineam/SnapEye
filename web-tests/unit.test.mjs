import test from "node:test";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import { clock, cropRect, detectCapabilities, fileName, friendlyError, overlayRect, pickMime, uniqueName } from "../docs/app/lib.js";
import { decodeCode, encodeCode } from "../docs/app/phone.js";
import { createRemoteEngine, micConstraints } from "../docs/app/engine.js";

test("file names match the Windows app", () => {
  assert.equal(fileName(new Date(2026, 11, 2, 14, 3, 9), "png"), "SnapEye 2026-12-02 at 14.03.09.png");
});

test("names never overwrite one another", () => {
  const taken = new Set(["SnapEye a.png", "SnapEye a 2.png"]);
  assert.equal(uniqueName("SnapEye a.png", taken), "SnapEye a 3.png");
  assert.equal(uniqueName("SnapEye b.png", taken), "SnapEye b.png");
});

test("the webcam sits in its corner with an even size and a margin", () => {
  const r = overlayRect(1920, 1080, "bottom_right", 0.2);
  assert.deepEqual([r.w % 2, r.h % 2], [0, 0]);
  assert.equal(r.w, 384);
  assert.equal(r.x + r.w + 22, 1920);
  assert.equal(r.y + r.h + 22, 1080);
  const tl = overlayRect(1920, 1080, "top_left", 0.2);
  assert.deepEqual([tl.x, tl.y], [22, 22]);
});

test("a drag becomes a crop in the picture's own pixels, clamped", () => {
  const shown = { w: 640, h: 360 }, actual = { w: 1920, h: 1080 };
  assert.deepEqual(cropRect({ x: 64, y: 36 }, { x: 320, y: 180 }, shown, actual), { x: 192, y: 108, w: 768, h: 432 });
  assert.deepEqual(cropRect({ x: 600, y: 300 }, { x: 900, y: 500 }, shown, actual), { x: 1800, y: 900, w: 120, h: 180 });
  assert.equal(cropRect({ x: 10, y: 10 }, { x: 11, y: 11 }, shown, actual), null);
});

test("MP4 is preferred, WebM is the fallback, and none is none", () => {
  assert.equal(pickMime(() => true).ext, "mp4");
  assert.equal(pickMime((m) => m.startsWith("video/webm")).ext, "webm");
  assert.equal(pickMime(() => false), null);
});

test("the clock reads like a clock", () => {
  assert.deepEqual([clock(7), clock(723), clock(3723)], ["0:07", "12:03", "1:02:03"]);
});

test("errors are said in plain words", () => {
  assert.match(friendlyError({ name: "NotAllowedError" }, "webcam"), /refused/);
  assert.match(friendlyError({ name: "NotFoundError" }, "microphone"), /No microphone/);
});

test("features follow what the platform offers", () => {
  const phone = { navigator: { mediaDevices: { getUserMedia() {} } }, document: { createElement() {} }, isSecureContext: true };
  const c = detectCapabilities(phone);
  assert.equal(c.screen, false);       // most phone browsers cannot capture the screen
  assert.equal(c.camera, true);
  assert.equal(c.record, false);       // no MediaRecorder in this stand-in
  const desktop = {
    navigator: { mediaDevices: { getUserMedia() {}, getDisplayMedia() {} }, clipboard: { write() {} } },
    ClipboardItem: class {}, AudioContext: class {}, document: { createElement() {} }, isSecureContext: true,
    MediaRecorder: { isTypeSupported: (m) => m.startsWith("video/mp4") },
  };
  const d = detectCapabilities(desktop);
  assert.deepEqual([d.screen, d.camera, d.record, d.mp4, d.clipboardImage, d.audioMix], [true, true, true, true, true, true]);
});

test("the remote engine has the same shape and talks to the app's API", async () => {
  const calls = [];
  const fake = async (url, init = {}) => {
    calls.push([url, init.method || "GET", init.headers && init.headers["X-SnapEye"], init.body]);
    if (url.endsWith("/api/state")) return { status: 200, ok: true, json: async () => ({ title: "SnapEye", status: "Ready", live: false, controls: [{ id: "screen", label: "Take a screenshot" }] }) };
    return { status: 200, ok: true, json: async () => ({ ok: true }) };
  };
  const e = createRemoteEngine("", fake);
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(e.state().controls[0].id, "screen");
  assert.deepEqual(e.state().options, []);
  await e.press("screen");
  const press = calls.find((c) => c[0].endsWith("/api/press"));
  assert.equal(press[1], "POST");
  assert.equal(press[2], "1");          // the safety header the app requires
  assert.equal(JSON.parse(press[3]).id, "screen");
  e.stop();
});

test("a connection code survives the trip through a link", async () => {
  const sdp = "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\n" + "a=candidate:1 1 udp 2122260223 192.168.1.20 54321 typ host\r\n".repeat(20);
  const code = await encodeCode({ type: "offer", sdp });
  assert.match(code, /^[01][A-Za-z0-9_-]+$/);
  assert.ok(code.length < sdp.length, "it is smaller than the description");
  assert.deepEqual(await decodeCode(code), { type: "offer", sdp });
  assert.deepEqual(await decodeCode(`  ${code.slice(0, 20)}\n${code.slice(20)}  `), { type: "offer", sdp });   // pasted with a line break
});

test("a broken code says so in plain words", async () => {
  await assert.rejects(decodeCode(""), /doesn't look like a SnapEye code/);
  await assert.rejects(decodeCode("1AAAA"), /damaged or incomplete/);
});

const vectors = JSON.parse(readFileSync(new URL("../tests/fixtures/phone-codes.json", import.meta.url), "utf8"));

for (const c of vectors.cases) {
  test(`shared vector decodes: ${c.name}`, async () => {
    assert.deepEqual(await decodeCode(c.code), c.description);
  });
}

test("shared vectors cover offer, answer, compressed and uncompressed", () => {
  const has = (t, z) => vectors.cases.some((c) => c.description.type === t && c.compressed === z);
  for (const t of ["offer", "answer"]) for (const z of [true, false]) assert.ok(has(t, z), `${t} compressed=${z}`);
});

test("a freshly encoded code round-trips for both kinds", async () => {
  for (const c of vectors.cases) assert.deepEqual(await decodeCode(await encodeCode(c.description)), c.description);
});

for (const b of vectors.bad) {
  test(`shared bad input is refused: ${b.name}`, async () => {
    await assert.rejects(decodeCode(b.code), b.error === "damaged" ? /damaged or incomplete/ : /doesn't look like a SnapEye code/);
  });
}

test("microphone clean-up asks the browser for noise, echo and level control, or for the raw signal", () => {
  assert.deepEqual(micConstraints(true), { echoCancellation: true, noiseSuppression: true, autoGainControl: true });
  assert.deepEqual(micConstraints(false), { echoCancellation: false, noiseSuppression: false, autoGainControl: false });
});
