// The translator's guarantees (crates/snapeye-app/ui/studio/i18n/i18n.js), on a small page with a
// table of its own: user content is left alone, attributes are translated, placeholders reorder,
// there is no English flash, and fast-updating text costs next to nothing.
import { chromium } from "playwright-core";
import http from "node:http";
import { readFile } from "node:fs/promises";
import { join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const ui = join(here, "..", "..", "crates", "snapeye-app", "ui");
let failures = 0, passes = 0;
const check = (ok, good, bad) => { console.log(`${ok ? "ok  " : "FAIL"}  ${ok ? good : bad}`); ok ? passes++ : failures++; };

const page = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Studio</title></head><body>
<h1 id="h">Mixer</h1>
<p id="user" data-no-i18n>Mixer</p>
<p id="mixed">Scene <span data-no-i18n>Mixer</span> is live</p>
<button id="b" title="Take the preview to air" aria-label="Take">Take</button>
<input id="i" placeholder="Name"><img id="img" alt="Camera picture" src="data:,">
<p id="n">Slide 3 of 9</p><p id="lead">  Cut  </p><p id="t">00:12 12.5 dB</p>
<div id="meter"><span id="m0">0</span></div>
<script type="module">
  import { start } from "/studio/i18n/i18n.js";
  const de = { "Studio": "Studio", "Mixer": "Mischpult", "Take": "Übernehmen", "Cut": "Schnitt", "Take the preview to air": "Vorschau auf Sendung nehmen", "Name": "Name", "Camera picture": "Kamerabild",
    "Slide {1} of {2}": "Folie {1} von {2}", "Scene {1} is live": "Szene {1} ist auf Sendung" };
  window.__ready = start({ lang: "de", tables: { de, en: Object.fromEntries(Object.keys(de).map((k) => [k, k])) }, audit: true });
</script></body></html>`;
const server = http.createServer(async (req, res) => {
  if (req.url.startsWith("/page")) { res.writeHead(200, { "content-type": "text/html" }); return res.end(page); }
  try {
    const file = resolve(ui, "." + decodeURIComponent(req.url.split("?")[0]));
    if (!file.startsWith(resolve(ui) + sep)) { res.writeHead(403); return res.end(); }
    const b = await readFile(file); res.writeHead(200, { "content-type": req.url.endsWith(".js") ? "text/javascript" : "application/json" }); res.end(b); }
  catch { res.writeHead(404); res.end(); }
}).listen(0);
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined });
const p = await (await browser.newContext()).newPage();
await p.goto(`http://127.0.0.1:${server.address().port}/page`);
await p.evaluate(() => window.__ready);
const txt = (id) => p.locator(`#${id}`).innerText();
check((await txt("h")) === "Mischpult", "a heading is translated", "heading not translated");
check((await txt("user")) === "Mixer", "text marked as a person's own is left alone even when it equals a key", "user text was translated");
check((await txt("mixed")) === "Szene Mixer ist auf Sendung", "placeholders reorder and keep user text inside a sentence untouched", `got ${await txt("mixed")}`);
check((await p.getAttribute("#b", "title")) === "Vorschau auf Sendung nehmen" && (await p.getAttribute("#b", "aria-label")) === "Übernehmen", "title and aria-label are translated", "attributes not translated");
check((await p.getAttribute("#i", "placeholder")) === "Name" && (await p.getAttribute("#img", "alt")) === "Kamerabild", "placeholder and alt are translated", "placeholder/alt not translated");
check((await txt("n")) === "Folie 3 von 9", "numbers fill placeholders", `got ${await txt("n")}`);
check((await p.locator("#lead").evaluate((e) => e.firstChild.data)) === "  Schnitt  ", "surrounding whitespace is kept", "whitespace lost");
check((await txt("t")) === "00:12 12.5 dB", "times and levels are not touched", "numeric text changed");
// a later render is translated before it can paint (the observer runs before rendering)
const painted = await p.evaluate(() => new Promise((done) => {
  const el = document.createElement("p"); el.id = "late"; el.textContent = "Cut"; document.body.append(el);
  requestAnimationFrame(() => done(document.getElementById("late").textContent));
}));
check(painted === "Schnitt", "re-rendered text is translated before the next paint", `painted ${painted}`);
// the English text can be set again by the page and is translated again
await p.evaluate(() => { document.getElementById("h").textContent = "Mixer"; });
check((await txt("h")) === "Mischpult", "text the page writes again is translated again", "second write stayed English");
// fast-updating text: 20000 writes of a changing number
const ms = await p.evaluate(async () => {
  const el = document.getElementById("m0"); const t0 = performance.now();
  for (let i = 0; i < 20000; i++) { el.textContent = String(i); if (i % 500 === 0) await new Promise((r) => setTimeout(r, 0)); }
  return performance.now() - t0;
});
check(ms < 1500, `20000 meter updates take ${ms.toFixed(0)} ms`, `meter updates too slow: ${ms.toFixed(0)} ms`);
const missing = await p.evaluate(() => [...window.__i18n.missing]);
check(missing.length === 0, "audit mode lists no untranslated text on the fixture", `missing: ${missing.join(" | ")}`);
await browser.close(); server.close();
console.log(`${passes} passed, ${failures} failed`); process.exit(failures ? 1 : 0);
