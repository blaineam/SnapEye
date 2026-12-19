// A person's own names (scenes, sources, channels, cameras, titles, cues, plug-ins, clips) must
// read exactly as typed, even when one equals a translation key such as "Mixer" or "Titles",
// while the surrounding Studio is translated. Runs in German on the fake engine.
import { chromium } from "playwright-core";
import http from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const ui = join(here, "..", "..", "crates", "snapeye-app", "ui");
let failures = 0, passes = 0;
const check = (ok, good, bad) => { console.log(`${ok ? "ok  " : "FAIL"}  ${ok ? good : bad}`); ok ? passes++ : failures++; };
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".png": "image/png" };
const server = http.createServer(async (req, res) => {
  const p = normalize(decodeURIComponent(req.url.split("?")[0])).replace(/^(\.\.[/\\])+/, "");
  try { const b = await readFile(join(ui, p === "/" ? "index.html" : p)); res.writeHead(200, { "content-type": types[extname(p)] || "application/octet-stream" }); res.end(b); }
  catch { res.writeHead(404); res.end(); }
}).listen(0, "127.0.0.1");
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined });
const ctx = await browser.newContext({ viewport: { width: 1400, height: 900 } });
const page = await ctx.newPage();
page.on("pageerror", (e) => { console.log("page error:", e.message); failures++; });
await page.goto(`http://127.0.0.1:${server.address().port}/studio/index.html?engine=fake&clock=manual&wizard=done&lang=de`);
await page.waitForSelector("#rail .railbtn");

// The fake engine has no rename presses for these, so the state it hands the page is renamed here
// (the page reads only engine.state()); every name is one that is also a translation key.
await page.evaluate(() => {
  const e = window.studioTest.engine, orig = e.state.bind(e);
  e.state = () => {
    const s = orig(); if (!s) return s;
    const N = ["Mixer", "Titles", "Cameras", "Take", "Record"];
    s.scenes.filter((x) => x.id !== "standby").forEach((x, i) => { x.name = N[i % N.length]; });
    s.sources.forEach((x, i) => { x.name = N[(i + 3) % N.length]; });
    s.mixer.channels.forEach((c, i) => { c.name = N[i % N.length]; c.chain.forEach((p, j) => { p.name = N[(i + j + 3) % N.length]; }); });
    s.cameras.forEach((c, i) => { c.name = N[(i + 2) % N.length]; });
    s.cues.forEach((c, i) => { c.name = N[i % N.length]; });
    return s;
  };
  e.press("title_show", { template: "lower", values: { name: "Titles", role: "Mixer" } });
});
const render = () => page.evaluate(() => window.studioTest.render());
await render();
const texts = (sel) => page.locator(sel).evaluateAll((l) => l.map((e) => e.textContent.replace(/\s+/g, " ").trim()));
const opts = (sel) => page.locator(sel).evaluateAll((l) => l.map((e) => e.textContent.trim()));
const KEYS = new Set(["Mixer", "Titles", "Cameras", "Take", "Record"]);
const names = async (sel) => (await texts(sel)).filter((t) => t && t !== "Please stand by"); // the standby card is the engine's own
const allNames = async (sel, why) => { const t = await names(sel); check(t.length > 0 && t.every((x) => KEYS.has(x)), `${why} read in English: ${t.join(", ")}`, `${why}: ${JSON.stringify(t)}`); };
const rail = (id) => page.locator(`#studio-rail-${id}`);
const open = async (id) => { if ((await rail(id).getAttribute("aria-pressed")) !== "true") await rail(id).click(); };
const sub = async (key) => { const t = page.locator(`#subtabs [data-tab="${key}"]`); if (await t.count()) await t.click(); };

// the surroundings are German
check((await texts("#studio-rail-titles .raillabel"))[0] === "Titel", "the rail says Titel for the Titles panel", `rail: ${await texts("#studio-rail-titles .raillabel")}`);
// Take is only there with Preview first on
await page.locator("#previewmode").click(); await render();
check((await page.locator("[data-testid=take]").first().textContent()).includes("Übernehmen"), "the Take button is German", "Take button not German");

// switcher: strip, monitors, tag, lower third, cue chip
await allNames("[data-testid=studio-strip] .nm", "strip scene names");
await allNames(".mon.pgm .tag, .mon.pvw .tag", "monitor tags");
await allNames(".mon-head .muted", "program and preview scene names");
check((await texts(".lowerthird"))[0]?.startsWith("Titles"), "the lower third on air reads Titles", `lower third: ${await texts(".lowerthird")}`);
check((await texts(".lowerthird small"))[0] === "Mixer", "the lower third role reads Mixer", `role: ${await texts(".lowerthird small")}`);
const chip = (await texts(".nextchip > span:not(.sr-only)"))[0] || "";
check(/^Weiter: (Mixer|Titles|Cameras|Take|Record)$/.test(chip), `the Next button under the picture keeps the step's name: ${chip}`, `chip: ${chip}`);

// scenes panel
await open("scenes"); await sub("scenes"); await render();
await allNames("select[data-scenepick] option", "scene picker options");
await allNames(".layerrow .grow", "layer names");
await page.locator("[data-testid=scene-add-source]").click();
const add = await opts("[data-testid=menu] [role=menuitem]"); check(add.length > 0 && add.every((x) => KEYS.has(x)), `source options read in English: ${add.join(", ")}`, `source options: ${add}`);
await page.keyboard.press("Escape");
check((await page.locator("[data-act=scene_add]").first().textContent()).trim() !== "New scene", "buttons around them are German", "New scene stayed English");

// mixer
await open("audio"); await sub("mixer"); await render();
await allNames(".strip h3:not(:has-text('Master')):not(:has-text('Haupt'))", "channel names");
await allNames(".strip:not(.master) .plug .switch-label [data-no-i18n]", "plug-in chain names");
const mutes = await texts("[data-mute]"); check(mutes.every((x) => x !== "Mute"), `Mute buttons are German: ${mutes[0]}`, "Mute stayed English");

// cameras
await open("effects"); await sub("cameras"); await render();
await allNames(".tabbar button", "camera tabs");
await allNames("[data-testid=cam-panel] h2 > span:not(.pill)", "camera panel name");

// titles panel: the template picker is the engine's, the program monitor tag is the scene's
await open("titles"); await sub("designer"); await render();
await allNames(".mon.pgm .tag", "titles panel program tag");
check((await texts("#panel-title"))[0] !== "Titles and overlays", "the panel title is German", "panel title stayed English");

// rundown
await open("rundown"); await sub("rundown"); await render();
check(/^Weiter: (Mixer|Titles|Cameras|Take|Record)$/.test((await texts("[data-testid=rd-go] .rd-nextname"))[0] || ""), "the rundown's Next button is German around the step's own name", `Next: ${await texts("[data-testid=rd-go] .rd-nextname")}`);
await allNames("#main .step .step-name", "step names in the rundown");
await allNames("#main .step-what .what:first-child:not(.same)", "the scene each step shows");
await page.locator("[data-testid=rd-edit]").click();   // what each step does is set in the rundown's edit mode
await page.locator('[data-cueopen="0"]').click(); await render();
const cueScenes = (await opts("[data-cuescene] [role=radio] > [data-no-i18n]")).filter((x) => x !== "Please stand by"); check(cueScenes.length > 0 && cueScenes.every((x) => KEYS.has(x)), `the step editor's scene tiles read in English: ${[...new Set(cueScenes)].join(", ")}`, `step scenes: ${cueScenes}`);
check((await opts('[data-cuescene] [data-scene=""]'))[0] === "Keine Änderung", "while its No change tile is German", `no-change tile: ${await opts('[data-cuescene] [data-scene=""]')}`);
const cueNames = await page.locator("[data-cuename]").evaluateAll((l) => l.map((e) => e.value)); check(cueNames.length === 1 && cueNames.every((x) => KEYS.has(x)), "a step's name keeps its words in the editor", `steps: ${cueNames}`);

console.log(`\n${passes} passed, ${failures} failed`);
await browser.close(); server.close();
process.exit(failures ? 1 : 0);
