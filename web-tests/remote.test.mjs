// Runs docs/app/engine.js's "remote" engine against the real snapeye-remote server (built from
// crates/snapeye-remote/examples/fake_controller.rs). Skipped when the binary is not built;
// CI on Linux builds it and sets SNAPEYE_REMOTE_BIN.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { createRemoteEngine } from "../docs/app/engine.js";

const bin = process.env.SNAPEYE_REMOTE_BIN;
const skip = !bin || !existsSync(bin) ? "SNAPEYE_REMOTE_BIN not set or missing" : false;
const TOKEN = "test-token-0123456789abcdef";

async function start() {
  const child = spawn(bin, [TOKEN], { stdio: ["ignore", "pipe", "inherit"] });
  const port = await new Promise((res, rej) => {
    let buf = "";
    child.stdout.on("data", (d) => { buf += d; const m = buf.match(/PORT=(\d+)/); if (m) res(+m[1]); });
    child.on("exit", () => rej(new Error("server exited")));
    setTimeout(() => rej(new Error("server did not start")), 10000);
  });
  return { child, base: `http://127.0.0.1:${port}` };
}

// A fetch that carries the pairing cookie the server sets after the token link, like a browser.
function pairedFetch(cookie) {
  return (url, init = {}) => fetch(url, { ...init, headers: { ...(init.headers || {}), ...(cookie ? { Cookie: cookie } : {}) } });
}
async function pair(base) {
  const r = await fetch(`${base}/?t=${TOKEN}`, { redirect: "manual" });
  assert.equal(r.status, 303);
  return r.headers.get("set-cookie").split(";")[0];
}
const until = async (fn, ms = 5000) => { const t = Date.now(); while (Date.now() - t < ms) { if (fn()) return; await new Promise((r) => setTimeout(r, 25)); } assert.fail("timed out"); };

test("remote engine: state, press, state change, refusal", { skip }, async () => {
  const { child, base } = await start();
  try {
    const e = createRemoteEngine(base, pairedFetch(await pair(base)));
    await until(() => e.state().controls.length === 2);
    assert.equal(e.state().status, "Ready");
    assert.equal(e.state().live, false);
    await e.press("record");
    assert.equal(e.state().live, true);
    assert.match(e.state().status, /^Recording/);
    assert.equal(e.state().controls[0].label, "Stop recording");
    await assert.rejects(e.press("fail"), /not available/);
    await assert.rejects(e.setOption(), /set in SnapEye itself/);
    e.stop();
  } finally { child.kill(); }
});

test("remote engine: an unpaired page is told to pair, with no controls", { skip }, async () => {
  const { child, base } = await start();
  try {
    const e = createRemoteEngine(base, pairedFetch(null));
    await until(() => /Not paired/.test(e.state().status));
    assert.deepEqual(e.state().controls, []);
    e.stop();
  } finally { child.kill(); }
});

test("remote engine: a server that goes away reads as unreachable", { skip }, async () => {
  const { child, base } = await start();
  const e = createRemoteEngine(base, pairedFetch(await pair(base)));
  await until(() => e.state().controls.length === 2);
  child.kill();
  await until(() => /Can't reach/.test(e.state().status), 8000);
  e.stop();
});

test("the server refuses a press without the safety header", { skip }, async () => {
  const { child, base } = await start();
  try {
    const cookie = await pair(base);
    const r = await fetch(`${base}/api/press`, { method: "POST", headers: { Cookie: cookie }, body: JSON.stringify({ id: "record" }) });
    assert.equal(r.status, 403);
  } finally { child.kill(); }
});
