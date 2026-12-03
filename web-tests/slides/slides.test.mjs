// The browser/smart-TV output page, in a real Chromium, against the real Rust server
// (crates/studio-slides-out/examples/demo_server.rs): the page follows the show over WebSocket,
// shows the right slide, goes black, reconnects after the server restarts, and refuses a wrong token.
// Set SNAPEYE_SLIDES_BIN to the built example; skipped otherwise.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { chromium } from "playwright-core";

const bin = process.env.SNAPEYE_SLIDES_BIN;
const skip = !bin || !existsSync(bin) ? "SNAPEYE_SLIDES_BIN not set or missing" : false;
const TOKEN = "slides-token-0123456789";

function start(port = 0) {
  const child = spawn(bin, [TOKEN, String(port)], { stdio: ["pipe", "pipe", "inherit"] });
  const waiters = [];
  let buf = "";
  child.stdout.on("data", (d) => {
    buf += d;
    let i;
    while ((i = buf.indexOf("\n")) >= 0) { const line = buf.slice(0, i); buf = buf.slice(i + 1); waiters.splice(0).forEach((w) => w(line)); }
  });
  const next = () => new Promise((res, rej) => { waiters.push(res); setTimeout(() => rej(new Error("no output")), 10000); });
  const ready = next().then((l) => +l.match(/PORT=(\d+)/)[1]);
  return { child, ready, cmd: async (c) => { const p = next(); child.stdin.write(c + "\n"); await p; } };
}

const centre = (page) => page.evaluate(() => {
  const img = document.getElementById("shot");
  if (!img.naturalWidth) return null;
  const c = document.createElement("canvas"); c.width = img.naturalWidth; c.height = img.naturalHeight;
  const g = c.getContext("2d"); g.drawImage(img, 0, 0);
  return Array.from(g.getImageData(8, 8, 1, 1).data);
});
const until = async (fn, ms = 8000) => { const t = Date.now(); for (;;) { const v = await fn(); if (v) return v; if (Date.now() - t > ms) assert.fail("timed out"); await new Promise((r) => setTimeout(r, 40)); } };
const is = (a, b) => a && a[0] === b[0] && a[1] === b[1] && a[2] === b[2];

test("browser output follows the show, blacks out, reconnects, and refuses a wrong token", { skip }, async () => {
  let srv = start();
  const port = await srv.ready;
  const base = `http://127.0.0.1:${port}`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH || undefined });
  try {
    const bad = await fetch(`${base}/?t=nope`);
    assert.equal(bad.status, 401);

    const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
    await page.goto(`${base}/?t=${TOKEN}&view=main`);
    await until(async () => is(await centre(page), [200, 0, 0]));           // slide one is red
    await srv.cmd("next");
    await until(async () => is(await centre(page), [0, 160, 0]));           // then green
    await srv.cmd("black");
    await until(async () => is(await centre(page), [0, 0, 0]));
    await srv.cmd("unblack");
    await srv.cmd("next");
    await until(async () => is(await centre(page), [0, 0, 200]));

    // the page is plain, full-window and offers full screen
    const fit = await page.evaluate(() => getComputedStyle(document.getElementById("shot")).objectFit);
    assert.equal(fit, "contain");

    // a second page on the stage view sees the stage layout (dark background, not the slide colour)
    const stage = await browser.newPage({ viewport: { width: 1280, height: 720 } });
    await stage.goto(`${base}/?t=${TOKEN}&view=stage`);
    await until(async () => (await centre(stage)) !== null);
    assert.ok(!is(await centre(stage), [0, 0, 200]));

    // kill the server; the page reconnects when it comes back on the same port
    srv.child.kill();
    await until(async () => (await page.evaluate(() => window.__snapeye.connected)) === false);
    srv = start(port);
    await srv.ready;
    await until(async () => page.evaluate(() => window.__snapeye.connected), 15000);
    await until(async () => is(await centre(page), [200, 0, 0]));           // fresh show starts on slide one
  } finally { await browser.close(); srv.child.kill(); }
});
