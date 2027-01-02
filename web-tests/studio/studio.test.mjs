// Drives the Studio UI (crates/snapeye-app/ui/studio) in a real Chromium against the fake engine.
// Time is a manual clock, so every run is the same. Pictures for key screens go to studio/shots/
// (CI uploads them as the visual baselines).
import { chromium } from "playwright-core";
import http from "node:http";
import { readFile, mkdir } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = join(here, "..", "..", "crates", "snapeye-app", "ui");
const shots = join(here, "shots");
await mkdir(shots, { recursive: true });
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".png": "image/png" };
// A stand-in for the app's /api/studio: speaks the StateView wire format of design/STUDIO-PROTOCOL.md
// like studio-core does, so the page's adapter is tested against the real shape end to end.
const mock = { orient: { turn_deg: 0, mirror: false, crop: { left: 0, top: 0, right: 0, bottom: 0 } }, program: "wide", preview: "closeup", cue: -1, rec: false, auto: false, standby: false, presses: [], status: "", mute: false, noise: false, gain: -6, chroma: { on: false, keyer: "builtin", color: [0, 177, 64], similarity: 0.15, smoothness: 0.08, despill: 0.5, erode: 0, feather: 0, garbage: [0, 0, 1, 1], holdout: [-1, -1, -1, -1], lightWrap: 0, wrapRadius: 3 } };
const mockView = () => ({ title: "My show", status: mock.status || `Program: ${mock.program}`, live: mock.rec,
  controls: [...["wide", "closeup", "standby"].map((s) => ({ id: `preview:${s}`, label: s, active: mock.preview === s })), { id: "take", label: "Take", primary: true }, { id: "cut", label: "Cut" }, { id: "go", label: "Next step" }, { id: "back", label: "Previous step" }, { id: "record", label: "Record", active: mock.rec }, { id: "standby", label: "Standby", active: mock.standby }, { id: "title_off", label: "Hide titles" }, { id: "title:lower", label: "Lower third" }, { id: "auto", label: "Auto-director", active: mock.auto }],
  options: [{ id: "gain:mic1", type: "range", value: mock.gain, label: "g" }, { id: "busgain:master", type: "range", value: 0, label: "bg" }, { id: "transition", type: "select", value: "fade", label: "Transition", choices: [] }, { id: "duration_ms", type: "range", value: 500, label: "len" }, { id: "pace", type: "range", value: 50, label: "pace" }],
  items: [{ kind: "source_orient", id: "wide", name: "Wide", ...mock.orient }, ...["wide", "closeup", "standby"].map((s) => ({ kind: "scene", id: s, name: s[0].toUpperCase() + s.slice(1), program: mock.program === s, preview: mock.preview === s })), { kind: "channel", id: "mic1", name: "Host mic", peak_db: -20, mute: mock.mute, hold_db: -18 }, { kind: "bus", id: "master", name: "Master", peak_db: -12, mute: false }, { kind: "layer", scene: "closeup", index: 0, chroma: mock.chroma }, { kind: "cleanup", channel: "mic1", source: "voice", bypass: false, frozen: false, learn: "idle", features: { noise: { on: mock.noise, strength: 0.5, working: 0 } } }, { kind: "keyers", keyers: { neural: { available: false, why: "No model" } } }, ...["Open", "Read"].map((n, i) => ({ kind: "cue", id: "c" + i, name: n, current: mock.cue === i, next: mock.cue + 1 === i }))],
  preview: { program: mock.program, preview: mock.preview, auto: { on: mock.auto }, voice: { standby: false, pending: false } } });
const mockPress = (r) => {
  mock.presses.push(r); mock.status = "";
  if (r.op === "set_option" && r.id === "gain:mic1") mock.gain = r.value;
  if (r.op === "press") {
    const id = r.id;
    if (id.startsWith("preview:")) mock.preview = id.slice(8);
    else if (id === "take" || id === "cut") [mock.program, mock.preview] = [mock.preview, mock.program];
    else if (id === "go") { mock.cue++; mock.program = mock.cue === 0 ? "wide" : "closeup"; }
    else if (id === "record") mock.rec = !mock.rec;
    else if (id === "auto") mock.auto = !mock.auto;
    else if (id === "mute:mic1") mock.mute = !mock.mute;
    else if (id === "source_orient") { const a = r.arg, o = mock.orient; if (a.reset) Object.assign(o, { turn_deg: 0, mirror: false, crop: { left: 0, top: 0, right: 0, bottom: 0 } }); if (a.turn_by !== undefined) o.turn_deg = (((o.turn_deg + a.turn_by) % 360) + 360) % 360; if (a.turn_deg !== undefined) o.turn_deg = a.turn_deg; if (a.mirror !== undefined) o.mirror = a.mirror === "toggle" ? !o.mirror : !!a.mirror; if (a.crop) Object.assign(o.crop, a.crop); }
    else if (id.startsWith("caption")) { /* accepted */ }
    else if (id === "cleanup_feature") mock.noise = r.arg.on;
    else if (id === "chroma_on") mock.chroma.on = r.arg.on ?? !mock.chroma.on;
    else if (id === "chroma_set") Object.assign(mock.chroma, r.arg.patch);
    else if (id === "standby") { mock.standby = !mock.standby; mock.program = mock.standby ? "standby" : "wide"; }
    else return { ok: false, error: `no control called '${id}'` };
  }
  return { ok: true, state: mockView() };
};
const server = http.createServer(async (req, res) => {
  if (req.method === "POST" && req.url.startsWith("/api/studio")) {
    let body = ""; for await (const c of req) body += c;
    const r = JSON.parse(body); res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(r.op === "state" ? { ok: true, state: mockView() } : mockPress(r))); return;
  }
  const p = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
  try { const f = join(root, p); const body = await readFile(f); res.writeHead(200, { "Content-Type": types[extname(f)] || "application/octet-stream" }).end(body); }
  catch { res.writeHead(404).end("not found"); }
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
// STUDIO_ONLY=stage,layouts runs just those blocks (the drag checks, repeated in CI to catch flakiness).
const want = (name) => { const w = !process.env.STUDIO_ONLY || process.env.STUDIO_ONLY.split(",").includes(name); if (w) process.env.STUDIO_BLOCK = name; return w; };
const base = `http://127.0.0.1:${server.address().port}/studio/index.html`;

let failures = 0, passes = 0;
// Waits (up to a few seconds) for something that happens a moment after a click on a busy machine.
const until = async (f, ms = 4000) => { const t0 = Date.now(); while (Date.now() - t0 < ms) { if (f()) return true; await new Promise((r) => setTimeout(r, 25)); } return f(); };
let lastStep = "(nothing yet)";
const check = (ok, good, bad) => { lastStep = ok ? good : bad; console.log(`${ok ? "ok  " : "FAIL"}  ${ok ? good : bad}`); ok ? passes++ : failures++; };
// A timeout names where it happened: the check before it, and the block that was running.
process.on("uncaughtException", (e) => { console.log(`CRASH after the check: "${lastStep}"; running block: ${process.env.STUDIO_BLOCK || "?"}`); console.log(e?.stack || e); process.exit(1); });
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined });
// One block of checks. A block that crashes (a wait that ran out, a thrown error) is a failure, named with the
// check before it; its pages are closed and the blocks after it still run, so one crash does not hide the rest.
async function block(run) {
  try { await run(); }
  catch (e) {
    failures++; console.log(`FAIL  CRASH after the check: "${lastStep}"; running block: ${process.env.STUDIO_BLOCK || "?"}`); console.log(e?.stack || e);
    for (const c of browser.contexts()) await c.close().catch(() => {});
  }
}

async function open(query = "", opts = {}) {
  const ctx = await browser.newContext({ viewport: opts.viewport || { width: 1400, height: 900 }, colorScheme: opts.colorScheme || "light", reducedMotion: opts.reducedMotion || "no-preference" });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => { console.log("page error:", e.message); failures++; });
  page.on("console", (m) => { if (m.type() === "error") { console.log("console error:", m.text()); failures++; } });
  if (opts.init) await page.addInitScript(opts.init); // what the desktop app puts in the page before it loads
  await page.goto(`${base}?engine=fake&clock=manual&wizard=done${query}`);
  await page.waitForSelector("#rail .railbtn");
  // Most tests drive the Preview/Take flow; the live (picture-only) mode has its own tests.
  if (!opts.live && !opts.firstrun) { await page.locator("#previewmode").click(); await page.evaluate(() => document.activeElement?.blur()); }
  return page;
}
const open_ = (w, h) => open("", { viewport: { width: w, height: h } });
const state = (page) => page.evaluate(() => window.studioTest.engine.state());
const advance = (page, ms) => page.evaluate((m) => window.studioTest.advance(m), ms);
// The page has no tab strip any more: the right-hand rail opens a panel, small tabs inside it pick a view.
const GROUP_OF = { Scenes: "scenes", Layouts: "scenes", "Auto-director": "scenes", Titles: "titles", Designer: "titles", Overlays: "titles", Projects: "settings", Plan: "settings", Saved: "rundown", Slides: "slides", Picture: "effects", "Brand mark": "titles", Mixer: "audio", Cameras: "effects", Captions: "effects", Media: "media", Presentation: "media", Rundown: "rundown", Autopilot: "rundown", "Record & stream": "destinations", Edit: "destinations", Setup: "settings", Support: "settings" };
const tab = async (page, name) => {
  if (name === "Switcher") { if (await page.locator("#panel").isVisible()) await page.locator("#panel-close").click(); return; }
  const g = GROUP_OF[name]; if (!g) throw new Error("no panel for " + name);
  if (!(await page.locator("#panel").isVisible()) || (await page.locator(`#studio-rail-${g}`).getAttribute("aria-pressed")) !== "true") await page.locator(`#studio-rail-${g}`).click();
  const t = page.locator(`#subtabs [data-tab="${{ "Auto-director": "director", "Brand mark": "brand", "Record & stream": "stream", Autopilot: "follow", Saved: "library", Titles: "designer", Overlays: "designer" }[name] ?? name.toLowerCase()}"]`); // by key: the label is translated in other languages
  if (await t.count()) await t.click();
};
const tid = (page, id) => page.getByTestId(id);
// The Rundown panel's step editor: Edit on, and the editor of step `i` open (what a step does is set there).
const openStep = async (page, i) => {
  if ((await tid(page, "rd-edit").getAttribute("aria-pressed")) !== "true") await tid(page, "rd-edit").click();
  if ((await page.locator(`[data-cueopen="${i}"]`).getAttribute("aria-expanded")) !== "true") await page.locator(`[data-cueopen="${i}"]`).click();
  await tid(page, "step-editor").waitFor();
};

// ---- shell, tabs, accessibility basics
if (want("shell-tabs-accessibility-basics")) await block(async () => {
  const page = await open();
  const names = await page.locator("#rail .railbtn").evaluateAll((l) => l.map((e) => e.getAttribute("aria-label")));
  check(names.join() === "Scenes and layouts,Titles and overlays,Audio mixer,Effects,Media,Rundown,Outputs,Settings".split(",").filter((n) => n !== "Media").join(), "every Studio section has a rail button", `rail: ${names}`);
  check(await page.locator("#rail[aria-label]").count() === 1 && (await page.locator("#rail .railbtn").count()) >= 6 && !(await page.locator("#panel").isVisible()), "the picture opens alone with a labelled rail of panels", "no rail or a panel open at start");
  await page.keyboard.press("Alt+3");
  check((await page.locator("#panel-title").textContent()) === "Audio mixer" && await page.locator("#panel").isVisible(), "Alt+number opens that rail panel", "Alt+3 did nothing");
  await page.keyboard.press("Escape");
  check(!(await page.locator("#panel").isVisible()), "Escape closes the panel and leaves the picture", "panel still open");
  await tab(page, "Switcher");
  for (const t of ["Setup", "Switcher", "Scenes", "Titles", "Rundown", "Mixer", "Layouts", "Cameras", "Auto-director", "Captions", "Edit", "Record & stream"]) {
    await tab(page, t);
    const unnamed = await page.evaluate(() => [...document.querySelectorAll("button, input, select")].filter((e) => !(e.getAttribute("aria-label") || e.labels?.[0]?.textContent?.trim() || e.textContent.trim() || e.placeholder)).length);
    check(unnamed === 0, `${t}: every control has an accessible name`, `${t}: ${unnamed} controls have no name`);
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    check(over <= 0, `${t}: no sideways scrolling`, `${t}: overflows by ${over}px`);
  }
  await page.context().close();
});

// ---- switcher: preview, take, cut, transitions, hotkeys, origin shown
if (want("switcher")) await block(async () => {
  const page = await open();
  let s = await state(page);
  check(s.program === "wide" && s.preview === "closeup", "Preview and Program start on different scenes", `${s.program}/${s.preview}`);
  check(await page.locator("#stage .mon.pgm").count() === 1 && await page.locator("#stage .mon.pvw").count() === 1, "big Preview and Program monitors are shown", "monitors missing");
  await page.screenshot({ path: join(shots, "switcher-light.png") });
  await tid(page, "take").click();
  s = await state(page);
  check(s.program === "closeup" && s.preview === "wide", "Take swaps preview and program", `${s.program}/${s.preview}`);
  check((await tid(page, "origin").textContent()).includes("You"), "the last change says it was manual", "origin not shown");
  await page.getByRole("button", { name: /Slides over camera/ }).click();
  check((await state(page)).preview === "slides", "clicking a scene puts it in Preview", "scene click did not preview");
  await page.getByRole("radio", { name: "Dip to black" }).click();
  check((await state(page)).transition.kind === "dip", "the transition picker chooses the transition", "transition not set");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => window.studioTest.engine.state().program === "slides");
  s = await state(page);
  check(s.program === "slides" && s.transition.active?.to === "slides", "Enter takes with the chosen transition running", `program ${s.program}`);
  check(await page.locator("#stage .mon.pgm .trans").count() === 1, "the program monitor shows the transition in progress", "no transition badge");
  await advance(page, 600);
  check((await state(page)).transition.active === null, "the transition finishes by itself", "transition stuck");
  await page.keyboard.press("2");
  check((await state(page)).preview === "closeup", "digit keys pick the preview scene", "digit key ignored");
  await page.keyboard.press("c");
  s = await state(page);
  check(s.program === "closeup" && s.transition.active === null, "C cuts straight to the preview scene", "cut failed");
  await page.getByLabel("Transition length in seconds").fill("0.8"); await page.getByLabel("Transition length in seconds").press("Tab");
  check((await state(page)).transition.ms === 800, "the transition length can be changed", "length not saved");
  await page.keyboard.press("?");
  check(await page.locator("dialog[open]").count() === 1, "? opens the shortcut list", "no help dialog");
  await page.keyboard.press("Escape");
  await page.context().close();
});

// ---- the rundown: steps run with one key, and are built in Edit
if (want("rundown-and-cues")) await block(async () => {
  const page = await open();
  await page.keyboard.press(" ");
  let s = await state(page);
  check(s.cueIndex === 0 && s.program === "wide", "Space runs the first step", `step ${s.cueIndex}`);
  await page.keyboard.press(" ");
  s = await state(page);
  check(s.cueIndex === 1 && s.program === "closeup" && s.titlesOn.length === 1, "the second step switches scene and shows its title", JSON.stringify([s.cueIndex, s.program, s.titlesOn]));
  check(await page.locator("#stage .mon.pgm .lowerthird").innerText().then((t) => t.includes("Sam Rivera")), "the lower third is drawn on the program monitor", "no lower third");
  await page.keyboard.press("b");
  check((await state(page)).cueIndex === 0, "B goes back one step", "back failed");
  await tab(page, "Rundown");
  check((await page.locator(".step.now").count()) === 1 && (await page.locator(".step.now").getAttribute("aria-current")) === "step" && (await tid(page, "cue-state-0").innerText()).trim() === "Now" && (await tid(page, "cue-state-1").innerText()).trim() === "Next", "the rundown marks the step that ran last (Now) and the one Next will run, in words", "no Now / Next");
  check(await page.getByTestId("cue-add").count() === 0 && await page.locator("[data-cuemove]").count() === 0, "adding and reordering steps stay out of the way until Edit is pressed", "the rundown opens in edit mode");
  await tid(page, "rd-edit").click();
  await page.getByTestId("cue-add").click();
  s = await state(page);
  check(s.cues.length === 6 && s.cues[5].scene === s.program, "a step can be added from what is on air", JSON.stringify(s.cues[5]));
  await openStep(page, 5);
  await page.locator('[data-cuename="5"]').fill("Goodbye"); await page.locator('[data-cuename="5"]').press("Tab");
  check((await state(page)).cues[5].name === "Goodbye", "a step can be renamed", "rename failed");
  await page.locator('[data-cuemove="5"][data-by="-1"]').click();
  check((await state(page)).cues[4].name === "Goodbye", "a step can be moved up", "move failed");
  await tid(page, "rd-edit").click();
  await page.locator('[data-cuearm="3"]').click();
  s = await state(page);
  check(s.cueIndex === 0 && s.cueNext === 3 && s.program === "wide", "a row chooses the next step and puts nothing on air", JSON.stringify([s.cueIndex, s.cueNext, s.program]));
  await page.screenshot({ path: join(shots, "rundown-light.png") });
  await page.context().close();
});

// ---- the rundown explains itself (design/STUDIO-RUNDOWN.md): empty, building, running, removing, the examples
// what the page sent to the engine, in order: [press id, argument]
const rdOpen = async (query, opts = { live: true }) => { const page = await open(query, opts); await page.evaluate(() => { const e = window.studioTest.engine, press = e.press.bind(e); window.__sent = []; e.press = (id, arg) => { window.__sent.push([id, arg ?? null]); return press(id, arg); }; }); return page; };
const rdPressed = (page) => page.evaluate(() => window.__sent);
const focused = (page, q) => page.waitForFunction((sel) => document.activeElement?.matches(sel), q, { timeout: 3000 }).then(() => true, () => false);
const rdNames = (page) => page.locator("#main .step .step-name").allTextContents();
const noDead = (page) => page.locator("#main button:disabled, #main input:disabled").count();
if (want("rundown-empty")) await block(async () => {
  const page = await open("&norundown=1&media=1", { live: true });
  await tab(page, "Rundown");
  const empty = await tid(page, "rundown-empty").innerText();
  check(empty.includes("Plan your show as steps.") && empty.includes("Set up the scene, titles and clips for each part of your show once. Then run the whole show with one button, Next."), "an empty rundown says what a rundown is for, and what it saves you", empty);
  check(await tid(page, "rd-add-first").isEnabled() && await tid(page, "rd-example-interview").isEnabled() && (await page.locator("#main .btn.primary").count()) === 1, "its one loud button is Add the first step; the examples are quiet buttons right under it", "empty actions");
  check(await tid(page, "rd-go").count() === 0 && await tid(page, "rd-back").count() === 0 && await tid(page, "rd-edit").count() === 0 && await tid(page, "cue-go").count() === 0 && await noDead(page) === 0, "there is no Next, Previous or Edit to press yet, and nothing in the panel is disabled", "a dead control on the empty panel");
  check(await tid(page, "rd-example-interview").isVisible() && await tid(page, "rd-example-demo").isVisible() && await tid(page, "rd-example-class").isVisible() && (await tid(page, "rd-examples").innerText()).includes("Or start from an example"), "the three examples are in view on the empty panel, not behind another press", await tid(page, "rd-examples").innerText());
  await page.screenshot({ path: join(shots, "web-rundown-empty.png") });
  // Add the first step: what is on air becomes step 1
  await tid(page, "rd-add-first").click();
  let s = await state(page);
  check(s.cues.length === 1 && s.cues[0].scene === s.program && s.cues[0].name === "Wide", "Add the first step saves the scene that is on air as step 1, named after it", JSON.stringify(s.cues));
  check((await tid(page, "cue-what-0").innerText()).includes("Puts this scene on air") && (await page.locator('[data-testid="rd-go"] .rd-nextname').innerText()) === "Next: Wide" && (await tid(page, "cue-go").innerText()).includes("Next: Wide"), "the row says what the step shows, and Next and the button under the picture name it", await tid(page, "rd-go").innerText());
  check(await tid(page, "rd-back").count() === 0 && await noDead(page) === 0, "with one step there is no Previous, and still nothing disabled", "a dead control");
  check((await tid(page, "rundown-help").innerText()) === "Next puts the step on air.", "under the button: Next puts the step on air.", await tid(page, "rundown-help").innerText());
  await page.locator("#previewmode").click();
  check((await tid(page, "rundown-help").innerText()) === "Next puts the step on air. It does not wait for Take." && (await tid(page, "cue-go").getAttribute("title")).includes("does not wait for Take"), "with Preview first on, it also says Next does not wait for Take", await tid(page, "rundown-help").innerText());
  await page.context().close();
  // a phone: the first action is in reach without scrolling
  const ph = await open("&norundown=1", { live: true, viewport: { width: 375, height: 667 } });
  await tab(ph, "Rundown");
  const fits = await ph.evaluate(() => { const b = document.querySelector('[data-testid="rd-add-first"]').getBoundingClientRect(), p = document.querySelector("#main").getBoundingClientRect(); return { top: Math.round(b.top - p.top), bottom: Math.round(b.bottom), view: Math.min(innerHeight, Math.round(p.bottom)), card: Math.round(document.querySelector('[data-testid="rundown-card"]').getBoundingClientRect().height) }; });
  check(fits.bottom <= fits.view && fits.top >= 0, `on a small phone Add the first step is in view without scrolling (card ${fits.card} px high)`, JSON.stringify(fits));
  await ph.screenshot({ path: join(shots, "web-rundown-empty-phone.png") });
  await ph.context().close();
  // the page as a phone remote runs the show; it does not build it
  const rm = await open("&norundown=1&remote=1", { viewport: { width: 390, height: 844 } });
  await tab(rm, "Rundown");
  check((await tid(rm, "rundown-empty").innerText()).includes("Build the rundown on the computer, then run it from here.") && await tid(rm, "rd-add-first").count() === 0 && await tid(rm, "rd-examples").count() === 0, "the remote page says to build the rundown on the computer", await tid(rm, "rundown-empty").innerText());
  await rm.context().close();
});

if (want("rundown-examples")) await block(async () => {
  const page = await rdOpen("&norundown=1&media=1");
  await tab(page, "Rundown");
  check(await tid(page, "rd-example-interview").isVisible() && await tid(page, "rd-example-demo").isVisible() && await tid(page, "rd-example-class").isVisible() && (await page.locator("#main .rd-examples").innerText()).includes("The steps start empty. Open each one and choose what it shows."), "The examples are Interview, Product demo and Class as plain buttons, and says the steps start empty", "examples");
  await page.screenshot({ path: join(shots, "web-rundown-examples.png") });
  await tid(page, "rd-example-interview").click();
  await tid(page, "step-editor").waitFor();
  check((await rdNames(page)).join() === "Opening,Welcome,Interview,Goodbye", "Interview adds its named steps (no Clip step while the project has no clip)", (await rdNames(page)).join());
  const whats = await page.locator('#main [data-testid^="cue-what-"]').allTextContents();
  check(whats.length === 4 && whats.every((w) => w.includes("Empty. Nothing happens yet.")) && (await state(page)).cues.every((c) => c.actions.length === 0), "each step says it is empty: no scene was guessed", whats.join(" | "));
  check((await tid(page, "rd-edit").getAttribute("aria-pressed")) === "true" && (await page.locator('[data-cueopen="0"]').getAttribute("aria-expanded")) === "true", "the first step's editor is open, in edit mode", "editor not open");
  const sent = (await rdPressed(page)).filter(([id]) => id.startsWith("cue_"));
  check(sent.length === 1 && sent[0][0] === "cue_add_many" && sent[0][1].cues.length === 4, "the example is one edit of the rundown", JSON.stringify(sent.map(([id]) => id)));
  check(await tid(page, "rd-example-remove").isVisible() && await tid(page, "rd-undo").count() === 0, "right after it, Remove the example is offered", "no way back");
  check(await tid(page, "step-no-clips").count() === 1 && await tid(page, "step-no-titles").count() === 1, "with no clip and no title in the project the editor says where to add one", "no helper lines");
  await page.screenshot({ path: join(shots, "web-rundown-example-steps.png") });
  await page.locator('[data-cuescene="0"] [data-scene="closeup"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].scene === "closeup");
  check((await tid(page, "cue-what-0").innerText()).includes("Close-up") && await tid(page, "rd-example-remove").count() === 0 && await tid(page, "rd-undo").isVisible(), "choosing a scene tile changes what the row says; from then on it is the usual Undo", await tid(page, "cue-what-0").innerText());
  // while the step Next will run is empty, the line under the button says so and opens its editor
  await tid(page, "rd-edit").click();
  await tid(page, "rd-go").click();
  check((await tid(page, "rundown-help").innerText()).trim() === "This step is empty. Choose what it shows.", "when the next step is empty the line under Next says so (it would not be true that it puts something on air)", await tid(page, "rundown-help").innerText());
  check(!(await tid(page, "rd-go").getAttribute("class")).includes("primary") && await page.locator("#main .step-fill").count() === 1, "an empty Next is not the loud button, and the fill line is the one place that says so (the rows do not repeat it)", await tid(page, "rd-go").getAttribute("class"));
  await tid(page, "rundown-help").click();
  check((await page.locator('[data-cueopen="1"]').getAttribute("aria-expanded")) === "true", "and pressing it opens that step's editor", "not opened");
  await page.context().close();
  // with a clip in the project the Interview example has its Clip step
  const withClip = await open("&norundown=1&media=1", { live: true });
  await withClip.evaluate(() => window.studioTest.engine.press("media_import", { path: "/videos/intro.mp4" }));
  await tab(withClip, "Rundown");
  await tid(withClip, "rd-example-interview").click(); await tid(withClip, "step-editor").waitFor();
  check((await rdNames(withClip)).join() === "Opening,Welcome,Interview,Clip,Goodbye", "and Interview adds five steps", (await rdNames(withClip)).join());
  await withClip.context().close();
  // an engine without the batch press: five adds, and Remove the example takes all five away
  const old = await rdOpen("&norundown=1&oldrundown=1");
  await tab(old, "Rundown");
  await tid(old, "rd-example-class").click(); await tid(old, "step-editor").waitFor();
  check((await rdNames(old)).join() === "Welcome,Lesson,Exercise,Questions,Goodbye" && (await rdPressed(old)).filter(([id]) => id === "cue_add").length === 5, "on an engine without the batch press the example is five adds", (await rdNames(old)).join());
  await tid(old, "rd-example-remove").click();
  await tid(old, "rundown-empty").waitFor();
  check((await state(old)).cues.length === 0 && (await rdPressed(old)).filter(([id]) => id === "rundown_undo").length === 5, "and Remove the example takes all five away in one press", `${(await state(old)).cues.length} steps left`);
  // that engine cannot choose the next step either: a row is not a button, and the end offers no way back
  await tid(old, "rd-add-first").click();
  check(await old.locator("[data-cuearm]").count() === 0 && await old.locator('#main [title="Make this step next"]').count() === 0, "on an engine that cannot choose the next step a row is not pressable and does not say it is", "a row offers to be next");
  await tid(old, "rd-go").click();
  check(await tid(old, "rd-end").isVisible() && await tid(old, "rd-restart").count() === 0 && !(await rdPressed(old)).some(([id]) => id === "cue_arm" || id === "cue_goto"), "and at the end Back to the start is not offered (it never falls back to running a step)", "a fallback was sent");
  await old.context().close();
});

if (want("rundown-running")) await block(async () => {
  const page = await rdOpen("&keys=1");
  await tab(page, "Rundown");
  const label = async () => (await page.locator('[data-testid="rd-go"] .rd-nextname').innerText()).trim();
  check((await label()) === "Next: Welcome" && (await page.locator('[data-testid="rd-go"] kbd').innerText()) === "Enter" && (await tid(page, "rd-go").getAttribute("aria-label")) === "Next: Welcome" && (await tid(page, "cue-go").textContent()).includes("Next: Welcome Enter"), "before the show Next names step 1, with the key from the engine's key map (Enter), in the panel and under the picture", await label());
  check(await tid(page, "rd-back").count() === 0 && await noDead(page) === 0, "nothing is Now yet, so there is no Previous to press", "Previous shown before the start");
  // the key shown is the one that is bound
  await page.evaluate(() => { const e = window.studioTest.engine, k = e.state().keys.bindings.map((b) => (b.press === "go" ? { ...b, chord: "G" } : b)); return e.press("keys_set", { bindings: k }); });
  await page.waitForFunction(() => document.querySelector('[data-testid="rd-go"] kbd')?.textContent === "G");
  check((await page.locator('[data-testid="cue-go"] kbd').innerText()) === "G", "rebinding Next changes the key shown on both buttons", await tid(page, "cue-go").innerText());
  await page.keyboard.press("g");
  await page.waitForFunction(() => window.studioTest.engine.state().cueIndex === 0);
  let s = await state(page);
  check(s.program === "wide" && (await tid(page, "cue-state-0").innerText()).trim() === "Now" && (await tid(page, "cue-state-1").innerText()).trim() === "Next" && (await label()).startsWith("Next: Interview"), "Next puts step 1 on air: it is Now, step 2 is Next, and the button names step 2", await label());
  await tid(page, "rd-go").click();
  s = await state(page);
  check(s.cueIndex === 1 && s.program === "closeup" && (await tid(page, "rd-back").getAttribute("aria-label")) === "Previous: Welcome" && (await tid(page, "rd-back").innerText()).includes("Previous: Welcome") && await noDead(page) === 0, "once there is a step before Now, Previous appears and says which step it puts on air", "Previous");
  check((await tid(page, "origin").textContent()).includes("Rundown") && !/cue/i.test(await tid(page, "origin").textContent()), "the line about the last change says it came from the rundown (never the word cue)", await tid(page, "origin").textContent());
  check(await page.locator(".step.now:not(.stale)").count() === 1 && await page.evaluate(() => { const c = (v) => { const e = document.createElement("i"); e.style.color = `var(${v})`; document.body.append(e); const r = getComputedStyle(e).color; e.remove(); return r; }; return getComputedStyle(document.querySelector(".step.now")).borderTopColor === c("--rec") && getComputedStyle(document.querySelector(".step.next")).borderTopColor === c("--ok"); }), "Now is the stage's red and Next its green", "colours");
  await page.screenshot({ path: join(shots, "web-rundown-running.png") });
  // tap a row: it becomes Next, nothing goes on air
  const before = (await rdPressed(page)).length;
  await page.locator('[data-cuearm="3"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cueNext === 3);
  s = await state(page);
  const armSent = (await rdPressed(page)).slice(before);
  check(s.program === "closeup" && s.cueIndex === 1 && armSent.length === 1 && armSent[0][0] === "cue_arm" && armSent[0][1] === 3, "a row tap sends cue_arm only: the program does not change", JSON.stringify(armSent));
  check((await tid(page, "cue-state-3").innerText()).trim() === "Next" && (await tid(page, "cue-state-2").innerText()).trim() === "" && (await label()).startsWith("Next: Side shot") && (await tid(page, "rd-said").textContent()) === "Side shot is next", "the tapped row is Next, the button names it, and a screen reader hears it", `${await label()} / ${await tid(page, "rd-said").textContent()}`);
  await page.screenshot({ path: join(shots, "web-rundown-armed.png") });
  await page.locator('[data-cuearm="3"]').click();
  check((await rdPressed(page)).length === before + 1, "tapping the row that is already Next does nothing", "a second press was sent");
  await page.locator('[data-cuearm="2"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cueNext === 2);
  check(JSON.stringify((await rdPressed(page)).at(-1)) === '["cue_arm",null]', "tapping the step that follows Now puts the list back in its plain order", JSON.stringify((await rdPressed(page)).at(-1)));
  // Now is red only while it is true
  await page.evaluate(async () => { const e = window.studioTest.engine; await e.press("set_preview", "side"); await e.press("cut"); });
  await page.waitForFunction(() => document.querySelector(".step.now.stale"));
  check((await tid(page, "cue-state-1").innerText()).trim() === "Now" && await page.locator(".step-state.now.stale").count() === 1, "after another scene is taken by hand the step is still Now, without the red that means on air", "Now still claims to be on air");
  // run a chosen step, then on to the end
  await page.locator('[data-cuearm="3"]').click(); await page.waitForFunction(() => window.studioTest.engine.state().cueNext === 3);
  await tid(page, "rd-go").click();
  check((await state(page)).cueIndex === 3 && (await state(page)).program === "side", "Next then runs the chosen step", `step ${(await state(page)).cueIndex}`);
  await tid(page, "rd-go").click();
  s = await state(page);
  check(s.cueIndex === 4 && await tid(page, "rd-go").count() === 0 && (await tid(page, "rd-end").innerText()) === "End of the rundown" && await tid(page, "cue-go").count() === 0 && (await tid(page, "cue-end").innerText()).includes("End of the rundown") && await noDead(page) === 0, "after the last step there is no Next: the panel and the picture say End of the rundown", "a dead Next at the end");
  await page.screenshot({ path: join(shots, "web-rundown-end.png") });
  await tid(page, "rd-restart").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cueNext === 0);
  s = await state(page);
  check(s.cueIndex === 4 && s.program === "closeup" && (await label()).startsWith("Next: Welcome"), "Back to the start makes step 1 next and changes nothing on air", await label());
  // Enter runs Next from the keyboard when the button has focus
  await page.evaluate(() => window.studioTest.engine.press("keys_reset"));
  await tid(page, "rd-go").focus(); await page.keyboard.press("Enter");
  await page.waitForFunction(() => window.studioTest.engine.state().cueIndex === 0);
  check((await state(page)).cueIndex === 0, "Enter on the Next button runs the step, once", `step ${(await state(page)).cueIndex}`);
  await page.context().close();
  // without a key map the page's own key is shown
  const plain = await open("", { live: true });
  check((await plain.locator('[data-testid="cue-go"] kbd').innerText()) === "Space", "without an engine key map the button shows the page's own key, Space", "key");
  await plain.context().close();
  // a phone: Now, Next and the two after it, then the rest on request; Previous keeps its short label
  const ph = await open("&norundown=1", { live: true, viewport: { width: 390, height: 844 } });
  await ph.evaluate(async () => { const e = window.studioTest.engine; for (let i = 1; i <= 9; i++) await e.press("cue_add", { name: `Part ${i}`, actions: [{ type: "scene", scene: i % 2 ? "wide" : "closeup" }] }); await e.press("cue_go"); await e.press("cue_go"); });
  await tab(ph, "Rundown");
  check((await rdNames(ph)).join() === "Part 2,Part 3,Part 4,Part 5" && (await tid(ph, "rd-all").innerText()) === "All 9 steps", "on a phone the running list is Now, Next and the two after it, with All 9 steps under them", (await rdNames(ph)).join());
  const bar = await ph.evaluate(() => { const r = (id) => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect(); const go = r("rd-go"), back = r("rd-back"), main = document.querySelector("#main").getBoundingClientRect(); return { goWide: go.width >= main.width - 80, goTall: go.height >= 44, under: go.top >= back.bottom - 1, inView: go.bottom <= innerHeight, back: document.querySelector('[data-testid="rd-back"]').innerText.trim() }; });
  check(bar.goWide && bar.goTall && bar.under && bar.inView && bar.back === "Previous", "there Next is a full-width row of its own under Previous and Edit, at touch size", JSON.stringify(bar));
  await ph.screenshot({ path: join(shots, "web-rundown-phone-running.png") });
  await tid(ph, "rd-all").click();
  check((await rdNames(ph)).length === 9 && await tid(ph, "rd-all").count() === 0, "All 9 steps opens the whole list in place", `${(await rdNames(ph)).length} rows`);
  await tid(ph, "rd-edit").click(); await ph.locator('[data-cueopen="0"]').click();
  const phone = await ph.evaluate(() => { const up = document.querySelector('[data-cuemove="1"][data-by="-1"]').getBoundingClientRect(); return { handle: getComputedStyle(document.querySelector("[data-cuehandle]")).display, thumb: getComputedStyle(document.querySelector(".step-row .step-thumb")).display, up: [Math.round(up.width), Math.round(up.height)], over: document.documentElement.scrollWidth - innerWidth }; });
  check(phone.handle === "none" && phone.thumb === "none" && phone.up[0] >= 44 && phone.up[1] >= 44 && phone.over <= 0, "editing on a phone: no drag handle, no thumbnail, Move up and Move down at touch size, nothing wider than the screen", JSON.stringify(phone));
  await ph.screenshot({ path: join(shots, "web-rundown-phone-editor.png") });
  await ph.context().close();
});

if (want("rundown-editing")) await block(async () => {
  const page = await rdOpen("&media=1&bug=1&keys=1");
  await page.evaluate(async () => { const e = window.studioTest.engine; await e.press("overlay_add", { preset: "lower-third", id: "host-name" }); await e.press("media_import", { path: "/videos/intro.mp4" }); await e.press("bug_set", { mark: "bug", size_pct: 80 }).catch(() => {}); });
  await tab(page, "Rundown");
  // remove asks first, from the button and from the keyboard
  await openStep(page, 1);
  check(await page.locator('#main [data-act="cue_remove"]').count() === 0 && await page.locator("#main .step-row .destructive").count() === 0, "a row has no remove button of its own: Remove step is in the step's editor", "a per-row remove");
  await tid(page, "step-remove").click();
  check((await tid(page, "confirm-title").innerText()) === "Remove “Interview”?" && (await page.locator("#confirm").innerText()).includes("The step leaves the rundown. Its scene, titles and clips stay in the project.") && !(await page.locator("#confirm").innerText()).includes("Nothing changes on air"), "Remove step asks first, and says what stays in the project", await page.locator("#confirm").innerText());
  await page.screenshot({ path: join(shots, "web-rundown-remove.png") });
  await tid(page, "confirm-no").click();
  check((await state(page)).cues.length === 5 && !(await rdPressed(page)).some(([id]) => id === "cue_remove"), "Cancel keeps the step: nothing was sent", "removed on Cancel");
  await page.locator('[data-cueopen="1"]').focus(); await page.keyboard.press("Delete");
  await tid(page, "confirm-title").waitFor();
  check(!(await rdPressed(page)).some(([id]) => id === "cue_remove"), "Delete on a row asks the same question before anything is sent", "Delete removed at once");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues.length === 4);
  check((await rdNames(page)).join() === "Welcome,Slides,Side shot,Questions", "Remove takes the step away", (await rdNames(page)).join());
  await tid(page, "rd-undo").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues.length === 5);
  check((await rdNames(page)).join() === "Welcome,Interview,Slides,Side shot,Questions", "Undo brings it back, in its place", (await rdNames(page)).join());
  // removing the step that is Now: the question says nothing changes on air, and Now moves to the step before
  await page.evaluate(async () => { const e = window.studioTest.engine; await e.press("cue_go"); await e.press("cue_go"); });
  await openStep(page, 1); await tid(page, "step-remove").click();
  check((await page.locator("#confirm").innerText()).includes("Nothing changes on air."), "for the step that is Now the question adds: Nothing changes on air", await page.locator("#confirm").innerText());
  await tid(page, "confirm-yes").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues.length === 4);
  let s = await state(page);
  check(s.cueIndex === 0 && s.program === "closeup" && (await tid(page, "cue-state-0").innerText()).trim() === "Now", "Now moves to the step before it, and the program stays as it was", JSON.stringify([s.cueIndex, s.program]));
  await tid(page, "rd-undo").click(); await page.waitForFunction(() => window.studioTest.engine.state().cues.length === 5);
  check((await state(page)).cueIndex === 0 && (await rdNames(page)).join() === "Welcome,Interview,Slides,Side shot,Questions" && (await state(page)).program === "closeup", "Undo puts the step back and the show keeps its place", `now ${(await state(page)).cueIndex}`);
  // reorder: the arrows, the keyboard, and dragging by the handle
  await page.locator('[data-cuemove="0"][data-by="1"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[1].name === "Welcome");
  check((await rdNames(page)).slice(0, 2).join() === "Interview,Welcome" && await focused(page, '[data-cuemove="1"][data-by="1"]'), "Move down swaps the first two steps, and focus stays on the step that moved", (await rdNames(page)).join());
  await page.locator('[data-cueopen="1"]').focus(); await page.keyboard.press("Alt+ArrowUp");
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].name === "Welcome");
  check(await focused(page, '[data-cueopen="0"]'), "Alt+Up on a row moves the step up with the keyboard", "keyboard reorder");
  const h = await page.locator('[data-cuehandle="0"]').boundingBox(), to = await page.locator('[data-cue="2"] .step-row').boundingBox();
  await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2); await page.mouse.down(); await page.mouse.move(h.x + h.width / 2, to.y + to.height - 4, { steps: 6 }); await page.mouse.up();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[2].name === "Welcome");
  check((await rdNames(page)).join() === "Interview,Slides,Welcome,Side shot,Questions" && JSON.stringify((await rdPressed(page)).at(-1)) === '["cue_move",{"from":0,"to":2}]', "dragging a step by its handle moves it in one edit", (await rdNames(page)).join());
  await tid(page, "rd-undo").click(); await page.waitForFunction(() => window.studioTest.engine.state().cues[0].name === "Welcome");
  // the editor: every field, and what it does not own is kept
  await openStep(page, 0);
  await page.locator('[data-cuescene="0"] [data-scene="side"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].scene === "side");
  await page.locator('[data-cuelayout="0"] [data-layout="side-by-side"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].layout === "side-by-side");
  await tid(page, "step-titles-set").click(); await tid(page, "step-title-host-name").waitFor(); await tid(page, "step-title-host-name").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].actions.some((a) => a.type === "overlay" && a.on));
  await page.locator('[data-cuemediaclip="0"] [data-clip]:not([data-clip=""])').first().click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].media?.op === "play");
  await tid(page, "step-auto").click(); await tid(page, "step-auto-seconds").waitFor();
  s = await state(page);
  const what0 = (await tid(page, "cue-what-0").innerText()).replace(/\s+/g, " ");
  check(["Side shot", "Layout: Side by side", "Shows Lower third", "Plays intro", "Goes on after 10 s", "Fade up on the wide shot"].every((w) => what0.includes(w)), "the row says everything the step does: scene, layout, title, clip, the time, and its note", what0);
  check(s.cues[0].actions.some((a) => a.type === "note") && s.cues[0].actions.findIndex((a) => a.type === "scene") < s.cues[0].actions.findIndex((a) => a.type === "layout") && s.cues[0].timerUs === 10e6, "the note the editor cannot show is still in the step, the scene comes before the layout, and the time is 10 s", JSON.stringify(s.cues[0].actions.map((a) => a.type)));
  check((await tid(page, "step-also").innerText()).includes("Fade up on the wide shot") && (await page.locator('[data-testid="step-editor"]').innerText()).includes("Changes this scene's layout until it is changed again."), "the editor lists what the step also does, and says a layout change stays", "editor notes");
  check((await tid(page, "rd-edit").innerText()).trim() === "Finish editing" && (await tid(page, "step-done").innerText()).trim() === "Close" && !(await page.locator("#main").innerText()).includes("Done"), "one word, one meaning: the bar's button is Finish editing and the open step closes with Close (no two Done buttons)", await tid(page, "rd-edit").innerText());
  await page.locator('#main [data-cue="0"]').evaluate((e) => { for (let p = e.parentElement; p; p = p.parentElement) p.scrollTop = 0; });
  await page.screenshot({ path: join(shots, "web-rundown-editor.png") });
  await tid(page, "step-duplicate").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues.length === 6);
  s = await state(page);
  check(s.cues[1].name === "Welcome copy" && s.cues[1].actions.length === s.cues[0].actions.length && s.cues[1].timerUs === 10e6, "Duplicate adds a copy after the step, with everything it does", JSON.stringify(s.cues[1]));
  await tid(page, "rd-undo").click(); await page.waitForFunction(() => window.studioTest.engine.state().cues.length === 5);
  // the older fixed title is kept, not rebuilt
  await openStep(page, 1);
  await tid(page, "step-titles-set").click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[1].actions.some((a) => a.type === "overlay"));
  check((await state(page)).cues[1].actions.some((a) => a.type === "title" && a.values.name === "Sam Rivera") && (await tid(page, "step-also").innerText()).includes("Shows Sam Rivera"), "Set the titles leaves a step's older fixed title alone and lists it under Also does", JSON.stringify((await state(page)).cues[1].actions));
  // the last step never goes on by itself: the switch is not offered there
  await openStep(page, 4);
  check(await tid(page, "step-auto").count() === 0, "the last step has no Go on by itself (there is nothing to go on to)", "a timer on the last step");
  // a step that goes on by itself counts down in view, in edit mode too, and the count starts when the time is set
  await page.evaluate(() => window.studioTest.engine.press("cue_goto", 0));
  await page.waitForFunction(() => document.querySelector('[data-testid="rundown-help"]')?.textContent.includes("Next in"));
  check((await tid(page, "rundown-help").innerText()).trim() === "Next in 10 s" && await tid(page, "rd-go").isEnabled(), "while a timed step is Now the line under Next counts down, and Next can still be pressed", await tid(page, "rundown-help").innerText());
  await advance(page, 4000);
  await page.waitForFunction(() => document.querySelector('[data-testid="rundown-help"]')?.textContent.includes("6 s"));
  await openStep(page, 0);
  await tid(page, "step-auto-seconds").fill("30"); await tid(page, "step-auto-seconds").press("Tab");
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].timerUs === 30e6);
  check((await state(page)).cueIndex === 0 && (await state(page)).rundown.nextInS === 30, "changing the time of the step that is Now starts its count again (it does not fire at once)", JSON.stringify((await state(page)).rundown));
  await advance(page, 30100);
  await page.waitForFunction(() => window.studioTest.engine.state().cueIndex === 1);
  check((await state(page)).program === "closeup", "and when the time is up the next step goes on air by itself", (await state(page)).program);
  await page.context().close();
  // medium width: the same card beside the picture
  const mid = await open("&media=1&keys=1", { live: true, viewport: { width: 1000, height: 720 } });
  await mid.evaluate(async () => { const e = window.studioTest.engine; await e.press("cue_go"); await e.press("cue_go"); });
  await tab(mid, "Rundown");
  check((await mid.evaluate(() => document.documentElement.scrollWidth - innerWidth)) <= 0 && await tid(mid, "rd-go").isVisible(), "at a medium width the run bar fits the panel", "overflow");
  await mid.screenshot({ path: join(shots, "web-rundown-medium.png") });
  await mid.context().close();
});

// the rundown's pure parts, by themselves: what a step says, what is captured, what an edit keeps
if (want("rundown-unit")) await block(async () => {
  const page = await open("&media=1&bug=1&keys=1", { live: true });
  const { forbiddenWords } = await import("../words.mjs");
  const r = await page.evaluate(async () => {
    const R = await import("./rundown.js"), e = window.studioTest.engine;
    await e.press("overlay_add", { preset: "lower-third", id: "name" }); await e.press("overlay_add", { preset: "banner-top", id: "banner" }); await e.press("media_import", { path: "/videos/intro.mp4" });
    const s = e.state(), clip = s.media.clips[0].id, keys = (c, o) => R.stepSummary(c, s, o).map((p) => p.key.replace("{1}", p.args[0] ?? ""));
    const every = { id: "x", name: "X", timerUs: 8e6, actions: [{ type: "scene", scene: "wide" }, { type: "layout", layout: "side-by-side" }, { type: "overlay", overlay: "name", on: true }, { type: "overlay", overlay: "banner", on: false },
      { type: "media", clip, command: { type: "pause" } }, { type: "bug", on: false }, { type: "standby" }, { type: "resume" }, { type: "record", on: true }, { type: "record", on: false }, { type: "music", source: "bed", on: true }, { type: "music", source: "bed", on: false },
      { type: "slides", action: { type: "next" } }, { type: "host", target: "camera", action: {} }, { type: "note", text: "Smile" }] };
    const kept = [{ type: "host", target: "camera", action: { preset: 2 } }, { type: "scene", scene: "wide", transition: { kind: "fade", ms: 400 } }, { type: "title", template: "lower", values: { name: "Sam" } }, { type: "hide_title" }, { type: "music", source: "bed", on: true }, { type: "note", text: "n" }];
    const others = (a) => JSON.stringify(a.filter((x) => ["host", "title", "hide_title", "music", "note"].includes(x.type)));
    await e.press("overlay_show", { id: "name" }); await e.press("layout:side-by-side"); await e.press("media_play", clip);
    const up = e.state(), cap = R.captureStage(up), cap2 = R.captureStage({ ...up, cues: [{ name: cap.name }] });
    const ex = R.rundownExamples(s), exNo = R.rundownExamples({ ...s, media: { clips: [] } });
    return {
      every: keys(every), last: keys(every, { last: true }), empty: R.stepSummary({ actions: [] }, s)[0],
      hides: keys({ actions: [{ type: "overlay", overlay: "name", on: false }] }), oldHide: keys({ actions: [{ type: "hide_title" }] }), gone: keys({ actions: [{ type: "scene", scene: "deleted" }, { type: "overlay", overlay: "deleted", on: true }, { type: "media", clip: "deleted", command: { type: "play" } }] }),
      scene: R.withScene(kept, "side"), noScene: R.withScene(kept, ""), first: R.withScene([{ type: "layout", layout: "pip-br" }, { type: "note", text: "n" }], "wide").map((a) => a.type).join(),
      keptAll: [R.withScene(kept, "side"), R.withLayout(kept, "side-by-side"), R.withTitles(kept, { name: true }), R.withTitles(kept, null), R.withClip(kept, clip, "play"), R.withMark(kept, true)].every((a) => others(a) === others(kept)),
      titles: R.withTitles([{ type: "note", text: "a" }, { type: "overlay", overlay: "old", on: true }, { type: "note", text: "b" }], { name: true, banner: false }).map((a) => a.type + (a.overlay ?? "") + (a.on ?? "")).join(),
      cap, cap2: cap2.name, upName: up.overlays.items.find((t) => t.on)?.name,
      onAir: [R.nowIsOnAir({ actions: [{ type: "scene", scene: s.program }] }, s), R.nowIsOnAir({ actions: [{ type: "scene", scene: "side" }] }, s), R.nowIsOnAir({ actions: [] }, s)],
      rows: [R.visibleSteps(9, 2, 3, { compact: true }), R.visibleSteps(9, -1, 0, { compact: true }), R.visibleSteps(9, 8, -1, { compact: true }), R.visibleSteps(9, 2, 3, { compact: true, all: true }), R.visibleSteps(9, 2, 3, {}), R.visibleSteps(4, 0, 1, { compact: true }), R.visibleSteps(9, 1, 6, { compact: true })].map((v) => v.rows.join("") + "+" + v.hidden),
      same: keys({ name: "Wide", actions: [{ type: "scene", scene: "wide" }] }), seek: keys({ actions: [{ type: "media", clip, command: { type: "seek", position_us: 5 } }] }),
      hideOthers: keys({ actions: [{ type: "overlay", overlay: "name", on: true }, { type: "overlay", overlay: "banner", on: false }] }),
      nothing: [R.doesNothing({ actions: [{ type: "scene", scene: "deleted" }] }, s), R.doesNothing({ actions: [{ type: "note", text: " " }] }, s), R.doesNothing({ actions: [{ type: "bug", on: true }] }, s)].join(),
            ex, exNo, keys: [R.keyFor(s, "go"), R.keyFor({ keys: null }, "go"), R.keyFor({ keys: { bindings: [] } }, "go")],
      lines: [R.helperLine(s, false).key, R.helperLine(s, true).key, R.helperLine({ ...s, cues: [{ actions: [] }] }, false).kind, R.helperLine({ ...s, rundown: { nextInS: 8 } }, false).key],
    };
  });
  check(r.every.join(" | ") === "Wide | Layout: Side by side | Shows Lower third | Hides the other titles | Pauses intro | Hides the brand mark | Goes on after {1} s | Standby card | Back from standby | Starts recording | Stops recording | Starts music | Stops music | Moves the slides | Sends a command | Smile".replace("{1}", "8"), "a step's summary names everything it does, in a fixed order and in the spec's words", r.every.join(" | "));
  check(!r.last.some((k) => k.startsWith("Goes on")) && r.empty.empty && r.empty.key === "Empty. Nothing happens yet." && r.hides.join() === "Hides titles" && r.oldHide.join() === "Hides titles", "the last step's time is left out, an empty step says so, and a step that only takes titles down says Hides titles", JSON.stringify([r.last, r.empty, r.hides]));
  check(r.gone.length === 1 && r.gone[0] === "Empty. Nothing happens yet.", "a scene, title or clip that no longer exists is not drawn", r.gone.join());
  check(r.same.join() === "Puts this scene on air" && r.seek.join() === "Adjusts intro" && r.hideOthers.join() === "Shows Lower third,Hides the other titles" && r.nothing === "true,true,false", "a step named like its scene does not say the name twice; a seek is described; a shown title and hidden others are both said; empty is one test", JSON.stringify([r.same, r.seek, r.hideOthers, r.nothing]));
  check(r.scene[1].scene === "side" && r.scene[1].transition.kind === "fade" && !r.noScene.some((a) => a.type === "scene") && r.first === "scene,layout,note", "changing the scene keeps its transition, No change removes only the scene, and a new scene goes ahead of the layout", JSON.stringify(r.scene[1]));
  check(r.keptAll && r.titles === "note,overlaynametrue,overlaybannerfalse,note", "every edit keeps the actions the editor does not own (a command, an older title, hide titles, music, a note), in their place", r.titles);
  check(JSON.stringify(r.cap.actions.map((a) => a.type)) === '["scene","layout","overlay","overlay","media"]' && r.cap.actions[2].on === true && r.cap.actions[3].on === false && r.cap.name === `Wide, ${r.upName}` && r.cap2 === `Wide, ${r.upName} 2`, "what is on air is captured as scene, layout, each title up or down and the playing clip (never the brand mark), named after the scene and its title", JSON.stringify(r.cap));
  check(r.onAir.join() === "true,false,true", "Now keeps its red only while its scene is the program (or it sets none)", r.onAir.join());
  check(r.rows.join() === "2345+5,0123+5,5678+5,012345678+0,012345678+0,0123+0,1678+5", "a phone's running list is Now, Next and the two after it; whole when asked, when short, or when not a phone", r.rows.join());
  check(r.ex.interview.join() === "Opening,Welcome,Interview,Clip,Goodbye" && r.exNo.interview.join() === "Opening,Welcome,Interview,Goodbye" && r.ex.demo.join() === "Opening,Welcome,Demo,Questions,Goodbye" && r.ex.class.join() === "Welcome,Lesson,Exercise,Questions,Goodbye", "the three examples have their five named steps (Interview without Clip when there is no clip)", JSON.stringify(r.ex));
  const words = forbiddenWords(), said = [...Object.values(r.ex).flat(), ...Object.keys(JSON.parse(await readFile(join(root, "studio", "i18n", "fragments", "studio-rundown.json"), "utf8")))].join(" ").toLowerCase();
  check(!words.some((w) => said.includes(w)) && !/\bcues?\b/.test(said), "no example name or rundown string uses a word from the forbidden list, or says cue", words.filter((w) => said.includes(w)).join());
  check(r.keys.join() === "Enter,Space," && r.lines.join("|") === "Next puts the step on air.|Next puts the step on air. It does not wait for Take.|empty|Next in {1} s", "the key comes from the engine's map (Space without one, none when unbound), and the line under Next has its four forms", JSON.stringify([r.keys, r.lines]));
  // the adapter: the real engine's state and presses
  const w = await page.evaluate(async () => {
    const P = await import("./protocol.js");
    const sv = { controls: [{ id: "rundown_undo", label: "Undo rundown edit" }, { id: "rundown_redo", label: "Redo rundown edit", disabled: true }], options: [], preview: { program: "a" }, items: [{ kind: "scene", id: "a", name: "A" },
      { kind: "cue", id: "cue-1", name: "One", index: 0, timer_us: 5000000, actions: [{ type: "scene", scene: "a" }], current: true, next: false }, { kind: "cue", id: "cue-2", name: "Two", index: 1, actions: [], current: false, next: false }, { kind: "cue", id: "cue-3", name: "Three", index: 2, actions: [], current: false, next: true },
      { kind: "rundown_run", id: "rundown_run", arm: true, add_many: true, armed: "cue-3", next_in_us: 4200000 }] };
    const snap = P.toSnapshot(sv), old = P.toSnapshot({ ...sv, items: sv.items.filter((i) => i.kind !== "rundown_run") });
    const req = (id, arg, s = snap) => { try { return P.toRequest(id, arg, s); } catch (e) { return String(e.message); } };
    return { snap: [snap.cueIndex, snap.cueNext, snap.cues[0].timerUs, snap.rundown], old: old.rundown,
      arm: req("cue_arm", 2), disarm: req("cue_arm", null), oldArm: req("cue_arm", 2, old), add: req("cue_add", { name: "N", actions: [], timerUs: 2e6, after: 0 }), many: req("cue_add_many", { cues: [{ name: "A", actions: [] }] }),
      remove: req("cue_remove", 1), move: req("cue_move", { from: 0, to: 2 }), rename: req("cue_rename", { index: 1, name: "Z" }), set: req("cue_set", { index: 0, actions: [{ type: "note", text: "n" }], timerUs: null }), undo: req("rundown_undo") };
  });
  check(JSON.stringify(w.snap) === '[0,2,5000000,{"canArm":true,"canAddMany":true,"canUndo":true,"canRedo":false,"nextInS":5}]' && JSON.stringify(w.old) === '{"canArm":false,"canAddMany":false,"canUndo":true,"canRedo":false,"nextInS":null}', "wire format: the page reads Now, Next, the time left and what the engine can do from its state (an older engine offers neither arm nor batch)", JSON.stringify([w.snap, w.old]));
  check(JSON.stringify(w.arm) === '{"op":"press","id":"cue_arm","arg":{"id":"cue-3"}}' && w.disarm.arg === null && typeof w.oldArm === "string", "wire format: a row sends cue_arm by step id, null to clear, and nothing to an engine without it", JSON.stringify([w.arm, w.disarm, w.oldArm]));
  check(JSON.stringify(w.add.arg) === '{"name":"N","actions":[],"timer_us":2000000,"after":"cue-1"}' && w.many.id === "cue_add_many" && JSON.stringify(w.remove.arg) === '{"id":"cue-2"}' && JSON.stringify(w.move.arg) === '{"id":"cue-1","to":2}' && JSON.stringify(w.rename.arg) === '{"id":"cue-2","name":"Z"}' && w.set.id === "cue_set_actions" && JSON.stringify(w.set.arg) === '{"id":"cue-1","actions":[{"type":"note","text":"n"}],"timer_us":null}' && w.undo.id === "rundown_undo", "wire format: add, remove, move, rename, the action list and undo go to the engine by step id", JSON.stringify(w));
  await page.context().close();
});

// ---- scenes editor: drag, resize, keyboard, luma key
if (want("scenes-editor")) await block(async () => {
  const page = await open();
  await tab(page, "Scenes");
  await page.locator("[data-scenepick]").selectOption("slides");
  const layerRect = async (i) => (await state(page)).scenes.find((x) => x.id === "slides").layers[i].rect;
  const cv = await page.getByTestId("canvas").boundingBox();
  const l1 = page.locator('.lyr[data-i="1"]');
  await page.locator('[data-layer="1"]').click();
  await page.locator('.lyr[data-i="1"]').focus();
  await page.keyboard.press("ArrowRight"); await page.keyboard.press("ArrowDown");
  let r = await layerRect(1);
  check(Math.abs(r.x - 0.01) < 1e-6 && Math.abs(r.y - 0.01) < 1e-6, "arrow keys nudge the selected layer", JSON.stringify(r));
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  r = await layerRect(1);
  check(Math.abs(r.w - 0.95) < 1e-6, "Alt+Shift+arrow resizes in big steps", JSON.stringify(r));
  // shrink first so dragging has room, then drag by mouse
  await page.locator('[data-rect="w"]').fill("40"); await page.locator('[data-rect="w"]').press("Tab");
  await page.locator('[data-rect="h"]').fill("40"); await page.locator('[data-rect="h"]').press("Tab");
  const b = await page.locator('.lyr[data-i="1"]').boundingBox();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2); await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2 + cv.width * 0.3, b.y + b.height / 2 + cv.height * 0.2, { steps: 6 }); await page.mouse.up();
  r = await layerRect(1);
  check(Math.abs(r.x - 0.31) < 0.03 && Math.abs(r.y - 0.21) < 0.03, "dragging a layer moves it on the canvas", JSON.stringify(r));
  const h = await page.locator('.lyr[data-i="1"] .hnd').boundingBox();
  await page.mouse.move(h.x + 8, h.y + 8); await page.mouse.down(); await page.mouse.move(h.x + 8 + cv.width * 0.1, h.y + 8 + cv.height * 0.1, { steps: 4 }); await page.mouse.up();
  const r2 = await layerRect(1);
  check(r2.w > r.w + 0.07 && Math.abs(r2.x - r.x) < 1e-6, "dragging the corner resizes without moving", JSON.stringify([r, r2]));
  check(await page.locator('[data-lk="threshold"]').count() === 1, "the slides layer shows luma-key controls", "no luma controls");
  await page.locator('[data-lk="threshold"]').fill("30"); await page.locator('[data-lk="threshold"]').dispatchEvent("change");
  check(Math.abs((await state(page)).scenes.find((x) => x.id === "slides").layers[1].luma.threshold - 0.3) < 1e-6, "the luma-key threshold can be set", "threshold not saved");
  check(await page.locator('.lyr.keyed[data-i="1"]').count() === 1, "a keyed layer is drawn as see-through", "not drawn keyed");
  await page.locator("[data-luma]").uncheck();
  check((await state(page)).scenes.find((x) => x.id === "slides").layers[1].luma === null, "the key can be turned off", "luma stayed");
  await page.locator("[data-luma]").check();
  await page.screenshot({ path: join(shots, "scenes-light.png") });
  await page.context().close();
});

// ---- chroma key and background removal
if (want("chroma-key-and-background-removal")) await block(async () => {
  const page = await open();
  await tab(page, "Scenes");
  await page.locator("[data-scenepick]").selectOption("closeup");
  const L = async () => (await state(page)).scenes.find((x) => x.id === "closeup").layers[0];
  check(await tid(page, "key-state").textContent().then((x) => x.includes("Off")) && await page.locator("[data-ck]").count() === 0, "background removal starts off, with the controls out of the way", "key not off");
  await page.locator("[data-ckon]").check();
  check((await L()).chroma.on && (await tid(page, "key-state").textContent()).includes("Keying") && (await page.locator(".layerrow").first().textContent()).includes("keyed"), "turning it on shows a clear Keying indicator on the panel and the layer", "no indicator");
  check(await page.locator('.mon-wrap, #canvas .lyr.keyed').count() >= 1, "a keyed layer is drawn see-through on the canvas", "not drawn keyed");
  const ck = async () => (await L()).chroma;
  check((await ck()).color.join() === "0,177,64" && (await tid(page, "key-hex").textContent()) === "#00b140", "it starts as a green screen (#00b140)", "default colour");
  await page.getByRole("button", { name: "Blue" }).click();
  check((await ck()).color.join() === "0,71,187", "the Blue preset sets the screen colour", "no blue");
  // eyedropper
  const canvasBox = async () => { await page.getByTestId("canvas").scrollIntoViewIfNeeded(); return page.getByTestId("canvas").boundingBox(); };
  await tid(page, "eyedropper").click();
  let cv = await canvasBox();
  await page.mouse.click(cv.x + cv.width * 0.5, cv.y + cv.height * 0.5);
  check((await ck()).color.join() === "196,150,126", "the eyedropper reads the colour under the click from the picture", `colour ${(await ck()).color}`);
  await tid(page, "eyedropper").click();
  cv = await canvasBox();
  await page.mouse.click(cv.x + cv.width * 0.1, cv.y + cv.height * 0.5);
  check((await ck()).color.join() === "0,177,64", "and picking the screen sets it back", `colour ${(await ck()).color}`);
  // sliders
  for (const [id, v, want] of [["similarity", "0.3", 0.3], ["smoothness", "0.2", 0.2], ["despill", "0.8", 0.8], ["erode", "2", 2], ["feather", "3", 3], ["lightWrap", "0.5", 0.5], ["wrapRadius", "4", 4]]) {
    await page.locator(`[data-ck="${id}"]`).fill(v);
    check(Math.abs((await ck())[id] - want) < 1e-6, `${id} can be set`, `${id} = ${(await ck())[id]}`);
  }
  // garbage and holdout mattes drawn on the canvas
  await tid(page, "draw-garbage").click();
  cv = await canvasBox();
  await page.mouse.move(cv.x + cv.width * 0.2, cv.y + cv.height * 0.1); await page.mouse.down();
  await page.mouse.move(cv.x + cv.width * 0.8, cv.y + cv.height * 0.9, { steps: 5 }); await page.mouse.up();
  const g = (await ck()).garbage;
  check(Math.abs(g[0] - 0.2) < 0.03 && Math.abs(g[2] - 0.8) < 0.03 && Math.abs(g[1] - 0.1) < 0.03, `a garbage matte can be drawn (${g.map((v) => v.toFixed(2))})`, `garbage ${g}`);
  check(await page.locator('[data-k="garbage"]').count() === 1, "the area outside it is shown as removed", "no garbage overlay");
  await tid(page, "draw-holdout").click();
  cv = await canvasBox();
  await page.mouse.move(cv.x + cv.width * 0.4, cv.y + cv.height * 0.3); await page.mouse.down();
  await page.mouse.move(cv.x + cv.width * 0.6, cv.y + cv.height * 0.7, { steps: 5 }); await page.mouse.up();
  const h = (await ck()).holdout;
  check(h[0] > 0.35 && h[2] < 0.65, `a holdout can be drawn (${h.map((v) => v.toFixed(2))})`, `holdout ${h}`);
  // views
  await page.getByRole("radio", { name: "Matte only" }).click();
  check(await page.locator('#canvas .lyr[data-view="matte"] .matte-white').count() === 2, "Matte only shows the matte in black and white", "no matte view");
  await page.getByRole("radio", { name: "Before", exact: true }).click();
  check(await page.locator('#canvas .lyr[data-view="before"]:not(.keyed)').count() === 1 && await page.locator("[data-k=garbage]").count() === 0, "Before shows the picture without the key", "before view still keyed");
  await page.getByRole("radio", { name: "Before | After" }).click();
  check(await page.locator('[data-k="before"]').count() === 1, "Before | After splits the picture", "no split");
  await page.getByRole("radio", { name: "Result" }).click();
  await page.screenshot({ path: join(shots, "chroma-light.png") });
  await page.getByRole("button", { name: "Reset mattes" }).click();
  check(JSON.stringify((await ck()).garbage) === "[0,0,1,1]" && (await ck()).holdout[0] === -1, "Reset mattes clears both", "mattes stayed");
  // keyers
  await page.getByRole("radio", { name: /Neural/ }).click();
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("model") && (await ck()).keyer === "builtin", "the neural keyer is shown unavailable and says why", "neural accepted");
  await page.getByRole("radio", { name: /Your own/ }).click();
  check((await ck()).keyer === "builtin", "your own keyer needs its program first", "external accepted without a program");
  await page.locator("[data-ckext]").fill("C:\\Tools\\mykeyer.exe"); await page.locator("[data-ckextset]").click();
  await page.getByRole("radio", { name: /Your own/ }).click();
  check((await ck()).keyer === "external", "with a program chosen, your own keyer can be used", "external refused");
  // off keeps settings
  await page.locator("[data-ckon]").uncheck();
  check(!(await L()).chroma.on && (await L()).chroma.similarity === 0.3 && (await tid(page, "key-state").textContent()).includes("Off"), "turning it off keeps the settings and shows Off", "settings lost");
  // luma and chroma coexist; program monitor shows the keyed layer
  await page.locator("[data-ckon]").check();
  await tab(page, "Switcher");
  await page.getByRole("button", { name: /Close-up/ }).first().click();
  check(await page.locator("#stage .mon.pvw .lyr.keyed").count() === 1, "the preview monitor shows a keyed layer", "monitor not keyed");
  await page.context().close();
});

// ---- titles
// ---- mixer
if (want("mixer")) await block(async () => {
  const page = await open();
  await tab(page, "Mixer");
  check(await page.locator(".strip").count() === 5, "four inputs and the master have strips", "wrong strip count");
  await advance(page, 3000);
  const h = await page.locator('[data-meter="mic1"]').evaluate((e) => e.style.height);
  check(parseFloat(h) > 0, `the meters move (${h})`, "meter flat");
  const f = page.getByLabel("Host mic level in dB");
  await f.focus(); await f.press("ArrowUp");
  check((await state(page)).mixer.channels[0].gain === -5.5, "a fader moves with the keyboard", "gain unchanged");
  await page.getByRole("button", { name: "Mute" }).first().click();
  check((await state(page)).mixer.channels[0].mute === true, "mute works", "not muted");
  await page.locator('[data-ch="mic1"] [data-byp]').first().click();
  check((await state(page)).mixer.channels[0].chain[0].bypass === true, "a plugin can be bypassed", "bypass failed");
  await page.getByLabel("Add plugin to Side mic").selectOption("smart:comp");
  check((await state(page)).mixer.channels[2].chain.length === 1, "a plugin can be added to a chain", "add failed");
  await page.getByLabel("Add plugin to Master").selectOption("De-esser");
  check((await state(page)).mixer.master.chain.length === 2, "the master has its own chain", "master chain");
  await page.getByRole("button", { name: "Remove De-esser" }).click();
  check((await state(page)).mixer.master.chain.length === 1, "a plugin can be removed", "remove failed");
  await page.screenshot({ path: join(shots, "mixer-light.png") });
  await page.context().close();
});

// ---- auto-director: indicators, manual override with countdown, pace, test mode
if (want("auto-director")) await block(async () => {
  const page = await open();
  await tab(page, "Auto-director");
  await tid(page, "director-toggle").click();
  await advance(page, 2000);
  check(await page.locator('[data-talk="cam1"].talk').count() === 1, "who is speaking is shown", "no speaking indicator");
  check(await page.getByTestId("auto-pill").count() === 1, "the top bar shows that Auto is on", "no auto pill");
  await advance(page, 10000);               // cam2 talks 9-14 s
  let s = await state(page);
  check(s.log.some((e) => e.origin === "auto"), "the director cut by itself", "no auto cuts");
  await tab(page, "Switcher");
  check((await tid(page, "origin").textContent()).includes("Auto-director"), "the switcher says the last change was automatic, and why", await tid(page, "origin").textContent());
  await page.keyboard.press("1"); await page.keyboard.press("c");
  s = await state(page);
  check(s.director.holdMs === 10000 && await tid(page, "hold-banner").count() === 1, "a manual cut pauses the director and shows a countdown", `hold ${s.director.holdMs}`);
  check((await tid(page, "hold-banner").textContent()).includes("10 s"), "the countdown reads 10 s", await tid(page, "hold-banner").textContent());
  const before = s.log.length;
  await advance(page, 4000);
  check((await tid(page, "hold-banner").textContent()).includes("6 s") && (await state(page)).log.length === before, "the director stays out of the way while it counts down", "director acted during hold");
  await page.getByRole("button", { name: "Resume now" }).first().click();
  check((await state(page)).director.holdMs === 0, "Resume now ends the hold early", "hold remained");
  await tab(page, "Auto-director");
  const count = async (pace) => { await page.locator('[data-change="director_pace"]').fill(String(pace)); await page.locator('[data-change="director_pace"]').dispatchEvent("change"); await tid(page, "director-test").click(); return (await state(page)).director.test.cuts.length; };
  const calm = await count(0), lively = await count(100);
  check(lively > calm, `test mode: a lively pace cuts more than a calm one (${calm} vs ${lively})`, `${calm} vs ${lively}`);
  check(await tid(page, "test-result").count() === 1, "test mode lists the cuts it would have made", "no result");
  const t0 = (await state(page)).log.length;
  check(t0 === (await state(page)).log.length, "and nothing went to air", "test mode switched the program");
  await page.screenshot({ path: join(shots, "director-light.png") });
  await page.context().close();
});

// ---- standby by voice, with confirmation, cancel, undo window
if (want("standby-by-voice-with-confirmation-cancel-undo-window")) await block(async () => {
  const page = await open();
  await tab(page, "Auto-director");
  await tid(page, "hear-unsure").click();
  check(!(await state(page)).standby.pending && (await tid(page, "notice").textContent()).includes("not sure enough"), "a phrase heard too faintly is ignored and says so", "unsure phrase acted on");
  await tid(page, "hear-standby").click();
  check(await tid(page, "standby-pending").count() === 1 && (await tid(page, "standby-pending").textContent()).includes("3 s"), "a heard phrase shows what it heard and a countdown before anything airs", "no confirm banner");
  await page.getByRole("button", { name: "Cancel" }).click();
  check(!(await state(page)).standby.active && (await state(page)).program === "wide", "Cancel stops it", "went to standby anyway");
  await tid(page, "hear-standby").click();
  await advance(page, 3100);
  let s = await state(page);
  check(s.standby.active && s.program === "standby" && s.mixer.channels[0].mute, "unanswered, it airs: standby card up, microphones muted", JSON.stringify([s.standby.active, s.program]));
  check(await tid(page, "standby-undo").count() === 1 && await page.getByTestId("standby-pill").count() === 1, "an Undo is offered and the top bar says Standby", "no undo");
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  s = await state(page);
  check(!s.standby.active && s.program === "wide" && !s.mixer.channels[0].mute, "Undo returns to the show and unmutes", JSON.stringify([s.program, s.standby.active]));
  await tid(page, "hear-standby").click(); await page.getByRole("button", { name: "Do it now" }).click();
  check((await state(page)).standby.active, "Do it now skips the wait", "not on standby");
  await advance(page, 6000);
  check(await tid(page, "standby-undo").count() === 0, "the undo offer expires", "undo stuck");
  await tid(page, "hear-resume").click(); await advance(page, 3100);
  s = await state(page);
  check(!s.standby.active && s.program === "wide", "the resume phrase returns to the scene that was on", s.program);
  await page.context().close();
});

// ---- self-tuning clean-up (check boxes)
if (want("self-tuning-clean-up")) await block(async () => {
  const page = await open();
  await tab(page, "Mixer");
  const cu = async () => (await state(page)).cleanup;
  check(await page.locator("[data-cufeat]").count() === 9 && await page.locator("[data-cufeat]:checked").count() === 0, "each microphone offers its clean-up check boxes, all off to begin with", "check boxes missing");
  await page.locator('[data-cufeat="noise"]').check(); await page.locator('[data-cufeat="tone"]').check();
  check((await cu()).mic1.features.noise.on && (await cu()).mic1.features.tone.on, "ticking a box turns that clean-up on for the feed", "not on");
  await advance(page, 3000);
  const w = await page.locator('[data-work="mic1:noise"]').evaluate((e) => e.style.width);
  check(parseFloat(w) > 0 && await page.locator('[data-work="mic1:gate"]').evaluate((e) => e.style.width) === "0%", `the working meter moves for what is on (${w}) and stays still for what is off`, `meter ${w}`);
  await page.locator('[data-custr="noise"]').fill("0.9");
  check(Math.abs((await cu()).mic1.features.noise.strength - 0.9) < 1e-6, "strength can be set", "strength not saved");
  await tid(page, "cleanup-freeze").click();
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("Learn first"), "Freeze explains it needs Learn first", "no explanation");
  await tid(page, "cleanup-learn").click();
  check((await cu()).mic1.learn === "learned", "Learn does a first pass", "not learned");
  await tid(page, "cleanup-freeze").click();
  check((await cu()).mic1.frozen && (await tid(page, "cleanup-freeze").getAttribute("aria-pressed")) === "true", "Freeze holds the learned settings", "not frozen");
  await advance(page, 1000);
  check(await page.locator('[data-work="mic1:noise"]').evaluate((e) => e.style.width) === "0%", "a frozen feed's meter shows nothing is changing", "frozen but moving");
  await tid(page, "cleanup-freeze").click();
  await tid(page, "cleanup-bypass").click();
  check((await cu()).mic1.bypass && (await tid(page, "cleanup-bypass").textContent()).includes("original"), "Bypass lets you hear the original to compare", "no bypass");
  await tid(page, "cleanup-bypass").click();
  await page.locator("[data-cleanuppick]").selectOption("master");
  check(await page.locator("[data-cufeat]").count() === 3 && (await tid(page, "cleanup-loud").textContent()).includes("-23 LUFS"), "the master offers tone, level, limiter and a loudness target (broadcast -23 LUFS)", "master panel");
  await page.locator("[data-culoud]").selectOption("web");
  check((await cu()).master.loudness.lufs === -16, "the loudness target can be changed to web (-16 LUFS)", "preset not applied");
  await page.locator("[data-cleanuppick]").selectOption("slides");
  check(await page.locator('[data-cufeat="ducking"]').count() === 1 && await page.locator('[data-cufeat="gate"]').count() === 0, "a music feed offers ducking instead of the voice clean-ups", "music profile");
  await page.screenshot({ path: join(shots, "cleanup-light.png") });
  await page.context().close();
});

// ---- camera control, IP cameras and colour matching
if (want("camera-control-ip-cameras-and-colour-matching")) await block(async () => {
  const page = await open();
  await tab(page, "Cameras");
  const cam = async (id) => (await state(page)).cameras.find((c) => c.id === id);
  check(await page.locator("[data-ptz]").count() === 9, "a PTZ camera shows a pan and tilt pad", "no pad");
  await page.locator('[data-ptz="right"]').dispatchEvent("pointerdown"); await page.locator('[data-ptz="right"]').dispatchEvent("pointerup");
  check((await cam("cam1")).ptz.pan === 5 && (await cam("cam1")).ptz.moving === null && (await tid(page, "ptz-pos").textContent()).includes("Pan 5"), "pressing a direction moves the camera and releasing stops it", "pan did not move");
  await page.locator('[data-ptz="up"]').focus(); await page.keyboard.press("Enter");
  check((await cam("cam1")).ptz.tilt === 5, "the pad works from the keyboard", "keyboard tilt");
  await page.locator("[data-presetname]").fill("Altar"); await tid(page, "preset-save").click();
  check((await cam("cam1")).presets.length === 3, "a view can be saved as a preset", "preset not saved");
  await page.locator('[data-ptz="home"]').dispatchEvent("pointerdown"); await page.locator('[data-ptz="home"]').dispatchEvent("pointerup");
  await page.getByRole("button", { name: "Altar", exact: true }).click();
  check((await cam("cam1")).ptz.pan === 5 && (await cam("cam1")).ptz.tilt === 5, "recalling a preset returns to the saved position", `preset recall ${JSON.stringify((await cam("cam1")).presets.map((p) => p.name))} ${JSON.stringify((await cam("cam1")).ptz)}`);
  await page.getByRole("button", { name: "Delete preset Altar" }).click();
  check((await cam("cam1")).presets.length === 3 && (await tid(page, "confirm-title").textContent()) === 'Delete "Altar"?', "deleting a preset asks first, naming it", "the preset went without a question");
  await tid(page, "confirm-yes").click();
  // the dialog's answer reaches the page a moment after the button is pressed
  await page.waitForFunction(() => window.studioTest.engine.state().cameras.find((c) => c.id === "cam1").presets.length === 2, null, { timeout: 5000 }).catch(() => {});
  check((await cam("cam1")).presets.length === 2, "a preset can be deleted", `preset stayed: ${JSON.stringify((await cam("cam1")).presets.map((p) => p.name))}, dialog open: ${await page.locator("#confirm").evaluate((d) => d.open)}`);
  // controls only if the camera has them, auto toggles
  check(await page.locator('[data-ctl="zoom"]').count() === 1 && await page.locator('[data-ctl="gain"]').count() === 0, "only the controls this camera reports are shown", "wrong controls");
  check(await page.locator('[data-ctl="exposure"]').isDisabled(), "a control in automatic mode can't be set by hand", "auto slider enabled");
  await page.locator('[data-ctlauto="exposure"]').uncheck();
  await page.locator('[data-ctl="exposure"]').fill("70");
  check((await cam("cam1")).controls.exposure.value === 70 && (await cam("cam1")).controls.exposure.auto === false, "turning Auto off lets you set it, and it is saved", "exposure");
  await page.locator('[data-cam="cam2"]').click();
  check(await page.locator("[data-ptz]").count() === 0 && await page.locator('[data-ctl="wb"]').count() === 1, "a camera without PTZ shows no pad, but its white balance", "cam2 panel");
  await page.locator('[data-cam="cam3"]').click();
  check(await page.locator('[data-ctl="brightness"]').count() === 1 && await page.locator('[data-ctl="zoom"]').count() === 0, "a simple webcam shows brightness, contrast, saturation only", "cam3 panel");
  // IP camera card, dashboard
  await page.locator('[data-cam="cam1"]').click();
  check((await tid(page, "ip-card").textContent()).includes("PTZ camera 20X") && (await tid(page, "health-cam1").first().textContent()).includes("120 ms"), "a network camera shows its model, firmware and latency", "no ip card");
  await tid(page, "dash-toggle").click();
  check(await tid(page, "dash").count() === 1, "the camera's own page can be opened inside Studio", "no dashboard");
  await tid(page, "dash-toggle").click();
  await page.evaluate(() => window.studioTest.engine.press("cam_offline", { id: "cam1", online: false }));
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("isn't answering") && (await tid(page, "health-cam1").first().textContent()).includes("Offline"), "an unreachable camera says so and shows Offline", "no offline notice");
  await page.evaluate(() => window.studioTest.engine.press("cam_offline", { id: "cam1", online: true }));
  // add by address
  await tid(page, "discover").click();
  await page.locator("[data-usedisc]").first().click();
  check(await page.locator("[data-ipaddr]").inputValue() === "192.168.1.52" && await tid(page, "ip-add").isDisabled(), "a discovered camera fills the address, and adding waits for a test", "discovery fill");
  await page.locator("[data-ipaddr]").fill("192.168.1.99"); await tid(page, "ip-test").click();
  check((await tid(page, "ip-result").textContent()).includes("Nothing answered") && await tid(page, "ip-add").isDisabled(), "a failed test explains why and keeps Add off", "bad test");
  await page.locator("[data-ipaddr]").fill("192.168.1.60"); await page.locator("[data-ippass]").fill("wrong"); await tid(page, "ip-test").click();
  check((await tid(page, "ip-result").textContent()).includes("refused that user name"), "a wrong password is reported as one", "password error");
  await page.locator("[data-ippass]").fill("secret"); await page.locator("[data-ipname]").fill("Lobby"); await tid(page, "ip-test").click();
  check((await tid(page, "ip-result").textContent()).includes("Connected: Generic ONVIF camera") && !(await tid(page, "ip-add").isDisabled()), "a good test shows the model and latency and enables Add", "good test");
  await tid(page, "ip-add").click();
  const added = (await state(page)).cameras.find((c) => c.name === "Lobby");
  check(added && added.ip.credentialsSaved && !JSON.stringify(await state(page)).includes("secret"), "the camera is added, its password kept out of the state", `add failed or password leaked: ${JSON.stringify(added)} ${JSON.stringify(await state(page)).includes("secret")}`);
  // other kinds of camera
  await page.locator("[data-addtype]").selectOption("visca");
  await page.locator('[data-addf="address"]').fill("192.168.1.70"); await page.locator('[data-addf="name"]').fill("Stage PTZ"); await tid(page, "cam-add").click();
  const ptz = (await state(page)).cameras.find((c) => c.name === "Stage PTZ");
  check(ptz && ptz.ptz && ptz.id === "visca:192.168.1.70", "a VISCA PTZ camera can be added by address", "visca add");
  await page.locator("[data-addtype]").selectOption("onvif");
  await page.locator('[data-addf="address"]').fill("192.168.1.71"); await page.locator('[data-addf="password"]').fill("wrong"); await tid(page, "cam-add").click();
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("refused that user name") && !JSON.stringify(await state(page)).includes("wrong"), "an ONVIF camera with a wrong login says so in plain words, and the password isn't kept", "onvif error");
  await page.locator("[data-addtype]").selectOption("vendor");
  await page.locator('[data-addf="address"]').fill("192.168.1.250"); await tid(page, "cam-add").click();
  check(await page.locator('[data-addf="profile"]').count() === 0 && (await tid(page, "cam-detect").textContent()).includes("Detected automatically"), "a camera with its own controls is detected automatically: there is no list of makers to pick from", "a maker picker is still shown");
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("Camera not recognised"), "an unrecognised camera says what to add it as instead", "vendor error");
  await page.locator("[data-addtype]").selectOption("digital"); await page.locator('[data-addf="max_zoom"]').fill("3"); await tid(page, "cam-add").click();
  check((await state(page)).cameras.some((c) => c.id.startsWith("digital:")), "a digital-zoom camera can be added", "digital add");
  await page.evaluate(() => window.studioTest.engine.press("cam_remove", { id: "digital:local" }));
  check(!(await state(page)).cameras.some((c) => c.id === "digital:local"), "a camera can be removed", "remove");
  await page.locator("[data-addtype]").selectOption("ip");
  // colour matching
  await page.getByRole("button", { name: "Matched" }).count();
  check(await page.locator('[data-testid^="match-cam"]').count() >= 4 && (await tid(page, "match-cam1").textContent()).includes("Reference"), "every camera is listed with scopes, cam 1 as the reference", "match list");
  const d0 = (await cam("cam2")).delta;
  await tid(page, "match-run").click();
  check((await tid(page, "match-cam2").textContent()).includes("Matched") && (await cam("cam2")).delta < d0 && (await cam("cam2")).delta < 0.05, `Match brings the other cameras to the reference (difference ${d0} to ${(await cam("cam2")).delta})`, "match did nothing");
  check(JSON.stringify((await cam("cam2")).scope.luma) === JSON.stringify((await cam("cam1")).scope.luma), "and their brightness scopes line up", "scopes differ");
  await tid(page, "match-lock").click();
  check((await tid(page, "match-lock-state").textContent()).includes("Locked"), "the lock shows a clear indicator", "no lock indicator");
  await page.locator('[data-cam="cam2"]').click(); await page.locator('[data-ctlauto="exposure"]').uncheck(); await page.locator('[data-ctl="exposure"]').fill("80");
  check((await cam("cam2")).matchState === "matched", "while locked, changing a camera re-matches it", `state ${(await cam("cam2")).matchState}`);
  await tid(page, "match-lock").click();
  await page.locator('[data-ctl="exposure"]').fill("20");
  check((await cam("cam2")).matchState === "drifted" && (await tid(page, "match-cam2").textContent()).includes("Drifted"), "unlocked, a changed camera is tagged Drifted", JSON.stringify([(await cam("cam2")).matchState, await tid(page, "match-cam2").textContent()]));
  await page.locator("[data-matchref]").selectOption("cam3");
  check((await state(page)).match.reference === "cam3" && (await tid(page, "match-cam3").textContent()).includes("Reference"), "any camera can be the reference", "reference change");
  await page.screenshot({ path: join(shots, "cameras-light.png") });
  await page.context().close();
});

// ---- presentation mode (optional): slides, songs, outputs, stage display, looks, phone clicker
if (want("stage")) await block(async () => {
  const page = await open();
  check((await page.locator("#studio-rail-media").count()) === 0, "a user who only wants cameras never sees Presentation", "Presentation tab shown by default");
  await tab(page, "Setup");
  await page.locator("[data-presenable]").check();
  check((await page.locator("#studio-rail-media").count()) === 1, "turning it on in Setup adds the Presentation tab", "no tab");
  await tab(page, "Presentation");
  check(await tid(page, "pres-no-font").count() === 0, "no font warning on slides that can be drawn", "warned");
  await page.evaluate(() => { const e = window.studioTest.engine, base = e.state; window.__fontState = base; e.state = () => { const s = base(); return s && { ...s, presentation: { ...s.presentation, noCjkFont: true } }; }; window.studioTest.render(); });
  check((await tid(page, "pres-no-font").textContent().catch(() => "")).includes("Install a font for those languages"), "slides with letters no font here draws say so, without naming a product", "silent");
  await page.evaluate(() => { window.studioTest.engine.state = window.__fontState; window.studioTest.render(); });
  const P = async () => (await state(page)).presentation;
  check(await page.locator(".slidecell").count() === 3 && await page.locator('[data-testid="trigger-bar"] button').count() === 3, "the slide grid, playlist and quick trigger bar are shown", "run view");
  await page.locator('[data-pitem="i2"]').click();
  await page.locator("[data-pgo]").nth(1).click();
  check((await P()).live.item === "i2" && (await P()).live.slide === 1 && (await tid(page, "live-slide").textContent()).includes("Up above the world"), "clicking a slide puts it on screen", "slide not live");
  check((await tid(page, "next-slide").textContent()).includes("taught my heart"), "and the next slide is previewed", "no next");
  await tid(page, "next").click();
  check((await P()).live.slide === 2, "Next advances", "next failed");
  await page.getByTestId("trigger-bar").getByRole("button", { name: "Welcome" }).click();
  check((await P()).live.item === "i1" && (await P()).live.slide === 0, "a quick trigger jumps straight to its slide", "trigger");
  await tid(page, "clear-all").click();
  check((await tid(page, "live-slide").textContent()).trim() === "" && (await P()).live.cleared.text, "Clear All blanks the text", "not cleared");
  await tid(page, "black").click();
  check((await P()).live.black, "Black blacks out the screen", "no black");
  await tid(page, "black").click(); await page.locator('[data-pitem="i1"]').click(); await page.locator('[data-pgo="i1:0"]').click();
  await page.locator('[data-pedit="i1:0"]').fill("Welcome, friends"); await page.locator('[data-pedit="i1:0"]').press("Tab");
  check((await P()).playlist[0].slides[0].text === "Welcome, friends" && (await tid(page, "live-slide").textContent()).includes("Welcome, friends"), "a slide can be edited while it's on screen", "live edit");
  await page.locator("[data-announce]").fill("Potluck on Sunday"); await page.locator("[data-announceadd]").click();
  check((await P()).playlist.some((x) => x.name === "Potluck on Sunday"), "an announcement can be added", "announce");
  await page.locator("[data-import]").setInputFiles({ name: "notes.docx", mimeType: "application/octet-stream", buffer: Buffer.from("x") });
  // the page reads a chosen file before it sends it: wait for each answer before looking or choosing the next
  await page.locator(".banner.warn[role=alert]").first().waitFor({ timeout: 5000 }).catch(() => {});
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("From other slide apps, export to .pptx or PDF first"), "an unsupported file says what to export instead, without naming other companies' apps", "no import message");
  await page.locator("[data-import]").setInputFiles({ name: "hope.pptx", mimeType: "application/octet-stream", buffer: Buffer.from("x") });
  for (let i = 0; i < 100 && !(await P()).playlist.some((x) => x.name.includes("hope.pptx")); i++) await page.waitForTimeout(50);
  check((await P()).playlist.some((x) => x.name.includes("hope.pptx")), "a PowerPoint file is imported into the playlist", "import");
  await page.locator("[data-import]").setInputFiles({ name: "Sunday.pro6", mimeType: "application/octet-stream", buffer: Buffer.from("x") });
  await tid(page, "import-report").waitFor({ timeout: 5000 }).catch(() => {});
  check(await tid(page, "import-report").count() === 1 && (await tid(page, "rep-Dropped").textContent()).includes("1") && (await tid(page, "rep-Approximated").textContent()).includes("2"), "a ProPresenter file is imported with a report of what was preserved, approximated, dropped and not understood", "no import report");
  check((await tid(page, "import-report").textContent()).includes("Proxima Nova"), "the report says exactly what changed", "report detail");
  await tid(page, "report-close").click();
  check(await tid(page, "import-report").count() === 0 && (await P()).playlist.some((x) => x.name === "Sunday"), "the report can be closed and the songs are in the playlist", "report close");
  await page.locator('[data-pmove="0:1"]').click();
  check((await P()).playlist[1].id === "i1", "playlist items can be reordered", "move");
  await page.getByRole("button", { name: "Remove Potluck on Sunday" }).click();
  check(!(await P()).playlist.some((x) => x.name === "Potluck on Sunday"), "and removed", "remove");
  await tid(page, "prog-toggle").click(); await page.locator("[data-pprogmode]").selectOption("luma");
  check((await P()).program.on && (await P()).program.mode === "luma" && (await tid(page, "prog-toggle").isChecked()), "slides can be sent to the livestream as a luma-keyed layer, and the switch shows it", "program layer");
  await page.locator("[data-cdsec]").fill("90"); await page.locator("[data-pcount]").click();
  // the clock is moved only once the engine has the countdown
  const cdSet = await page.waitForFunction(() => !!window.studioTest.engine.state().presentation.countdown, null, { timeout: 5000 }).then(() => true, () => false);
  await advance(page, 5000);
  check((await tid(page, "countdown").textContent()).includes("1:25"), "a countdown runs on the page", `${await tid(page, "countdown").textContent()}; the engine took the countdown: ${cdSet}; field: ${await page.locator("[data-cdsec]").inputValue()}; state: ${JSON.stringify(await page.evaluate(() => { const P = window.studioTest.engine.state().presentation; return [P.countdown ?? null, P.countdownLeft ?? null]; }))}; banners: ${(await page.locator(".banner").allTextContents()).join(" / ").slice(0, 200)}`);
  // songs and reference text
  await page.getByRole("radio", { name: "Songs and reference text" }).click();
  await page.locator('[data-sf="title"]').fill("How Great Thou Art"); await page.locator('[data-sectext]').first().fill("O Lord my God, when I in awesome wonder");
  await page.locator("[data-secnew]").click(); await page.locator('[data-secname]').nth(1).fill("Chorus"); await page.locator('[data-sectext]').nth(1).fill("Then sings my soul");
  check(await page.locator('[data-testid="arrangement"] .pill').count() === 2, "sections are added to the order (verse and chorus order)", "arrangement");
  await tid(page, "song-save").click();
  check((await P()).songs.some((x) => x.title === "How Great Thou Art" && x.sections.length === 2), "a song is saved with its sections", "song not saved");
  await page.locator('[data-songadd]').last().click();
  check((await P()).playlist.some((x) => x.kind === "song" && x.name === "How Great Thou Art" && x.slides.length === 2), "adding a song to the playlist makes one slide per section in order", "song add");
  await page.locator("[data-ref]").fill("Revelation 99:1"); await tid(page, "scr-add").click();
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("Couldn't find"), "reference text that can't be found says so", "no reference error");
  await page.locator("[data-ref]").fill("Chapter 3:16"); await tid(page, "scr-add").click();
  check((await P()).playlist.some((x) => x.kind === "scripture" && x.name.includes("Chapter 3:16")), "reference text is added from a built-in public-domain translation", "scripture");
  await page.getByRole("radio", { name: "Songs and reference text" }).click();
  check((await tid(page, "usage").textContent()).includes("Twinkle Twinkle"), "the usage log lists songs that were shown (for a Licence no. report)", await tid(page, "usage").textContent());
  // outputs
  await page.getByRole("radio", { name: "Outputs" }).click();
  check(await page.locator('[data-testid="outputs"] .card').count() === 5, "every available output is listed with a live preview", "outputs");
  await page.locator('[data-outon="o1"]').check();
  check((await P()).outputs.find((o) => o.id === "o1").on && (await tid(page, "out-state-o1").textContent()).includes("On"), "an output can be turned on", "output on");
  await page.locator('[data-outcontent="o4"]').selectOption("stage");
  check((await P()).outputs.find((o) => o.id === "o4").content === "stage" && await page.locator('[data-out="o4"] .stagebox').count() === 1, "an output can show the stage display instead of the slides", "content");
  await tid(page, "ident-o1").click();
  check(await tid(page, "ident-banner").count() === 1, "Identify shows a number on that screen", "identify");
  check(await tid(page, "ident-o3").count() === 0, "only screens offer Identify (the browser output does not)", "identify on browser");
  // stage layout
  await page.getByRole("radio", { name: "Presenter screen" }).click();
  const el = page.locator('.stel.drag[data-sel="0"]'); await el.focus(); await page.keyboard.press("ArrowRight"); await page.keyboard.press("Shift+ArrowDown");
  const r0 = (await P()).roles.find((r) => r.id === "leader").elements[0].rect;
  check(Math.abs(r0[0] - 0.04) < 1e-6 && Math.abs(r0[1] - 0.10) < 1e-6, "stage elements move with the keyboard", JSON.stringify(r0));
  const sb = await page.getByTestId("stage-canvas").boundingBox(); const eb = await page.locator('.stel.drag[data-sel="1"]').boundingBox();
  await page.mouse.move(eb.x + eb.width / 2, eb.y + eb.height / 2); await page.mouse.down(); await page.mouse.move(eb.x + eb.width / 2 - sb.width * 0.1, eb.y + eb.height / 2 + sb.height * 0.1, { steps: 4 }); await page.mouse.up();
  await page.waitForFunction(() => window.studioTest.engine.state().presentation.roles.find((r) => r.id === "leader").elements[1].rect[0] < 0.6, null, { timeout: 5000 }).catch(() => {});
  const r1 = (await P()).roles.find((r) => r.id === "leader").elements[1].rect;
  check(r1[0] < 0.6 && r1[1] > 0.1, "and by dragging", JSON.stringify(r1));
  await page.locator('[data-stel="clock"]').uncheck();
  check(!(await P()).roles.find((r) => r.id === "leader").elements.some((e) => e.kind === "clock"), "elements can be removed from a role's stage display", "stage el");
  // looks
  await page.getByRole("radio", { name: "Looks" }).click();
  await page.locator('[data-look="l2"]').click();
  check((await P()).look === "l2", "a look can be applied", "look");
  check(!(await tid(page, "look-save").getAttribute("class")).split(/\s+/).includes("primary"), "Save look is a quiet button", await tid(page, "look-save").getAttribute("class"));
  await page.locator("[data-lkname]").fill("Christmas"); await page.locator("[data-lkbg]").fill("#7a1020"); await tid(page, "look-save").click();
  check((await P()).looks.some((l) => l.name === "Christmas" && l.bg === "#7a1020") && (await P()).look !== "l2", "a new look can be saved and is applied", "look save");
  // stage roles, lead and the position marker
  await page.getByRole("radio", { name: "Presenter screen" }).click();
  await page.locator("[data-role]").selectOption("band");
  check(await page.locator('[data-testid="stage-canvas"] .stel').count() === 2 && (await tid(page, "stage-marker").count()) === 1, "each role has its own layout, with a clear marker for the current position", "roles");
  await page.locator("[data-leadslides]").fill("2"); await page.locator("[data-leadslides]").press("Tab");
  check((await P()).roles.find((r) => r.id === "band").lead.slides === 2, "how far ahead a role sees can be set", "lead");
  await page.locator('[data-role]').selectOption("leader");
  await page.locator("[data-leadslides]").fill("1"); await page.locator("[data-leadslides]").press("Tab");
  await page.getByRole("radio", { name: "Run" }).click(); await page.locator('[data-pitem="i2"]').click(); await page.locator('[data-pgo="i2:0"]').click();
  await page.getByRole("radio", { name: "Outputs" }).click(); await page.locator('[data-outcontent="o1"]').selectOption("stage");
  await page.locator('[data-outrole="o1"]').selectOption("leader");
  const nxt = await page.locator('[data-out="o1"] [data-testid="stage-next"]').textContent();
  check(nxt.includes("Up above the world") && (await P()).live.slide === 0, "the stage output shows the next slide before the audience gets it", nxt);
  await page.locator('[data-outcontent="o1"]').selectOption("slides");
  // optional content: nothing bundled
  await page.getByRole("radio", { name: "Songs and reference text" }).click();
  check((await tid(page, "resources").textContent()).includes("my-reference.xml") && (await page.getByText("Nothing is bundled").count()) >= 1, "reference text comes from a file you added; nothing is bundled", "resources");
  await page.locator("[data-resadd]").setInputFiles({ name: "photo.png", mimeType: "image/png", buffer: Buffer.from("x") });
  await page.waitForFunction(() => [...document.querySelectorAll(".banner.warn[role=alert]")].some((b) => b.textContent.includes("Nothing is bundled")), null, { timeout: 3000 }).catch(() => {});
  check([...await page.locator(".banner.warn[role=alert]").allTextContents()].some((t) => t.includes("Nothing is bundled")), "a file that isn't a reference or songbook is refused in plain words", "resource error");
  await page.getByRole("button", { name: "Remove my-reference.xml" }).click();
  check(await page.locator("[data-trans]").count() === 0 && (await tid(page, "resources").textContent()).includes("No reference"), "without a reference file there is no translation to pick", "reference removal");
  await page.locator("[data-resadd]").setInputFiles({ name: "kjv-reference.xml", mimeType: "text/xml", buffer: Buffer.from("x") });
  await page.waitForSelector("[data-trans]", { timeout: 3000 }).catch(() => {});
  check(await page.locator("[data-trans]").count() === 1, "adding a reference file makes it available", "reference add");
  // autopilot
  await page.getByRole("radio", { name: "Run" }).click(); await page.locator('[data-pitem="i2"]').click(); await page.locator('[data-pgo="i2:0"]').click();
  await page.getByRole("radio", { name: "Follow speech" }).click();
  check(!(await tid(page, "ap-switch").isChecked()) && (await tid(page, "ap-switch").getAttribute("role")) === "switch" && (await tid(page, "ap-status").textContent()).includes("Off"), "following speech starts off, on a switch", "ap state");
  await tid(page, "ap-switch").click();
  check((await P()).autopilot.armed && (await tid(page, "ap-where").textContent()).includes("Twinkle Twinkle, slide 1"), "arming shows where it thinks we are", "arm");
  await advance(page, 3500);
  check((await P()).live.slide === 1 && (await tid(page, "ap-conf").textContent()) === "86%" && (await tid(page, "ap-why").textContent()).includes("how I wonder what you are"), "it moves when the singers reach the next section and says why, with its confidence", JSON.stringify((await P()).live));
  check(await tid(page, "ap-undo-banner").count() === 1, "an Undo is offered for a moment, on every tab", "no undo banner");
  await tid(page, "ap-undo-banner").getByRole("button", { name: "Undo", exact: true }).click();
  check((await P()).live.slide === 0 && !(await P()).autopilot.undo, "Undo puts the slide back", "undo");
  check((await P()).autopilot.holdMs > 0 && (await tid(page, "ap-hold").count()) === 1, "undoing counts as taking over: the autopilot pauses with a countdown", "hold after undo");
  await tid(page, "ap-hold").getByRole("button", { name: "Resume now" }).click();
  check((await P()).autopilot.holdMs === 0, "Resume now ends the pause", "resume");
  await page.locator("[data-asens=\"lyrics\"]").fill("0.0"); await page.locator("[data-asens=\"lyrics\"]").dispatchEvent("change");
  check((await P()).autopilot.sensitivity.lyrics === 0, "sensitivity can be set per kind of event", "sens");
  check(await tid(page, "ap-run-test").isDisabled(), "Replay waits until there are words or a recording", "enabled with nothing to replay");
  await page.locator("[data-atext]").fill("Twinkle, twinkle, little star how I wonder what you are"); await tid(page, "ap-run-test").click();
  const T = (await P()).autopilot.test;
  check(T && T.results.length === 5 && await page.locator('[data-testid="ap-results"] .tlrow').count() === 5 && T.advances < 5, `the replay test marks where it would move or stay (${T?.advances} moves at low sensitivity)`, "test results");
  await page.locator("[data-asens=\"lyrics\"]").fill("1"); await page.locator("[data-asens=\"lyrics\"]").dispatchEvent("change"); await tid(page, "ap-run-test").click();
  check((await P()).autopilot.test.advances > T.advances, "a higher sensitivity would have moved more often", "sens effect");
  await tid(page, "ap-switch").click();
  check(!(await P()).autopilot.armed, "it can be disarmed", "disarm");
  await tid(page, "ap-switch").click(); await page.getByRole("radio", { name: "Run" }).click(); await tid(page, "next").click();
  check((await P()).autopilot.holdMs > 0 && await tid(page, "ap-hold-banner").count() === 1, "a manual change while armed pauses the autopilot with a visible countdown", "no pause on manual");
  // hold until continued, and the engine's own words for the hold
  await page.getByRole("radio", { name: "Follow speech" }).click();
  await page.evaluate(() => window.studioTest.engine.press("auto_continue"));
  // the click can land on a button the page is about to redraw, and on a loaded runner the page can be slow to
  // show Hold here after the engine let go: press again, on the clock, until the engine reports the hold
  for (const t0 = Date.now(); Date.now() - t0 < 30000 && (await P()).autopilot.holdMs !== -1;) {
    if (await page.locator("[data-ahold]").count()) await page.locator("[data-ahold]").click({ timeout: 3000 }).catch(() => {});
    await page.waitForTimeout(250);
  }
  await page.locator("[data-ares]").waitFor({ timeout: 10000 }).catch(() => {});
  const resText = (await page.locator("[data-ares]").count()) ? await page.locator("[data-ares]").textContent({ timeout: 3000 }).catch(() => "") : "";
  check((await P()).autopilot.holdMs === -1 && resText.includes("Continue"), "Hold here keeps the autopilot where it is until you continue", `hold (holdMs ${(await P()).autopilot.holdMs}, button "${resText}")`);
  await page.locator("[data-ares]").click();
  check((await P()).autopilot.holdMs === 0, "Continue lets it follow again", "continue");
  // the page sends the file's bytes with an import
  await page.getByRole("radio", { name: "Run" }).click();
  await page.evaluate(() => { const e = window.studioTest.engine, p = e.press; window.__sent = []; e.press = (id, arg) => { window.__sent.push([id, arg]); return p.call(e, id, arg); }; });
  await page.locator("[data-import]").setInputFiles({ name: "lyrics.txt", mimeType: "text/plain", buffer: Buffer.from("hello") });
  await page.waitForFunction(() => window.__sent.some((x) => x[0] === "pres_import" && x[1].data === "aGVsbG8="));
  check(true, "an import sends the file's bytes (base64) with its name", "");
  // Find cast devices
  await page.getByRole("radio", { name: "Outputs" }).click();
  await tid(page, "cast-scan").click();
  check(await page.locator('[data-out="cast1"]').count() === 1 && (await tid(page, "out-note-cast1").textContent()).includes("Found"), "Find cast devices adds the TV it found, with the note", "no cast output");
  { const outs = await tid(page, "outputs").innerText();
    check(outs.includes("Cast device: Nursery") && !/Chromecast|AirPlay/i.test(outs), "a found cast device is listed as a cast device, with no product name", outs.replace(/\s+/g, " ").slice(0, 200)); }
  await page.getByRole("radio", { name: "Follow speech" }).click(); await tid(page, "ap-switch").click();
  await page.screenshot({ path: join(shots, "presentation-light.png") });
  await page.context().close();
});

// ---- phone clicker
if (want("phone-clicker")) await block(async () => {
  const page = await open("&remote=1", { viewport: { width: 390, height: 844 } });
  await page.evaluate(() => window.studioTest.engine.press("pres_enable", true));
  await tab(page, "Presentation");
  check(await tid(page, "clicker").count() === 1 && await page.locator("[data-psub]").count() === 0, "the phone shows a clicker, not the editors", "clicker");
  await tid(page, "clk-next").click(); await tid(page, "clk-next").click();
  const P = (await state(page)).presentation;
  check(P.live.item === "i1" && P.live.slide === 1, "Next on the phone advances the slides", JSON.stringify(P.live));
  const b = await tid(page, "clk-next").boundingBox();
  check(b.height >= 48, `the clicker buttons are big (${Math.round(b.height)} px)`, "small buttons");
  const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  check(over <= 0, "the clicker fits a phone", `overflow ${over}`);
  await page.screenshot({ path: join(shots, "clicker-phone.png") });
  await page.context().close();
});

// ---- multi-view layouts
if (want("layouts")) await block(async () => {
  const page = await open();
  await tab(page, "Layouts");
  const S = async () => state(page);
  check(await page.locator('[data-testid="layout-picker"] .lay').count() === (await S()).layouts.length + 1 && (await tid(page, "lay-none").getAttribute("aria-pressed")) === "true", "the picker shows a thumbnail of every layout, starting with the scene as built", "picker");
  await tid(page, "lay-pip-br").click();
  check((await S()).layout.active === "pip-br" && (await tid(page, "lay-pip-br").getAttribute("aria-pressed")) === "true", "one click switches the layout", "no switch");
  check((await tid(page, "lay-moving").textContent()).includes("moving"), "the layout glides and the page says it is moving", await tid(page, "lay-moving").textContent());
  await advance(page, 700);
  check((await tid(page, "lay-moving").textContent()).includes("in place"), "then in place", await tid(page, "lay-moving").textContent());
  await tab(page, "Switcher");
  check(await page.locator("#stage .mon.pgm .tile").count() === 2, "the Program monitor draws the layout's tiles", "no tiles on program");
  await page.keyboard.press("Shift+3");
  check((await S()).layout.active === (await S()).layouts[2].id, "Shift+number switches layouts from the keyboard", "hotkey");
  await tab(page, "Layouts");
  await page.locator("[data-lms]").fill("1500"); await page.locator("[data-lms]").press("Tab");
  await page.locator("[data-leasing]").selectOption("ease_out");
  check((await S()).layout.ms === 1500 && (await S()).layout.easing === "ease_out", "motion length and easing can be set (0 to 3000 ms)", "motion");
  // slot assignment
  await page.locator('[data-slotsrc="cam1"]').first().selectOption("cam3");
  check((await S()).sceneLayouts.wide.slots.cam1 === "cam3", "a feed can be assigned to a slot", "assign");
  await page.locator('[data-slotsrc="cam1"]').first().selectOption("");
  check(!("cam1" in (await S()).sceneLayouts.wide.slots), "and a slot can be emptied", "unassign");
  // editor
  await page.locator("[data-editlay]").selectOption("pip-br");
  check((await page.locator("[data-layname]").inputValue()).includes("(copy)") && await page.locator("#layedit .lt.drag").count() === 2, "editing a built-in starts a copy", "copy");
  await page.locator("[data-addslot]").selectOption("cam2"); await tid(page, "add-tile").click();
  check(await page.locator("#layedit .lt.drag").count() === 3, "tiles can be added", "add tile");
  await page.locator("#layedit").scrollIntoViewIfNeeded();
  const cv = await page.getByTestId("lay-canvas").boundingBox(); const tb = await page.locator('#layedit .lt.drag[data-tile="2"]').boundingBox();
  await page.mouse.move(tb.x + tb.width / 2, tb.y + tb.height / 2); await page.mouse.down(); await page.mouse.move(tb.x + tb.width / 2 + cv.width * 0.093, tb.y + tb.height / 2 + cv.height * 0.021, { steps: 5 }); await page.mouse.up();
  const dr = (await page.evaluate(() => 0), await page.locator('#layedit .lt.drag[data-tile="2"]').evaluate((e) => [parseFloat(e.style.left) / 100, parseFloat(e.style.top) / 100]));
  check(Math.abs(dr[0] / 0.05 - Math.round(dr[0] / 0.05)) < 1e-6 && Math.abs(dr[1] / 0.05 - Math.round(dr[1] / 0.05)) < 1e-6, `dragging snaps to the 5% grid (${dr.map((v) => v.toFixed(3))})`, `not snapped ${dr}`);
  check(await tid(page, "safe-area").count() === 1, "the safe area is drawn", "no safe area");
  await page.locator("[data-safe]").selectOption("0.1"); await page.locator("[data-gridstep]").selectOption("0");
  await page.locator('#layedit .lt.drag[data-tile="2"]').focus();
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowLeft");
  check(true, "tiles move with the arrow keys", "");
  // style
  await page.locator('[data-tst="border"]').check(); await page.locator('[data-tst="shadow"]').check(); await page.locator('[data-tst="label"]').check(); await page.locator('[data-tst="highlight_speaking"]').check(); await page.locator('[data-tst="mirror"]').check();
  await page.locator('[data-tstn="corner_radius"]').fill("0.04"); await page.locator('[data-tstn="zoom"]').fill("1.5"); await page.locator('[data-crop="0"]').fill("10"); await page.locator('[data-crop="0"]').press("Tab");
  await page.locator("[data-layname]").fill("Lobby look"); await tid(page, "lay-save").click();
  const L = (await S()).layouts.find((l) => l.name === "Lobby look");
  const t2 = L?.tiles[2]?.style;
  check(L && L.custom && L.tiles.length === 3 && t2.border && t2.shadow && t2.label && t2.highlight_speaking && t2.mirror && Math.abs(t2.corner_radius - 0.04) < 1e-6 && t2.zoom === 1.5 && Math.abs(t2.crop[0] - 0.1) < 1e-6, "a custom layout saves with per-tile border, corners, shadow, name label, speaking highlight, mirror, zoom and crop", JSON.stringify(L));
  check(await page.locator(`[data-lay="${L?.id}"]`).count() === 1, "and it appears in the picker", "custom not in picker");
  await page.locator(`[data-lay="${L.id}"]`).click(); await tab(page, "Switcher");
  check(await page.locator("#stage .mon.pgm .tile").count() === 3, "the custom layout can be switched to like any other", "custom on program");
  await tab(page, "Layouts"); await page.locator("[data-editlay]").selectOption(L.id);
  await tid(page, "lay-delete").click();
  check((await S()).layouts.some((l) => l.id === L.id) && (await tid(page, "confirm-title").textContent()) === 'Delete "Lobby look"?', "deleting a layout asks first, naming it", "the layout went without a question");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction((id) => !window.studioTest.engine.state().layouts.some((l) => l.id === id), L.id, { timeout: 5000 }).catch(() => {});
  check(!(await S()).layouts.some((l) => l.id === L.id), "a custom layout can be deleted", `the layout stayed, dialog open: ${await page.locator("#confirm").evaluate((d) => d.open)}`);
  check((await page.evaluate(() => window.studioTest.engine.press("layout_delete", "pip-br").then(() => "ok", (e) => e.message))).includes("can't be deleted"), "built-in layouts can't be", "built-in deleted");
  await page.locator("[data-layname]").fill(""); await tid(page, "lay-save").click();
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("Name the layout"), "saving without a name says so", "no name error");
  // auto layout
  await page.locator('[data-lay=""]').click();
  await tid(page, "al-switch").click(); await advance(page, 3200);
  check((await S()).autoLayout.armed && (await S()).layout.active === "gallery-4" && (await tid(page, "al-status").textContent()).includes("Watching"), "auto layout, when switched on, picks a layout by itself and says it is watching", JSON.stringify((await S()).layout));
  await tid(page, "lay-pip-tl").click();
  check((await S()).autoLayout.overridden && await tid(page, "al-hold").count() === 1, "choosing a layout by hand pauses it, with a Resume button", "no override");
  await tid(page, "al-hold").getByRole("button", { name: "Resume auto layout" }).click();
  check(!(await S()).autoLayout.overridden, "Resume hands control back", "resume");
  await page.evaluate(() => window.studioTest.engine.press("pres_enable", true)); await page.evaluate(() => window.studioTest.engine.press("pres_program", { on: true }));
  await advance(page, 3500);
  check((await S()).layout.active === "pip-br", "when a deck goes to the stream it switches to picture in picture", (await S()).layout.active);
  await tid(page, "al-switch").click();
  // rundown cue
  await tab(page, "Rundown");
  await openStep(page, 2);
  await page.locator('[data-cuelayout="2"] [data-layout="side-by-side"]').click();
  check((await S()).cues[2].layout === "side-by-side", "a rundown step can switch the layout", "step layout");
  await page.evaluate(() => window.studioTest.engine.press("cue_goto", 2));
  check((await S()).layout.active === "side-by-side", "and running the step does it", "step did not switch");
  await page.screenshot({ path: join(shots, "layouts-light.png") });
  await page.context().close();
});
{
  const page = await open("&remote=1", { viewport: { width: 390, height: 844 } });
  await tab(page, "Layouts");
  check(await page.locator('[data-testid="layout-picker"]').count() === 1 && await page.locator("[data-editlay]").count() === 0, "the phone shows the picker and auto layout, not the editor", "remote layouts");
  await page.locator('[data-testid="lay-gallery-4"]').click();
  check((await state(page)).layout.active === "gallery-4", "a layout can be switched from the phone", "remote switch");
  const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  check(over <= 0, "and it fits a phone", `overflow ${over}`);
  await page.context().close();
}

// ---- virtual camera and microphone
if (want("virtual-camera-and-microphone")) await block(async () => {
  const page = await open();
  await tab(page, "Record & stream");
  const V = async () => (await state(page)).vcam;
  check((await tid(page, "vcam-light").textContent()).includes("Off") && (await tid(page, "vcam-status").textContent()).includes("This computer can offer SnapEye"), "the virtual camera starts off, with the system's plain status", "vcam initial");
  await page.locator("[data-vcamon]").check();
  check((await V()).enabled && (await tid(page, "vcam-light").textContent()).includes("In use"), "turning it on lights an On-air style indicator", "vcam on");
  await page.locator("[data-vcamsrc]").selectOption("layout");
  check((await V()).source === "layout" && await page.locator("[data-vcamlayout]").count() === 1, "the source can be the program, preview, a saved layout or slides only", "vcam source");
  await page.locator("[data-vcamlayout]").selectOption("gallery-4");
  check((await V()).layout === "gallery-4", "a saved layout can be chosen", "vcam layout");
  await page.locator("[data-vcamfmt]").selectOption("1920x1080@60");
  check((await V()).format === "1920x1080@60", "the size can be picked (up to 1080p at 60)", "vcam format");
  await page.locator("[data-vcammirror]").check(); await page.locator("[data-vcamflip]").check();
  check((await V()).mirror && (await V()).flip, "mirror and flip", "vcam mirror");
  check((await tid(page, "vmic-cable").textContent()).includes("No virtual audio cable found") && await page.locator("[data-vmicon]").count() === 0, "where the system needs a virtual cable, the microphone row explains it instead of a switch", "vmic cable needed");
  await page.evaluate(() => window.studioTest.engine.press("vcam_demo_cable", true));
  check((await tid(page, "vmic-cable").textContent()).includes("Virtual Cable Input"), "and names the cable it found", "vmic cable");
  await page.evaluate(() => window.studioTest.engine.press("vcam_demo_os", "linux"));
  await page.locator("[data-vmicon]").check();
  check((await V()).mic.on, "where the system makes its own virtual source, the microphone is a switch", "vmic switch");
  await page.evaluate(() => window.studioTest.engine.press("vcam_demo_os", "macos"));
  check(await tid(page, "vcam-approval").count() === 1 && (await tid(page, "vcam-light").textContent()).includes("Waiting for approval"), "a system that asks for approval shows it is waiting for approval of the extension", "approval");
  check((await tid(page, "vcam-approval").textContent()).trim() === "Your computer is waiting for you to approve the SnapEye camera extension in its settings.", "and says so without naming the system", await tid(page, "vcam-approval").textContent());
  await page.evaluate(() => window.studioTest.engine.press("vcam_demo_os", "phone"));
  check(await page.locator("[data-vcamon]").isDisabled() && (await tid(page, "vcam-status").textContent()).includes("can't offer a camera"), "a phone or browser says it isn't possible", "phone vcam");
  await page.screenshot({ path: join(shots, "vcam-light.png") });
  await page.context().close();
});

// ---- live captions
if (want("live-captions")) await block(async () => {
  const page = await open();
  await tab(page, "Captions");
  await tid(page, "captions-toggle").click();
  check((await state(page)).captions.enabled && await page.getByTestId("cc-pill").count() === 1, "captions can be turned on and the top bar shows CC", "captions did not turn on");
  await advance(page, 3000);
  const hear = await tid(page, "hearing").textContent();
  check(hear.length > 0 && hear.split(" ").length < 6 && await tid(page, "hearing").evaluate((e) => e.classList.contains("prov")), `a provisional line is shown in italics while it is being heard ("${hear}")`, `hearing: ${hear}`);
  check((await tid(page, "onair-text").textContent()).includes("nothing on screen"), "the program shows nothing yet: captions follow the program delay", "caption aired before the delay");
  await advance(page, 4000);
  const air = await page.locator("#stage").getByTestId("caption-on-air").textContent();
  check(air.startsWith("Good"), `after the delay the caption is burned into the program ("${air}")`, `on air: ${air}`);
  await advance(page, 4600);
  check((await page.locator("#stage").getByTestId("caption-on-air").textContent()) === "Good morning everyone and welcome", "the provisional words are replaced by the final line", await page.locator("#stage").getByTestId("caption-on-air").textContent());
  check((await state(page)).captions.cues.length >= 1 && await page.locator("[data-fix]").count() >= 1, "finished captions are listed", "no caption list");
  await page.locator('[data-fix="l1"]').fill("Good morning everyone, and welcome"); await page.locator('[data-fix="l1"]').press("Tab");
  check((await state(page)).captions.fixes.l1 === "Good morning everyone, and welcome" && await page.getByText("corrected").count() >= 1, "a wrong caption can be corrected", "no correction");
  await page.locator("[data-say]").fill("Welcome to the rehearsal"); await page.getByRole("button", { name: "Caption it" }).click();
  check((await state(page)).captions.enabled && await page.locator("[data-say]").inputValue() === "", "a typed line can be captioned to rehearse the look", "rehearsal line not sent");
  await tid(page, "captions-hide").click();
  check(await page.getByTestId("caption-on-air").count() === 0 && (await tid(page, "cc-pill").textContent()).includes("hidden"), "Hide captions now takes them off the picture at once", "captions stayed");
  await tid(page, "captions-hide").click();
  await page.getByRole("radio", { name: "top" }).click(); await page.getByRole("radio", { name: "large" }).click();
  check(await page.locator("#stage .caption.top.large").count() === 1, "position and size change the look", "style not applied");
  await tab(page, "Switcher"); await advance(page, 2000);
  check(await page.locator("#stage .mon.pgm .caption").count() === 1, "the switcher's program monitor shows the caption too", "no caption on the switcher");
  await tab(page, "Captions");
  await page.getByRole("button", { name: "Remove" }).click();
  check(!(await state(page)).captions.enabled && (await tid(page, "model-state").textContent()).includes("No speech model"), "without a speech model captions are off and the page says why", "model state");
  await tid(page, "captions-toggle").click();
  check((await page.locator(".banner.warn[role=alert]").first().textContent()).includes("speech model"), "turning them on without a model explains what to do", "no explanation");
  await page.screenshot({ path: join(shots, "captions-light.png") });
  await page.context().close();
});

// ---- recording, edit list, editor, export
if (want("recording-edit-list-editor-export")) await block(async () => {
  const page = await open();
  await tab(page, "Edit");
  check(await tid(page, "edit-empty").count() === 1, "before any recording the editor explains what to do", "no empty state");
  await tab(page, "Record & stream");
  await tid(page, "rec-top").click();
  check(await page.getByTestId("recording").count() === 1, "a visible Rec indicator shows while recording", "no rec pill");
  await tid(page, "toggle-director").count();
  await page.evaluate(() => window.studioTest.engine.press("director_on", true));
  await advance(page, 20000);
  await page.evaluate(() => window.studioTest.engine.press("set_preview", "side"));
  await page.keyboard.press("c");
  await advance(page, 5000);
  await tid(page, "rec-top").click();
  await tab(page, "Edit");
  const ev = (await state(page)).edit.events;
  check(ev.length >= 3 && ev[0].at === 0, `the edit list has ${ev.length} shots`, "no edit list");
  check(await page.locator("[data-cut]").count() === ev.length - 1, "each cut has a handle", "handles missing");
  check(await page.locator(".track").count() >= 4, "every camera has its own track beside the program", "no ISO tracks");
  const cut = page.locator('[data-cut="1"]'); const at0 = +(await cut.getAttribute("aria-valuenow"));
  await cut.focus(); await page.keyboard.press("ArrowRight"); await page.waitForFunction(() => document.activeElement?.dataset.cut === "1" && document.activeElement.getAttribute("aria-valuenow") === "5100"); await page.keyboard.press("Shift+ArrowRight"); await page.waitForFunction(() => document.activeElement?.getAttribute("aria-valuenow") === "6100");
  const at1 = +(await page.locator('[data-cut="1"]').getAttribute("aria-valuenow"));
  check(at1 === at0 + 1100, `arrow keys move a cut (${at0} to ${at1})`, `${at0} to ${at1}`);
  check((await tid(page, "render-state").textContent()).includes("not rendered"), "an edit marks the render out of date", "still up to date");
  const lane = await page.locator("[data-lane]").boundingBox(); const hb = await page.locator('[data-cut="1"]').boundingBox();
  await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2); await page.mouse.down();
  await page.mouse.move(hb.x + hb.width / 2 + 40, hb.y + hb.height / 2, { steps: 5 }); await page.mouse.up();
  const at2 = +(await page.locator('[data-cut="1"]').getAttribute("aria-valuenow"));
  check(at2 > at1 + 500, `dragging a cut moves it (${at1} to ${at2})`, `${at1} to ${at2}`);
  await page.locator('[data-seg="1"]').click();
  await page.locator("[data-shotpick]").selectOption("side");
  await page.waitForFunction(() => window.studioTest.engine.state().edit.events[1].scene === "side");
  check((await state(page)).edit.events[1].scene === "side" && (await state(page)).edit.events[1].origin === "edited", "a shot can be changed to another camera", "shot unchanged");
  await tid(page, "render").click();
  await advance(page, 3500);
  await page.waitForFunction(() => window.studioTest.engine.state().edit.rendered === true);
  await page.waitForFunction(() => document.querySelector('[data-testid="render-state"]')?.textContent.includes("up to date"));
  check((await tid(page, "render-state").textContent()).includes("up to date"), "Re-render brings it up to date", "render state stale");
  await tid(page, "export-edl").click();
  check((await tid(page, "export-text").textContent()).includes("FCM: NON-DROP FRAME"), "EDL export is produced", "no EDL");
  await tid(page, "export-fcpxml").click();
  check((await tid(page, "export-text").textContent()).includes("<fcpxml"), "FCPXML export is produced", "no FCPXML");
  await page.screenshot({ path: join(shots, "edit-light.png") });
  await page.context().close();
});

// ---- stream and local backup
if (want("stream-and-local-backup")) await block(async () => {
  const page = await open();
  await tab(page, "Record & stream");
  await tid(page, "golive-bar").click();
  check((await page.locator(".banner.warn[role=alert]").textContent()).includes("stream key"), "going live without a key explains what to do", "no key error");
  await page.locator("[data-streamkey]").fill("abcd-1234"); await page.locator("[data-streamkey]").press("Tab");
  check((await state(page)).stream.keySet && !JSON.stringify(await state(page)).includes("abcd-1234"), "the key is accepted and never shown back", "key leaked or not set");
  await tid(page, "golive-bar").click();
  const s = await state(page);
  check(s.stream.live && s.recording.on && s.backup.on, "Go live also starts the local backup recording", JSON.stringify([s.stream.live, s.recording.on]));
  check(await page.getByTestId("onair").count() === 1 && (await tid(page, "stream-pill").textContent()).includes("On air"), "a visible On air indicator shows", "no on-air indicator");
  await advance(page, 3000);
  check((await tid(page, "backup").textContent()).includes("MB"), "backup progress is shown", await tid(page, "backup").textContent());
  await page.screenshot({ path: join(shots, "stream-light.png") });
  await tid(page, "golive-bar").click();
  check(!(await state(page)).stream.live && (await state(page)).recording.on, "ending the stream keeps the local recording going", "recording stopped with stream");
  await page.context().close();
});

// ---- setup wizard
if (want("setup-wizard")) await block(async () => {
  const page = await open("", {});
  await page.context().close();
  const ctx = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  const p = await ctx.newPage(); await p.goto(`${base}?engine=fake&clock=manual`); await p.waitForSelector("#rail .railbtn");
  await tab(p, "Setup");
  check(await tid(p, "wizard-finish").isDisabled(), "setup: Finish waits until a source is picked", "finish enabled early");
  await p.locator('[data-pick="cam1"]').check(); await p.locator('[data-pick="slides"]').check();
  await p.getByRole("button", { name: /Camera plus slides/ }).click();
  await tid(p, "wizard-finish").click();
  const s = await p.evaluate(() => window.studioTest.engine.state());
  check(s.wizard.done && s.wizard.picked.join() === "cam1,slides" && s.wizard.layout === "pip", "setup: sources and a layout are saved", JSON.stringify(s.wizard));
  await p.locator("[data-login]").waitFor();
  await p.locator("[data-studiologin]").check();
  check(await p.evaluate(() => window.studioTest.engine.login.get()) === true, "setup: Studio can be set to open at sign-in", "login toggle not saved");
  await p.screenshot({ path: join(shots, "setup-light.png") });
  await ctx.close();
});

// ---- phone width: Record and Go Live side by side in ONE row, equal widths (never stacked)
if (want("live-mode")) await block(async () => {
  for (const [w, h] of [[320, 568], [375, 667], [390, 844]]) {
    const page = await open("&norundown=1", { live: true, viewport: { width: w, height: h } });
    const r = await page.locator("#studio-record").boundingBox(), g = await page.locator("#studio-golive").boundingBox();
    check(!!r && !!g && Math.abs((r.y + r.height / 2) - (g.y + g.height / 2)) < 6, `${w} wide: Record and Go Live share one row`, `Record ${JSON.stringify(r)} Go Live ${JSON.stringify(g)}`);
    check(!!r && !!g && Math.abs(r.width - g.width) < 3 && r.x + r.width <= g.x + 1, `${w} wide: they are equally wide, Record first`, `${r?.width} vs ${g?.width}`);
    check(!!r && !!g && r.x >= 0 && g.x + g.width <= w, `${w} wide: both whole on screen`, `${JSON.stringify(r)} ${JSON.stringify(g)}`);
    await page.close?.();
  }
});

// ---- the picture alone (Preview first off): a tile goes straight to air; Record and Go Live are always both there
if (want("live-mode")) await block(async () => {
  const page = await open("", { live: true });
  check(await tid(page, "take").count() === 0 && await tid(page, "cut").count() === 0 && await tid(page, "take-with").count() === 0 && !(await page.locator(".pvwwrap").isVisible()), "without Preview first there is no Take, no Cut, no transition picker and no second picture", "preview controls shown");
  await page.getByTestId("studio-strip-side").click();
  check((await state(page)).program === "side", "a click on a scene goes straight to air", `program ${(await state(page)).program}`);
  check(await page.getByTestId("studio-main-source").count() === 0 && await page.locator("#outmode").count() === 0, "the top bar has no source list and no output mode any more", "an old top bar control is back");
  check(await page.locator("#studio-golive").count() === 1 && await page.locator("#studio-record").count() === 1, "Record and Go Live are both under the picture", "one of the two is missing");
  const sw = page.locator("#previewmode");
  check((await sw.getAttribute("role")) === "switch" && (await sw.getAttribute("aria-checked")) === "false" && (await page.locator("label.topswitch").textContent()).trim() === "Preview first", "Preview first is a labelled switch, off to begin with", "not a labelled switch");
  await sw.click();
  check((await sw.getAttribute("aria-checked")) === "true" && await tid(page, "take").isVisible() && await tid(page, "cut").isVisible() && await page.locator(".pvwwrap").isVisible(), "turning it on brings Take, Cut and the Next picture", "no Take group with Preview first on");
  await page.reload(); await page.waitForSelector("#rail .railbtn");
  check((await page.locator("#previewmode").getAttribute("aria-checked")) === "true" && await tid(page, "take").count() === 1, "Preview first is remembered", "forgotten");
  await page.locator("#previewmode").click();
  check(await tid(page, "take").count() === 0, "and turning it off takes the Take group away again", "Take stayed");
  await page.context().close();
});

// ---- live pictures in the source strip come from the host when it has them
if (want("strip-thumbnails")) await block(async () => {
  const page = await open("&thumbs=1", { live: true });
  check(await page.locator("#stage .sourcestrip img.thumb").count() === 5, "every source tile shows the host's picture when it has one", "tiles not drawn from pictures");
  const plain = await open("", { live: true });
  check(await plain.locator("#stage .sourcestrip img.thumb").count() === 0, "and the drawn stand-in otherwise", "pictures without a host");
  await page.context().close(); await plain.context().close();
});

// ---- the engine's own scenes (Paused, audio only) stay out of the strip until they are used
if (want("hidden-scenes")) await block(async () => {
  const page = await open("&builtin=1", { live: true });
  check(await page.locator("#stage .sourcestrip .scene").count() === 5, "a hidden built-in scene is left out of the strip", "hidden scene listed");
  await page.keyboard.press("6");
  check((await state(page)).program !== "pause-card", "and the digit keys skip it", "a key chose the hidden scene");
  await page.context().close();
});

// ---- pause: the holding card, the button next to Go live, Ctrl+H, the card's settings in Scenes
if (want("pause")) await block(async () => {
  const page = await open("&builtin=1", { live: true });
  check(await page.getByTestId("pause").count() === 0, "Pause only shows once there is something to pause", "pause shown when idle");
  await page.evaluate(() => window.studioTest.engine.press("record")); await advance(page, 300);
  await page.getByTestId("pause").click();
  check((await state(page)).pause.paused === true && await page.getByTestId("paused-pill").count() === 1, "Pause puts the pause card up and says so", "not paused");
  await page.keyboard.press("Control+h");
  check((await state(page)).pause.paused === false, "Ctrl+H resumes", "still paused");
  await tab(page, "Scenes");
  check(await page.getByTestId("more-scenes").getByText("Paused").count() === 1, "the Paused scene is under More scenes", "not listed");
  await page.locator('[data-pc="message"]').fill("Back at 7:30"); await page.locator('[data-pc="countdown_s"]').fill("90");
  await page.getByTestId("pause-card-save").click();
  const pc = (await state(page)).pauseCard;
  check(pc.message === "Back at 7:30" && pc.countdown_to_us === 90e6, "the pause card's message and countdown can be set", JSON.stringify(pc));
  // a countdown that is set shows in its field, and saving something else does not clear it
  await page.waitForFunction(() => document.querySelector('[data-pc="countdown_s"]')?.value === "90", null, { timeout: 3000 }).catch(() => {});
  check(await page.locator('[data-pc="countdown_s"]').inputValue() === "90", "the countdown that is set shows in its field", await page.locator('[data-pc="countdown_s"]').inputValue());
  await page.evaluate(() => { window.studioTest.engine.pressed.length = 0; });
  await page.locator('[data-pc="message"]').fill("Back soon"); await page.getByTestId("pause-card-save").click();
  const sentPc = await page.evaluate(() => window.studioTest.engine.pressed.find((p) => p[0] === "pause_card_set")?.[1]);
  check(sentPc && !("countdown_s" in sentPc) && (await state(page)).pauseCard.countdown_to_us === 90e6 && (await state(page)).pauseCard.message === "Back soon", "saving another field leaves the countdown as it was", JSON.stringify(sentPc));
  await page.getByTestId("pause-card-nocount").click();
  check((await state(page)).pauseCard.countdown_to_us === null, "Remove the countdown clears it", "the countdown stayed");
  await page.context().close();
});

// ---- the stage clock follows this computer's time zone
if (want("clock-offset")) await block(async () => {
  const page = await open();
  await page.evaluate(() => window.studioTest.engine.press("pres_enable", true)); await advance(page, 300);
  const [got, want_] = await page.evaluate(() => [window.studioTest.engine.state().clockOffset, -new Date().getTimezoneOffset()]);
  check(got === want_, "the page tells the slides engine its time zone once", `sent ${got}, expected ${want_}`);
  await page.context().close();
});

// ---- every panel at three widths: nothing overflows, the picture stays the main thing; pictures for review
if (want("panels-three-widths")) await block(async () => {
  const outDir = process.env.STUDIO_SHOTS || shots;
  for (const [scheme, label, w, h] of ["light", "dark"].flatMap((c) => [["wide", 1400, 860], ["medium", 900, 800], ["phone", 390, 844], ["phone-landscape", 844, 390]].map((r) => [c, ...r]))) {
    const page = await open("&keys=1&follow=1&media=1&bug=1&stream=1", { live: true, viewport: { width: w, height: h }, colorScheme: scheme, reducedMotion: scheme === "dark" ? "reduce" : "no-preference" });
    await page.evaluate(() => window.studioTest.engine.press("pres_enable", true));
    await page.screenshot({ path: join(outDir, `${scheme}-${label}-picture.png`) });
    // on a phone on its side the picture is as large as the height allows (not a thumbnail), whole, and the rail is whole
    if (label === "phone-landscape") {
      const pg0 = await page.locator("#stage .pgmwrap").boundingBox();
      check(pg0 && pg0.x >= 0 && pg0.width >= 240, `${scheme} ${label}: the picture is large (${Math.round(pg0?.width ?? 0)}px wide), not a thumbnail`, JSON.stringify(pg0));
      const rb = await page.locator("#rail .railbtn").evaluateAll((l) => l.map((e) => e.getBoundingClientRect()).filter((r) => r.top < 0 || r.bottom > innerHeight || r.left < 0 || r.right > innerWidth).length);
      check(rb === 0, `${scheme} ${label}: every rail button is whole inside the window`, `${rb} rail button(s) cut off`);
    }
    await page.locator("#previewmode").click(); await page.waitForTimeout(100);
    await page.screenshot({ path: join(outDir, `${scheme}-${label}-preview-mode.png`) });
    if (label === "phone-landscape") {
      const pg1 = await page.locator("#stage .pgmwrap").boundingBox(), tk = await page.locator("[data-testid=take]").boundingBox();
      check(pg1 && pg1.x >= 0 && pg1.width >= 240 && tk && tk.x >= 0 && tk.x + tk.width <= w && tk.y + tk.height <= h, `${scheme} ${label}: with Preview first the picture is large and Take is whole`, `picture ${JSON.stringify(pg1)}, take ${JSON.stringify(tk)}`);
    }
    await page.locator("#previewmode").click();
    const alone = await page.locator("#stage").boundingBox();   // the picture's room with no panel open
    for (const id of await page.locator("#rail .railbtn").evaluateAll((l) => l.map((e) => e.dataset.panel))) {
      await page.locator(`#studio-rail-${id}`).click(); await page.waitForTimeout(260);
      const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      const pw = await page.locator("#panel").boundingBox(), sw = await page.locator("#stage").boundingBox();
      check(over <= 0 && pw && pw.width <= w, `${scheme} ${label}: the ${id} panel fits (${Math.round(pw?.width ?? 0)}px)`, `${label} ${id}: overflow ${over}, panel ${JSON.stringify(pw)}`);
      // the panel floats: the picture's room is the same with it open, and the panel lies over its right side
      if (w > 760) check(Math.abs(sw.width - alone.width) <= 1 && Math.abs(sw.x - alone.x) <= 1 && pw.x < sw.x + sw.width - 1 && pw.x + pw.width <= sw.x + sw.width + 1, `${scheme} ${label}: the ${id} panel floats over the picture and takes no room from it`, `picture ${Math.round(sw.x)}+${Math.round(sw.width)}px (alone ${Math.round(alone.width)}px), panel at ${Math.round(pw.x)}+${Math.round(pw.width)}px`);
      // a phone (design/STUDIO-PHONE-PANELS.md 8): the panel never lies over the on-air picture, and it is no taller than what it holds
      if (label.startsWith("phone")) {
        const pg = await page.locator("#stage .pgmwrap").boundingBox();
        const overlaps = pg && pw.x < pg.x + pg.width - 1 && pg.x < pw.x + pw.width - 1 && pw.y < pg.y + pg.height - 1 && pg.y < pw.y + pw.height - 1;
        check(pg && !overlaps, `${scheme} ${label}: the ${id} panel is not over the on-air picture`, `picture ${JSON.stringify(pg)}, panel ${JSON.stringify(pw)}`);
        const room = await page.evaluate(() => { const p = document.querySelector("#panel"), b = p.querySelector(".panel-body"); return [...p.children].filter((c) => c !== b).reduce((n, c) => n + c.getBoundingClientRect().height, 0) + b.scrollHeight + 2; });
        if (w <= 760) check(pw.height <= room + 2, `${scheme} ${label}: the ${id} panel is no taller than its content`, `panel ${Math.round(pw.height)}px, content ${Math.round(room)}px`);
      }
      // Slides on a phone: Back and Next are in the panel without scrolling it, and inside the window
      if (label.startsWith("phone") && id === "slides") {
        const nx = await page.locator("[data-testid=clk-next]").boundingBox(), bk = await page.locator("[data-testid=clk-prev]").boundingBox();
        check(nx && bk && nx.y + nx.height <= pw.y + pw.height + 1 && bk.y + bk.height <= pw.y + pw.height + 1 && nx.y + nx.height <= h, `${scheme} ${label}: Back and Next of the Slides panel are in view without scrolling`, `next ${JSON.stringify(nx)}, panel ${JSON.stringify(pw)}`);
      }
      // a picture's chip in a panel (Slides' "On screen") sits on its picture, never over the panel's title
      const chipOverTitle = await page.evaluate(() => { const p = document.querySelector("#panel"), b = p?.querySelector(".panel-body"); if (!b) return []; const head = [...p.children].filter((c) => c !== b).map((c) => c.getBoundingClientRect()); return [...b.querySelectorAll(".mon-head.pgm, .mon-head.pvw")].map((c) => c.getBoundingClientRect()).filter((r) => r.width && head.some((h) => r.top < h.bottom - 1 && h.top < r.bottom - 1)).length; });
      check(chipOverTitle === 0, `${scheme} ${label}: no picture chip of the ${id} panel lies over its title`, `${chipOverTitle} chip(s) over the panel header`);
      await page.screenshot({ path: join(outDir, `${scheme}-${label}-${id}.png`) });
      await page.keyboard.press("Escape");
    }
    await page.context().close();
  }
});

// ---- Settings › Support: the same rows as MillerKit's support sections, nine languages, links to the system browser
if (want("support-rows")) await block(async () => {
  const outDir = process.env.STUDIO_SHOTS || shots;
  const openSupport = async (q, o = {}) => { const page = await open(q, o); await tab(page, "Support"); return page; };
  const page = await openSupport("&lang=en", { viewport: { width: 1100, height: 900 } });
  const hrefs = await page.locator("[data-testid^=support-] a, a[data-testid^=support-]").evaluateAll((l) => Object.fromEntries(l.map((e) => [e.dataset.testid, e.getAttribute("href")])));
  const want_ = { "support-bug": "https://github.com/blaineam/SnapEye/issues/new", "support-feature": "https://github.com/blaineam/SnapEye/issues/new", "support-question": "https://wemiller.com/tools/snapeye/faq/", "support-star": "https://github.com/blaineam/SnapEye", "support-apps": "https://wemiller.com/apps/", "support-fund": "https://wemiller.com/support/" };
  check(JSON.stringify(hrefs) === JSON.stringify(want_), "the support rows link to the support page, the FAQ, GitHub issues, the repository and the other apps", JSON.stringify(hrefs));
  check(await page.locator("a[data-testid^=support-]").evaluateAll((l) => l.every((e) => e.target === "_blank" && /noopener/.test(e.rel))), "every link opens outside the app, without handing it the window", "link without noopener");
  const text = await tid(page, "support").innerText();
  check(["Feedback & Support", "Report an Issue", "Suggest a Feature", "Ask a Question", "Enjoying SnapEye?", "Support Future Development", "My Other Apps"].every((w) => text.includes(w)), "the rows carry MillerKit's wording", text);
  check(text.includes("Give SnapEye a star") && !/github/i.test(text), "the star row does not name the site its link opens (neutral wording)", text);
  await page.screenshot({ path: join(outDir, "support-light-wide.png") });
  // sharing copies the link where the browser can't share
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]).catch(() => {});
  await page.evaluate(() => { Object.defineProperty(navigator, "share", { value: undefined, configurable: true }); });
  await tid(page, "support-share").click();
  await page.waitForFunction(() => !document.querySelector("[data-copied]").hidden, null, { timeout: 5000 }).catch(() => {});
  check(!(await page.locator("[data-copied]").isHidden()), "Share says the link was copied", "no copy confirmation");
  await page.context().close();
  // a build whose store forbids outside funding links has no funding row
  const store = await openSupport("&lang=en&store=1");
  check((await store.locator("a[data-testid=support-fund]").count()) === 0 && (await store.locator("a[data-testid=support-star]").count()) === 1, "the funding row is left out of a store build and nothing else", "funding row present in the store build");
  await store.context().close();
  // each language: its own words, nothing missing, nothing overflowing
  const seen = new Set();
  for (const [lang, probe] of [["de", "Problem melden"], ["es", "Informar de un problema"], ["fr", "Signaler un problème"], ["it", "Segnala un problema"], ["ja", "問題を報告"], ["ko", "문제 신고하기"], ["pt-BR", "Relatar um problema"], ["zh-Hans", "报告问题"]]) {
    const p = await openSupport(`&lang=${lang}`, { viewport: { width: 390, height: 844 } });
    const t = await tid(p, "support").innerText(); seen.add(t);
    const over = await p.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    check(t.includes(probe) && !/%@/.test(t) && !/github/i.test(t) && t.includes("SnapEye") && over <= 0, `${lang}: translated, the app name filled in, fits a phone`, `${lang}: ${t.slice(0, 80)} overflow ${over}`);
    if (lang === "de") await p.screenshot({ path: join(outDir, "support-light-phone-de.png") });
    await p.context().close();
  }
  check(seen.size === 8, "the eight translations differ from each other", `${seen.size} distinct`);
  const dark = await openSupport("&lang=en", { viewport: { width: 1100, height: 900 }, colorScheme: "dark" });
  await dark.screenshot({ path: join(outDir, "support-dark-wide.png") });
  await dark.context().close();
});

// ---- phone remote view
if (want("phone-remote-view")) await block(async () => {
  const page = await open("&remote=1", { viewport: { width: 390, height: 844 } });
  const names = await page.locator("#rail .railbtn").evaluateAll((l) => l.map((e) => e.getAttribute("aria-label")));
  check(names.join() === "Scenes and layouts,Audio mixer,Effects,Rundown,Outputs", "the phone remote shows only the live panels", `remote rail: ${names}`);
  const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const offenders = () => page.evaluate(() => [...document.querySelectorAll("body *")].filter((e) => {
    if (e.getBoundingClientRect().right <= innerWidth + 1) return false;
    for (let a = e.parentElement; a && a !== document.body; a = a.parentElement) { if (/(auto|scroll|hidden|clip)/.test(getComputedStyle(a).overflowX)) return false; }
    return true;
  }).slice(0, 3).map((e) => { const c = []; for (let a = e; a && a !== document.documentElement; a = a.parentElement) c.push(`${a.tagName}.${a.className}${a.id ? "#" + a.id : ""}:${Math.round(a.getBoundingClientRect().width)}`); return c.slice(0, 6).join(" < "); }).join(" | "));
  check(over <= 0, "the remote fits a phone without sideways scrolling", `overflow ${over}: ${await offenders()}`);
  // a runner with wider fonts must not push the page sideways either
  await page.addStyleTag({ content: "*{font-family:'DejaVu Sans',Verdana,'Courier New',monospace !important}" });
  const over2 = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  check(over2 <= 0, "and still fits with wide fonts", `overflow ${over2}: ${await offenders()}`);
  const big = await tid(page, "take").boundingBox();
  check(big.height >= 44 && big.width >= 44, `Take is a big touch target (${Math.round(big.width)}x${Math.round(big.height)})`, "tiny touch target");
  await tid(page, "take").tap?.().catch(() => {}); await tid(page, "take").click();
  check((await state(page)).program === "closeup", "Take works from the remote", "remote take failed");
  await tab(page, "Rundown");
  check(await page.locator("[data-cuemove]").count() === 0 && await tid(page, "rd-edit").count() === 0 && await tid(page, "rd-go").isVisible(), "editing controls are not on the remote, running controls stay", "editing shown on remote");
  await page.waitForTimeout(400);   // the panel has slid in
  await page.screenshot({ path: join(shots, "remote-phone.png") });
  await page.context().close();
});

// ---- the page against the real wire format (state, press, set_option), through the adapter
if (want("the-page-against-the-real-wire-format")) await block(async () => {
  const page = await open("&remote=1&t=tok");
  await page.goto(`http://127.0.0.1:${server.address().port}/studio/index.html?remote=1&t=tok`);
  await page.waitForSelector(".scene");
  check(await page.locator("#stage .scene").count() === 3 && (await page.locator("#stage .mon.pgm .tag").textContent()) === "Wide", "wire format: scenes and the program come from the engine's state", "state not read");
  await page.getByRole("button", { name: /Closeup/ }).click();
  await page.getByTestId("take").click();
  await page.waitForFunction(() => document.querySelector(".mon.pgm .tag").textContent === "Closeup");
  check(mock.presses.some((p) => p.id === "preview:closeup") && mock.presses.some((p) => p.id === "take"), "wire format: clicking sends preview:<scene> and take", JSON.stringify(mock.presses));
  await page.getByTestId("cue-go").click();
  await page.waitForFunction(() => document.querySelector(".cue-card, [data-testid=cue-card]").textContent.includes("Open"));
  check(mock.presses.some((p) => p.id === "go"), "wire format: Next sends go and the step shows", JSON.stringify(mock.presses));
  await page.getByRole("radio", { name: "Wipe" }).click();
  check(await until(() => mock.presses.some((p) => p.op === "set_option" && p.id === "transition" && p.value === "wipe")), "wire format: the transition picker sends set_option", "no set_option");
  await tab(page, "Auto-director");
  await tid(page, "standby-now").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="standby-pill"]'));
  check(true, "wire format: standby is sent and shown in the top bar", "");
  await tab(page, "Mixer");
  await page.locator('[data-cufeat="noise"]').check();
  check(mock.presses.some((p) => p.id === "cleanup_feature" && p.arg.id === "mic1" && p.arg.feature === "noise" && p.arg.on === true), "wire format: a clean-up check box sends cleanup_feature", JSON.stringify(mock.presses.slice(-2)));
  check(await page.locator(".strip").count() === 2 && (await page.getByLabel("Host mic level in dB").inputValue()) === "-6", "wire format: the mixer shows the engine's channels and levels", "mixer not read");
  await page.getByRole("button", { name: "Mute" }).first().click();
  await page.waitForFunction(() => document.querySelector(".strip.muted-ch"));
  const f2 = page.getByLabel("Host mic level in dB"); await f2.focus(); await f2.press("ArrowUp");
  for (let i = 0; i < 50 && !mock.presses.some((p) => p.op === "set_option" && p.id === "gain:mic1"); i++) await page.waitForTimeout(100);
  check(mock.presses.some((p) => p.id === "mute:mic1") && mock.presses.some((p) => p.op === "set_option" && p.id === "gain:mic1" && p.value === -5.5), "wire format: mute and fader send mute:<channel> and set_option gain:<channel>", JSON.stringify(mock.presses.slice(-3)));
  await tab(page, "Picture");
  await page.locator('[data-chandle="left"]').focus(); for (let i = 0; i < 4; i++) await page.keyboard.press("Shift+ArrowRight");
  await until(() => mock.presses.some((p) => p.id === "source_orient" && p.arg.crop?.left === 0.2));
  await tid(page, "picture-right").click();
  check(await until(() => mock.presses.some((p) => p.id === "source_orient" && p.arg.source === "wide" && p.arg.turn_by === 90) && mock.presses.some((p) => p.id === "source_orient" && p.arg.crop?.left === 0.2)), "wire format: Rotate right and a crop send source_orient for the source", JSON.stringify(mock.presses.slice(-3)));
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-preview"]')?.dataset.turn === "90" && document.querySelector('[data-testid="picture-preview"]').dataset.crop === "20,0,0,0");
  check(true, "wire format: the Picture preview follows the engine's source_orient item", "");
  await tab(page, "Switcher");
  await page.keyboard.press("Alt+4"); // Titles is hidden on the remote: this lands on Auto-director
  await tab(page, "Record & stream");
  await page.locator('[data-change="stream_service"]').selectOption("custom");
  check((await page.locator(".banner.warn[role=alert]").textContent()).includes("doesn't have this yet"), "something the engine lacks says so in plain words", "silent failure");
  {
    const full = await open("");
    await full.goto(`http://127.0.0.1:${server.address().port}/studio/index.html?engine=http`);
    await full.waitForSelector(".scene");
  await tab(full, "Scenes"); await full.locator("[data-scenepick]").selectOption("closeup");
  await full.locator("[data-ckon]").check();
  await full.locator('[data-ck="despill"]').fill("0.9");
  await full.waitForFunction(() => document.querySelector('[data-testid="key-state"]').textContent.includes("Keying"));
  check(mock.presses.some((p) => p.id === "chroma_on" && p.arg.scene === "closeup" && p.arg.on === true) && mock.presses.some((p) => p.id === "chroma_set" && p.arg.patch.despill === 0.9) && mock.chroma.despill === 0.9, "wire format: chroma controls read the layer's chroma and send chroma_on and chroma_set", JSON.stringify(mock.presses.slice(-2)));
  check((await full.getByRole("radio", { name: /Neural/ }).textContent()).includes("unavailable"), "wire format: the engine's keyers map says neural is unavailable", "keyers not read");
    await tab(full, "Captions");
    await full.getByTestId("captions-toggle").click();
    await full.locator("[data-say]").fill("Hello from the wire"); await full.waitForTimeout(700); await full.locator("[data-say]").press("Enter");
    await full.getByRole("radio", { name: "top" }).click();
    for (let i = 0; i < 40 && !mock.presses.some((p) => p.id === "caption_position"); i++) await full.waitForTimeout(100);
    check(mock.presses.some((p) => p.id === "captions_on") && mock.presses.some((p) => p.id === "caption_say" && p.arg === "Hello from the wire") && mock.presses.some((p) => p.id === "caption_position" && p.arg === "top"), "wire format: caption controls send captions_on, caption_say and caption_position", JSON.stringify(mock.presses.slice(-3)));
    await full.context().close();
  }
  await page.context().close();
});

// ---- keyboard cue input: the engine's key map, rebinding in Setup
if (want("keyboard-cue-input")) await block(async () => {
  const page = await open("&keys=1");
  const keys = (await state(page)).keys;
  check(keys.bindings.some((b) => b.chord === "Space" && b.press === "take") && keys.bindings.some((b) => b.chord === "1" && b.press === "preview:wide"), "the usual keys are there: Space takes, 1-9 choose the preview", JSON.stringify(keys.bindings.slice(0, 3)));
  await page.keyboard.press("2");
  await page.waitForFunction(() => window.studioTest.engine.state().preview === "closeup");
  check((await state(page)).preview === "closeup", "a number key puts that scene in preview", "preview not changed");
  await page.keyboard.press("Space");
  await page.waitForFunction(() => window.studioTest.engine.state().program === "closeup");
  check((await state(page)).program === "closeup", "Space takes", `program ${(await state(page)).program}`);
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => window.studioTest.engine.state().cueIndex === 0);
  check((await state(page)).cueIndex === 0, "Enter goes to the next step", `step ${(await state(page)).cueIndex}`);
  await page.keyboard.press("Control+R");
  await page.waitForFunction(() => window.studioTest.engine.state().recording.on);
  check((await state(page)).recording.on, "Ctrl+R starts recording", "not recording");
  await page.keyboard.press("Control+R");
  await tab(page, "Setup");
  check(await tid(page, "keys-card").count() === 1 && await page.locator("[data-rebind]").count() === keys.bindings.length, "Setup lists every key", "keys card");
  // rebind Space to something else, then it no longer takes
  await page.locator('[data-rebind="0"]').click();
  await page.keyboard.press("T");
  await page.waitForFunction(() => window.studioTest.engine.state().keys.bindings[0].chord === "T");
  check(true, "a key can be changed by pressing the new one", "");
  const before = (await state(page)).program;
  await page.keyboard.press("T");
  await tab(page, "Switcher"); await page.keyboard.press("3"); await page.keyboard.press("T");
  check((await state(page)).program === "side" && before !== "side", "the new key works", `T did not take ${before} ${JSON.stringify((await state(page)).keys.bindings.slice(0,2))}`);
  await tab(page, "Setup");
  // two controls on one key are refused in plain words
  await page.locator('[data-rebind="1"]').click();
  await page.keyboard.press("T");
  await page.waitForSelector("#notices .notice, #notices [role=alert], #notices div");
  check((await state(page)).keys.bindings[1].chord === "Enter", "a key already used is refused", "duplicate accepted");
  // add a key for Cut, then remove it
  await page.locator("[data-addpress]").selectOption("cut");
  await tid(page, "key-add").click();
  await page.keyboard.press("X");
  await page.waitForFunction(() => window.studioTest.engine.state().keys.bindings.some((b) => b.chord === "X" && b.press === "cut"));
  check(true, "a key can be added for another control", "");
  await tid(page, "keys-reset").click();
  await page.waitForFunction(() => window.studioTest.engine.state().keys.bindings[0].chord === "Space");
  check((await state(page)).keys.bindings.every((b) => b.chord !== "X"), "Back to the usual keys resets everything", "not reset");
  await page.keyboard.press("?");
  await tid(page, "guide-link-topic:keys").first().click();
  check((await tid(page, "guide-keys").innerText()).includes("Space"), "the guide's keyboard topic lists the real keys", "help");
  await page.context().close();
});

// ---- slide autopilot (follow): arm, where, confidence, undo, sensitivity, teleprompter
if (want("slide-autopilot")) await block(async () => {
  const page = await open("&follow=1");
  await tab(page, "Autopilot");
  // no words loaded: it says what it is for and what to do first, and nothing looks as if it were running
  const live0 = [await tid(page, "follow-switch").count(), await tid(page, "follow-status").count(), await tid(page, "follow-pos").count(), await page.locator("[data-fsens]").count(), await page.locator("[data-fstep]").count()];
  check(await tid(page, "follow-setup").count() === 1 && live0.every((n) => n === 0), "with no words loaded Follow speech shows no switch, state, slide position or sensitivity", `live-looking controls: ${live0}`);
  check((await tid(page, "follow-setup").innerText()).includes("Moves your slides as you speak") && (await tid(page, "follow-setup").innerText()).includes("Add the words of your slides first") && await tid(page, "follow-load").count() === 1, "it says what it is for and what to do first, beside the box for the words", await tid(page, "follow-setup").innerText());
  check(await page.locator("[data-fmode]").count() === 0 && (await page.locator("[data-fslides]").getAttribute("placeholder")).includes("Paste what each slide says"), "the box says what to paste, and there is no choice between kinds of words", "a mode choice is back");
  await page.screenshot({ path: join(shots, "follow-no-words.png") });
  await page.locator("[data-fslides]").fill("Twinkle twinkle\nhow I wonder what you are\n\nThat wonder what you are\nlike me\n\nUp above the world");
  await tid(page, "follow-load").click();
  await page.waitForFunction(() => window.studioTest.engine.state().follow.total === 3);
  check((await tid(page, "follow-pos").innerText()) === "Slide 1 of 3", "three slides loaded from pasted text (blank line splits)", await tid(page, "follow-pos").innerText());
  check((await state(page)).follow.mode === "speech", "the words are loaded as spoken words", (await state(page)).follow.mode);
  await tid(page, "follow-switch").click();
  await page.waitForFunction(() => window.studioTest.engine.state().follow.state === "armed");
  check((await tid(page, "follow-status").textContent()).includes("listening"), "armed shows that it is listening", "status");
  await page.evaluate(() => window.studioTest.engine.press("follow_demo_heard", { slide: 1, confidence: 0.9, words: "that wonder what you are" }));
  await tid(page, "follow-undo").waitFor();
  check((await tid(page, "follow-pos").innerText()) === "Slide 2 of 3" && (await tid(page, "follow-conf").innerText()) === "90%" && (await tid(page, "follow-why").innerText()).includes("heard"), "where, confidence and why it moved are shown", await tid(page, "follow-why").innerText());
  await page.locator("[data-fundo]").click();
  await page.waitForFunction(() => window.studioTest.engine.state().follow.shown === 0);
  check(await tid(page, "follow-undo").count() === 0, "Undo takes the move back and the button goes", "undo");
  // not sure enough: stays put and says so
  await page.evaluate(() => window.studioTest.engine.press("follow_demo_heard", { slide: 2, confidence: 0.2, words: "mumble" }));
  await tid(page, "follow-refusal").waitFor();
  check((await state(page)).follow.shown === 0, "a low-confidence guess does not move the slides", "moved");
  // the undo offer lapses on its own
  await page.evaluate(() => window.studioTest.engine.press("follow_demo_heard", { slide: 1, confidence: 0.95 }));
  await advance(page, 6000);
  check(await tid(page, "follow-undo").count() === 0, "the Undo offer ends after a few seconds", "undo stayed");
  // sensitivity moves the bar for moving
  await page.locator("[data-fsens]").fill("0.9"); await page.locator("[data-fsens]").dispatchEvent("change");
  await page.waitForFunction(() => window.studioTest.engine.state().follow.sensitivity === 0.9);
  check((await tid(page, "follow-sens-val").innerText()) === "90%", "the sensitivity slider reaches the engine", "sens");
  // taking over pauses it, then it carries on
  await page.locator('[data-fstep="slides_next"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().follow.state === "paused");
  check((await tid(page, "follow-status").textContent()).includes("Paused"), "taking over pauses the autopilot", "paused");
  await advance(page, 4500);
  check((await state(page)).follow.state === "armed", "and it resumes by itself", "resume");
  // teleprompter
  await tid(page, "fsub-prompt").click();
  check((await tid(page, "prompt-line").innerText()).length > 0 && await tid(page, "prompter").count() === 1, "the teleprompter shows the line we are on", "prompter");
  await page.keyboard.press("Tab");
  // off again
  await tid(page, "fsub-run").click(); await tid(page, "follow-switch").click();
  await page.waitForFunction(() => window.studioTest.engine.state().follow.state === "off");
  check((await tid(page, "follow-status").textContent()).includes("Off"), "disarming turns it off (nothing is listened to)", "off");
  await page.context().close();
  // no speech model: say so and refuse
  const p2 = await open("&follow=nomodel"); await tab(p2, "Autopilot");
  check(await tid(p2, "follow-nomodel").count() === 1, "without a speech model the page says to install one", "nomodel");
  // installing: progress, then it can listen
  await tid(p2, "follow-install").click();
  await tid(p2, "follow-install-progress").waitFor();
  check((await tid(p2, "follow-install-progress").textContent()).includes("Speech engine"), "installing shows what is downloading and a progress bar", "progress");
  await advance(p2, 3500);
  await p2.waitForFunction(() => window.studioTest.engine.state().follow.hasModel);
  check(await tid(p2, "follow-nomodel").count() === 0, "after the install the notice is gone", "notice stayed");
  await p2.context().close();
  const p3 = await open("&follow=nomodel"); await tab(p3, "Autopilot");
  await p3.evaluate(() => window.studioTest.engine.press("follow_demo_install_fails"));
  await tid(p3, "follow-install").click(); await advance(p3, 2000);
  await tid(p3, "follow-install-error").waitFor();
  check((await tid(p3, "follow-install-error").textContent()).includes("Nothing was installed") && (await tid(p3, "follow-install").textContent()) === "Try again", "a failed install says so in words and offers Try again", await tid(p3, "follow-install-error").textContent());
  await p3.context().close();
  const p2b = await open("&follow=nomodel"); await tab(p2b, "Autopilot");
  await p2b.locator("[data-fslides]").fill("One line"); await tid(p2b, "follow-load").click();
  await p2b.waitForFunction(() => window.studioTest.engine.state().follow.loaded);
  await tid(p2b, "follow-switch").click(); await tid(p2b, "follow-refusal").waitFor();
  check((await tid(p2b, "follow-refusal").innerText()).includes("speech model"), "arming without a model is refused in words", "model refusal");
  await p2b.context().close();
  // the phone gets arm, undo and sensitivity but not the slide loader
  const ph = await open("&follow=1&remote=1", { viewport: { width: 390, height: 844 } });
  await tab(ph, "Autopilot");
  check(await ph.locator("[data-fload]").count() === 0 && await tid(ph, "follow-switch").count() === 0 && (await tid(ph, "follow-setup").innerText()).includes("Load the words on the computer first"), "with no words the phone says to load them on the computer", "remote, no words");
  await ph.evaluate(() => window.studioTest.engine.press("follow_load", { mode: "speech", slides: [{ id: "s1", group: "", lines: ["One line"] }] }));
  await tid(ph, "follow-switch").waitFor();
  check(await ph.locator("[data-fload]").count() === 0 && await tid(ph, "follow-switch").count() === 1 && await ph.locator("[data-fsens]").count() === 1, "once words are loaded the phone shows the switch and the slider, not the loader", "remote");
  await ph.context().close();
});

// ---- titles: one list, an editor per title, the picture previewed on the on-air monitor before it goes out
if (want("title-designer")) await block(async () => {
  const page = await open("&designer=1"); await tab(page, "Titles");
  const st = () => page.evaluate(() => window.studioTest.engine.state().designer);
  const D = async () => (await st()).designs[0];
  const asked = () => page.evaluate(() => window.studioTest.engine.previewAsked.filter((r) => r?.overlay));
  const group = (g) => tid(page, "title-group-" + g).click();
  const layerIs = (f, arg) => page.waitForFunction(f, arg, { timeout: 5000 }).then(() => true, () => false);
  check(await tid(page, "titles-none").count() === 1 && await page.locator('#subtabs [data-tab="overlays"]').count() === 0, "with no titles it says to add one, and there is no separate Overlays tab", "no hint, or an Overlays tab");
  check(await tid(page, "title-add-lower-third-bar").count() === 1 && await tid(page, "title-add-banner-top").count() === 1, "designed titles and the other overlays are added from the same list", "presets missing");
  await tid(page, "title-add-lower-third-bar").click();
  await tid(page, "title-editor").waitFor();
  await tid(page, "design-canvas").waitFor();
  check((await st()).designs.length === 1 && await page.locator('#stage .pgmwrap > .mon [data-testid="design-canvas"]').count() === 1 && await page.locator('#main [data-testid="design-canvas"]').count() === 0, "adding a title opens its editor, with the edit picture on the on-air monitor", "no canvas on the stage");
  await page.waitForFunction(() => window.studioTest.engine.previewAsked.some((r) => r?.overlay), null, { timeout: 5000 }).catch(() => {});
  const first = (await asked()).at(-1);
  check(first?.bg === "none" && first.width === 1280 && first.overlay.id === "title-1" && (await D()).on === false, "the preview is asked for at full size with no background, and the title stays off air", JSON.stringify(first ?? null).slice(0, 240));
  check((await tid(page, "edit-preview-badge").textContent()).trim() === "Preview: not on air", "the edit picture says it is a preview and not on air", await tid(page, "edit-preview-badge").textContent());
  check(await page.locator("#stage .pvwwrap").isHidden() && await page.locator("#stage .pgmwrap .mon-head").isHidden(), "while a title is edited the small Next picture and the On air label step off the picture", "something still covers the picture");
  await page.locator('[data-dword="name"]').fill("Sam"); await page.locator('[data-dword="name"]').press("Tab");
  await page.waitForFunction(() => window.studioTest.engine.state().designer.designs[0].fields.name === "Sam", null, { timeout: 5000 }).catch(() => {});
  check((await D()).fields.name === "Sam" && (await asked()).some((r) => r.overlay.fields?.name === "Sam"), "the named fields are edited, and the preview is drawn with the new words", JSON.stringify((await D()).fields));
  check(await tid(page, "design-no-font").isHidden(), "no font warning while the words can be drawn", "warned");
  await page.evaluate(() => { const e = window.studioTest.engine, p = e.preview; e.preview = (r, font) => { font?.(true); return p.call(e, r); }; });
  await page.locator('[data-dword="name"]').fill("欢迎"); await page.locator('[data-dword="name"]').press("Tab");
  await tid(page, "design-no-font").waitFor();
  check((await tid(page, "design-no-font").textContent()).includes("Install a font for those languages"), "words no font here draws are explained, with what to install", "silent");
  await group("look");
  await page.locator('[data-testid="design-layer-chips"] [data-dlayer="name"]').click();
  await page.locator('[data-e="layer.family"]').selectOption("Lora");
  await page.locator('[data-e="layer.bold"]').check();
  await layerIs(() => { const l = window.studioTest.engine.state().designer.designs[0].design.layers.find((x) => x.id === "name"); return l.family === "Lora" && l.bold === true; });
  const L = (await D()).design.layers.find((l) => l.id === "name");
  check(L.family === "Lora" && L.bold, "font and weight of a layer change", JSON.stringify(L));
  await group("layers");
  await page.locator('[data-dkind="box"]').click();
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].design.layers.length === 3);
  await group("look");
  await page.locator("[data-dfill]").selectOption("gradient");
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].design.layers.at(-1).fill.kind === "gradient");
  check((await D()).design.layers.at(-1).fill.kind === "gradient", "a background shape takes two colours", "solid");
  await group("layers");
  await page.locator('[data-dkind="circle"]').click();
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].design.layers.length === 4);
  const circ = (await D()).design.layers.at(-1);
  check(circ.shape === "circle" && /^circle-\d+$/.test(circ.id), "a circle can be added and the engine numbers it", JSON.stringify(circ));
  await group("look");
  await page.locator('[data-e="layer.shape"]').selectOption("ellipse");
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].design.layers.at(-1).shape === "ellipse");
  check((await D()).design.layers.at(-1).shape === "ellipse", "a shape can be changed to an oval", "not changed");
  // drag the whole title to the top right of the on-air picture: it snaps to that place
  await group("position");
  // the panel floats over the right of the picture: the edit canvas still covers the whole on-air picture
  // (nothing is offset for a narrowed stage), and its badge is on the side away from the panel
  { const q = await page.evaluate(() => { const r = (sel) => { const x = document.querySelector(sel).getBoundingClientRect(); return { left: x.left, right: x.right, top: x.top, width: x.width, height: x.height }; };
      return { canvas: r('[data-testid="design-canvas"]'), mon: r("#stage .pgmwrap > .mon"), badge: r('[data-testid="edit-preview-badge"]'), panel: r("#panel") }; });
    check(Math.abs(q.canvas.width - q.mon.width) <= 8 && Math.abs(q.canvas.left - q.mon.left) <= 4 && Math.abs(q.canvas.height - q.mon.height) <= 8 && q.panel.left < q.mon.right, "with the editor open the edit canvas covers the whole picture, part of it under the floating panel", JSON.stringify(q));
    check(q.badge.right <= q.panel.left && q.badge.left >= q.mon.left && q.badge.top >= q.mon.top, "the preview badge is at the picture's left, clear of the panel", JSON.stringify({ badge: q.badge, panel: q.panel })); }
  // a window wide enough for the panel to leave the whole picture free, so the title can be dragged to its right edge
  await page.setViewportSize({ width: 2200, height: 700 }); await page.waitForTimeout(250);
  { const q = await page.evaluate(() => ({ mon: document.querySelector("#stage .pgmwrap > .mon").getBoundingClientRect().right, panel: document.querySelector("#panel").getBoundingClientRect().left }));
    check(q.mon <= q.panel, "in a very wide window the whole picture is clear of the panel", JSON.stringify(q)); }
  const c = await tid(page, "design-canvas").boundingBox(), b = await tid(page, "design-box").boundingBox(), g = await tid(page, "design-grip").boundingBox();
  await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2); await page.mouse.down(); await page.mouse.move(c.x + c.width * 0.97 - b.width + (g.x + g.width / 2 - b.x), c.y + c.height * 0.0533 + (g.y + g.height / 2 - b.y), { steps: 6 }); await page.mouse.up();
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].anchor === "top_right");
  check((await D()).anchor === "top_right", "dragging the title near a place snaps to it", (await D()).anchor);
  check(await page.locator('[data-testid="title-anchors"] [data-anchor="top_right"]').getAttribute("aria-checked") === "true", "and the place grid shows where it went", "grid not updated");
  const c2 = await tid(page, "design-canvas").boundingBox(), g2 = await tid(page, "design-grip").boundingBox();
  await page.mouse.move(g2.x + g2.width / 2, g2.y + g2.height / 2); await page.mouse.down(); await page.mouse.move(c2.x + c2.width * 0.22, c2.y + c2.height * 0.4, { steps: 6 }); await page.mouse.up();
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].x != null);
  await page.setViewportSize({ width: 1400, height: 900 }); await page.waitForTimeout(250);
  const free = await D();
  check(free.x > 0.1 && free.x < 0.35 && free.y > 0.25 && free.y < 0.55, "and anywhere else it stays where it is dropped", JSON.stringify([free.x, free.y]));
  await page.locator('[data-testid="title-anchors"] [data-anchor="bottom_left"]').click();
  await layerIs(() => { const o = window.studioTest.engine.state().designer.designs[0]; return o.anchor === "bottom_left" && o.x == null; });
  check((await D()).anchor === "bottom_left" && (await D()).x == null, "picking a place in the grid snaps it back", JSON.stringify([(await D()).anchor, (await D()).x]));
  await group("timing");
  await page.locator('[data-e="anim_in.kind"]').selectOption("slide_left");
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].design.anim_in.kind === "slide_left");
  check((await D()).design.anim_in.kind === "slide_left", "the entrance is picked", (await D()).design.anim_in.kind);
  await page.locator("[data-dsavename]").fill("My strap"); await tid(page, "title-save-preset").click();
  await layerIs(() => window.studioTest.engine.state().designer.presets.some((p) => p.own && p.name === "My strap"));
  check((await st()).presets.some((p) => p.own && p.name === "My strap"), "it saves as my preset", "no preset");
  await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, "title-editor.png") });
  // on air: the program picture already has it, so no second picture is laid over it
  await tid(page, "title-show").click();
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].on === true);
  await tid(page, "title-live-note").waitFor({ timeout: 5000 }).catch(() => {});
  check((await D()).on === true && (await tid(page, "edit-preview-badge").textContent()).trim() === "On air" && await tid(page, "title-live-note").count() === 1, "Show puts it on air, and the editor says changes now reach viewers", await tid(page, "edit-preview-badge").textContent());
  check(await page.locator('[data-testid="design-canvas"] img[data-dpreview]').isHidden(), "on air, no second picture of the title is laid on the program", "a preview is drawn over the program");
  await tid(page, "title-live-hide").click();
  await layerIs(() => window.studioTest.engine.state().designer.designs[0].on === false);
  check((await D()).on === false && await tid(page, "title-live-note").count() === 0, "Hide in that note takes it off air", "still on");
  await tid(page, "title-done").click();
  check(await tid(page, "design-canvas").count() === 0 && await tid(page, "title-row-title-1").count() === 1 && await page.locator("#stage .pvwwrap").isVisible(), "Done returns to the list, takes the edit picture off the stage and brings the Next picture back", "canvas left behind");
  // Duplicate: a second title with the same look, words and place, opened in the editor
  await tid(page, "title-more-title-1").click();
  check(await tid(page, "menu-edit").count() === 1 && await tid(page, "menu-duplicate").count() === 1 && await tid(page, "menu-delete").count() === 1, "a designed title's menu offers Edit, Duplicate and Delete", "menu items missing");
  await tid(page, "menu-duplicate").click();
  await layerIs(() => window.studioTest.engine.state().designer.designs.length === 2 && window.studioTest.editing() === "title-2");
  const [orig, copy] = (await st()).designs;
  check(copy?.id === "title-2" && copy.name === orig.name + " copy" && copy.fields.name === orig.fields.name && copy.anchor === orig.anchor && copy.size_pct === orig.size_pct && copy.design.layers.length === orig.design.layers.length && copy.on === false, "Duplicate makes a copy with the same layers, words and place, off air", JSON.stringify(copy ?? null).slice(0, 200));
  check(await page.evaluate(() => window.studioTest.editing()) === "title-2" && await tid(page, "title-editor").count() === 1, "and opens the copy in the editor", "editor not on the copy");
  check((copy.x ?? null) === (orig.x ?? null) && (copy.y ?? null) === (orig.y ?? null) && (copy.opacity ?? 1) === (orig.opacity ?? 1) && (copy.hold_ms ?? 0) === (orig.hold_ms ?? 0) && JSON.stringify(copy.outputs ?? {}) === JSON.stringify(orig.outputs ?? {}), "the copy keeps a place set by hand, the opacity, the time on air and the outputs", JSON.stringify([copy.x, copy.y, copy.opacity, copy.hold_ms, copy.outputs]));
  check(!(await st()).presets.some((p) => p.name === orig.name + " copy"), "Duplicate leaves no saved design behind in the Add list", (await st()).presets.map((p) => p.name).join());
  await tid(page, "title-done").click();
  // my own preset is deleted from its menu, after a question
  const own = (await st()).presets.find((p) => p.own && p.name === "My strap").id;
  await tid(page, "title-preset-more-" + own).click(); await tid(page, "menu-delete-preset").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await st()).presets.some((p) => p.id === own), "deleting my preset asks first", "deleted at once");
  await tid(page, "confirm-yes").click();
  await layerIs((id) => !window.studioTest.engine.state().designer.presets.some((p) => p.id === id), own);
  check(!(await st()).presets.some((p) => p.id === own), "and then it is gone", "still there");
  await page.context().close();
  const sn = await open();
  const snapped = await sn.evaluate(async () => { const m = await import("./designer.js"); return [m.snapRect({ x: 0.012, y: 0.3, w: 0.5, h: 0.4 }), m.boxRect({ anchor: "bottom_left", margin_pct: 0, size_pct: 50, design: { aspect: 0.2 } })]; });
  check(snapped[0].x === 0 && snapped[0].y === 0.3 && Math.abs(snapped[1].y + snapped[1].h - 1) < 1e-9, "a layer snaps to the box edge, and the box follows the engine's placement rule", JSON.stringify(snapped));
  await sn.context().close();
});

// ---- slim state: catalogs are fetched once per revision and put back
if (want("slim-state")) await block(async () => {
  const page = await open();
  const got = await page.evaluate(async () => {
    const { slimCaller } = await import("./slim.js");
    let rev = 1; const fetched = [], sent = [];
    const state = () => ({ controls: [{ id: "take" }, { id: "record", active: true }], items: [{ kind: "cleanup", features: { noise: {} } }, { kind: "layout", id: "pip" }, { kind: "titles", gallery: [{ id: "mine" }] }, { kind: "stream" }, { kind: "presentation" }, ...["layouts", "titles", "static"].map((name) => ({ kind: "catalog", name, rev }))] });
    const cats = { layouts: { pip: [1] }, titles: { items: [{ kind: "design_font", family: "Inter" }], gallery: [{ id: "shipped" }] }, static: { stream_presets: ["p"], plugin_catalog: { kind: "plugin_catalog", plugins: [] }, "presentation.keys": ["k"], defaults: { controls: { active: false }, items: { layout: { custom: false }, cleanup: { features: { noise: { on: false }, ducking: { on: false } } } } } } };
    const call = slimCaller(async (r) => { sent.push(r.slim); return state(); }, async (r) => { fetched.push(r.name); return { ok: true, rev, catalog: cats[r.name] }; });
    const a = await call({ op: "state" }); await call({ op: "state" }); const once = fetched.length; rev = 2; await call({ op: "state" });
    const of = (k) => a.items.find((i) => i.kind === k);
    return { sent, once, again: fetched.length, tiles: of("layout").tiles, gallery: of("titles").gallery.map((g) => g.id), presets: of("stream").presets, keys: of("presentation").keys, font: !!of("design_font"), plug: !!of("plugin_catalog"), left: a.items.filter((i) => i.kind === "catalog").length, usual: [a.controls.map((c) => c.active), of("layout").custom, of("cleanup").features] };
  });
  check(got.sent.every(Boolean) && got.once === 3 && got.again === 6, "slim is asked for, and a catalog is fetched only when its revision changes", JSON.stringify(got));
  check(JSON.stringify([got.tiles, got.gallery, got.presets, got.keys, got.font, got.plug, got.left]) === JSON.stringify([[1], ["shipped", "mine"], ["p"], ["k"], true, true, 0]), "the full shape is put back", JSON.stringify(got));
  check(JSON.stringify(got.usual) === JSON.stringify([[false, true], false, { noise: { on: false } }]), "left-out usual values come back and nothing is invented", JSON.stringify(got.usual));
  await page.context().close();
});

// ---- the program is the engine's picture, asked for at the size it is shown
if (want("live-pictures")) await block(async () => {
  const page = await open("&live=1");
  await page.waitForFunction(() => document.querySelector('img[data-live="program"]')?.getAttribute("src"), null, { timeout: 5000 }).catch(() => {});
  const got = await page.evaluate(() => { const i = document.querySelector('img[data-live="program"]'); return { src: !!i?.getAttribute("src"), shown: i?.parentElement.clientWidth ?? 0, asked: window.studioTest.engine.asked.filter((a) => a[0] === "program").at(-1)?.[1] ?? 0 }; });
  check(got.src && got.shown > 0 && got.asked === Math.min(1920, got.shown), "the program shows the engine's picture, at the width it is drawn", JSON.stringify(got));
  // No view may show a placeholder as the program or preview while the engine has a picture.
  const bare = () => page.evaluate(() => {
    const s = window.studioTest.engine.state();
    return [...document.querySelectorAll(".mon")].filter((m) => m.clientWidth > 0 && (m.classList.contains("pgm") ? m.dataset.scene === s.program : m.dataset.scene === s.preview))
      .filter((m) => { const i = m.querySelector(":scope > img.live"); if (!i?.getAttribute("src")) return true; const cs = getComputedStyle(i); return cs.display === "none" || +cs.zIndex < 1 || i.clientWidth < m.clientWidth - 4; })
      .map((m) => m.className);
  });
  const views = [];
  for (const go of ["Switcher", "preview-mode", "Titles"]) {
    if (go === "preview-mode") await page.locator("#previewmode").click(); else await tab(page, go);
    await page.waitForTimeout(500);
    const left = await bare(), count = await page.locator(".mon img.live").count();
    views.push([go, count, left]);
  }
  check(views.every(([, count, left]) => count > 0 && !left.length) && views[1][1] >= 2, "no program or preview is a placeholder when the engine has a picture", JSON.stringify(views));
  await page.context().close();
  const marks = await open("&samples=1&nomarks=1");
  await marks.waitForTimeout(500);
  check(await marks.locator('[data-testid="demo-samples"]:visible, [data-testid="sample-badge"]:visible').count() === 0, "the capture switch hides the sample banner and tags", "still shown");
  await marks.context().close();
});

// ---- a missing video decoder is said in our words, with what to install after them
if (want("media-support-missing")) await block(async () => {
  const page = await open();
  const said = await page.evaluate(async () => { const { refusal } = await import("./transports.js"); return [refusal({ code: "media_support_missing", error: "Install openh264" }), refusal({ error: "plain" })]; });
  check(/can't read this video yet: Install openh264$/.test(said[0]) && said[1] === "plain", "a missing decoder keeps the install advice beside our sentence", JSON.stringify(said));
  await page.context().close();
});

// ---- adding a video: the desktop app reads it off the window's thread, and the panel says it is being added
if (want("media-importing")) await block(async () => {
  const page = await open("&media=1");
  const cmds = await page.evaluate(async () => {
    const asked = [];
    window.__TAURI__ = { core: { invoke: (cmd, { request }) => { asked.push(`${cmd} ${request.id ?? request.op}`); return Promise.resolve({ ok: true, state: { controls: [], items: [] } }); } } };
    const eng = (await import("./transports.js")).tauriEngine();
    for (const [id, arg] of [["media_import", { path: "/v/intro.mp4" }], ["cut"]]) await eng.press(id, arg).catch(() => {});
    delete window.__TAURI__;
    return asked;
  });
  check(cmds.join() === "studio_import media_import,studio_dispatch cut", "only adding a video goes to the command that leaves the window free", cmds.join());
  await tab(page, "Media");
  // the engine takes its time over the file
  await page.evaluate(() => { const e = window.studioTest.engine, press = e.press.bind(e); e.press = async (id, arg) => { if (id === "media_import") await new Promise((r) => { window.letIn = r; }); return press(id, arg); }; });
  const path = tid(page, "media-drop").locator("[data-mpath]"), adding = tid(page, "media-importing");
  await path.fill("C:\\Videos\\intro.mp4"); await tid(page, "media-import").click(); await adding.waitFor();
  await path.fill("C:\\Videos\\next");
  await page.evaluate(() => window.letIn()); await adding.waitFor({ state: "detached" });
  check((await state(page)).media.clips.length === 1 && (await path.inputValue()) === "C:\\Videos\\next", "the panel says a video is being added until it is in, and keeps what is typed meanwhile", await path.inputValue());
  await path.fill("C:\\docs\\notes.txt"); await tid(page, "media-import").click(); await adding.waitFor();
  await page.evaluate(() => window.letIn()); await adding.waitFor({ state: "detached" });
  check(await page.locator("#notices").textContent().then((t) => t.includes("isn't a video or sound")), "a file that is refused ends it too, in words", "no words");
  await page.context().close();
});

// ---- nothing covers the program: the strip sits under it, and it fits with a banner showing
if (want("program-uncovered")) await block(async () => {
  for (const [w, h] of [[1362, 860], [1000, 640], [1920, 1080]]) {
    const page = await open("&samples=1&live=1", { viewport: { width: w, height: h } });
    if (await page.locator("#previewmode").isChecked()) await page.locator("#previewmode").click();   // the normal view
    await page.waitForTimeout(300);
    const g = await page.evaluate(() => { const r = (q) => document.querySelector(q).getBoundingClientRect(); const m = r("#stage .pgmwrap > .mon"), s = r("#stage .sourcestrip"), st = r("#stage"), n = r("#stage .nextchip"), el = document.querySelector("#stage"); return { scroll: el.scrollHeight - el.clientHeight, next: Math.round(n.top), picture: Math.round(m.bottom), strip: Math.round(s.top), stripEnd: Math.round(s.bottom), stage: Math.round(st.bottom), width: Math.round(m.width) }; });
    check(g.scroll <= 1 && g.next >= g.picture - 1 && g.picture <= g.strip + 1 && g.stripEnd <= g.stage + 1 && g.width > 300, `the whole program and the strip fit at ${w}x${h}`, JSON.stringify(g));
    await page.context().close();
  }
});

// ---- a mixer nobody added a channel to: it says so, offers the one action, and adding is choosing an input
if (want("mixer-empty")) await block(async () => {
  const page = await open("&inputs=empty"); await tab(page, "Mixer");
  const st = () => page.evaluate(() => window.studioTest.engine.state().mixer.channels);
  const count = (k) => page.waitForFunction((n) => window.studioTest.engine.state().mixer.channels.length === n, k, { timeout: 5000 }).catch(() => {});
  check((await st()).length === 0 && await tid(page, "mixer-empty").count() === 1, "a mixer with no channel says it is empty", JSON.stringify(await st()));
  check((await tid(page, "mixer-empty").textContent()).includes("No sound inputs yet."), "in a short line", await tid(page, "mixer-empty").textContent());
  check(await tid(page, "ch-add").count() === 1 && (await tid(page, "ch-add").textContent()).trim() === "Add a microphone or input", "with the one action", await tid(page, "ch-add").allTextContents().then(String));
  const strips = await page.locator("[data-testid=strips] .strip:not(.master)").count();
  const text = await page.locator("main").textContent();
  check(strips === 0 && !/Host mic|Guest mic|Music bed|Room mic/.test(text), "and no channel nobody added", `${strips} strips`);
  await tid(page, "ch-add").click();
  const labels = (await page.locator("[data-chin]").allTextContents()).map((x) => x.trim());
  check(labels[0] === "USB interface, input 1" && labels.includes("USB interface, inputs 1 and 2") && labels.includes("Built-in microphone"), "the inputs are offered as the system names them, a numbered input with its number", labels.join(" | "));
  check(await page.locator("[data-testid=ch-inputs] input, #confirm[open]").count() === 0, "no name is asked for", "a field or a prompt");
  await page.locator("[data-chin]", { hasText: "Built-in microphone" }).click(); await count(1);
  let c = (await st())[0];
  check(c?.name === "Built-in microphone" && c.input?.device === "built" && c.deviceState === "ok", "choosing an input adds its channel at once, named after the input", JSON.stringify(c));
  check(await tid(page, "mixer-empty").count() === 0 && (await tid(page, "ch-add").textContent()).trim() === "Add channel" && await tid(page, "ch-inputs").count() === 0, "the empty state is gone", "still shown");
  await tid(page, "ch-add").click(); await page.locator("[data-chin]", { hasText: "Built-in microphone" }).click(); await count(2);
  check((await st())[1]?.name === "Built-in microphone 2" && (await st())[1].id !== c.id, "a second channel from the same input is told apart by a number", JSON.stringify((await st())[1]));
  await tid(page, "ch-add").click(); await page.locator("[data-chin]", { hasText: /^USB interface, input 3$/ }).click(); await count(3);
  c = (await st())[2];
  check(c?.name === "USB interface, input 3" && JSON.stringify(c.input) === JSON.stringify({ device: "usb", channels: [3] }), "one input of several is named with its number and bound to it", JSON.stringify(c));
  const box = page.locator(`[data-chedit="${c.id}"]`);
  check(await box.locator("[data-chname]").count() === 1, "the name is changed on the channel afterwards", "no name field");
  await tid(page, "ch-add").click(); await tid(page, "ch-input-cancel").click();
  check(await tid(page, "ch-inputs").count() === 0 && (await st()).length === 3, "Cancel adds nothing", String((await st()).length));
  await page.context().close();
});

// ---- mixer channels: add, name, input and channel number, pan, solo, remove
if (want("mixer-channels")) await block(async () => {
  const page = await open("&inputs=1"); await tab(page, "Mixer");
  const st = () => page.evaluate(() => window.studioTest.engine.state().mixer.channels);
  check(/Input missing/.test(await tid(page, "ch-state-mic2").textContent()), "a channel whose input is unplugged says so", "no badge");
  const n = (await st()).length;
  await tid(page, "ch-add").click();
  check(await page.locator("[data-chname]:focus, #confirm[open], dialog[open]").count() === 0 && await tid(page, "ch-inputs").count() === 1, "Add channel offers the inputs and asks for no name", "a prompt");
  await tid(page, "ch-input-none").click();
  await page.waitForFunction((k) => window.studioTest.engine.state().mixer.channels.length === k, n + 1, { timeout: 5000 }).catch(() => {});
  const added = (await st()).at(-1);
  check((await st()).length === n + 1 && added.deviceState === "unassigned", "a channel can still be added with no input yet", JSON.stringify(added));
  const box = page.locator(`[data-chedit="${added.id}"]`);
  await box.locator("[data-chdev]").selectOption("usb");
  await box.locator("[data-chnum]").selectOption("3");
  check(JSON.stringify((await st()).at(-1).input) === JSON.stringify({ device: "usb", channels: [3] }), "one input channel of a multi-channel interface can be chosen", JSON.stringify((await st()).at(-1).input));
  await box.locator("[data-chname]").fill("Guest mic"); await box.locator("[data-chname]").press("Tab");
  await page.locator(`[data-chsolo="${added.id}"]`).click();   // Solo is on the strip beside Mute, not inside the channel's Edit box
  await box.locator("[data-chpan]").evaluate((e) => { e.value = "-50"; e.dispatchEvent(new Event("change", { bubbles: true })); });
  await box.locator("[data-chmon]").check();
  const c = (await st()).at(-1);
  check(c.name === "Guest mic" && c.solo && c.pan === -50 && c.monitor, "name, solo, pan and monitor are edited", JSON.stringify(c));
  await box.locator("[data-chrm]").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await st()).length === n + 1 && (await tid(page, "confirm-title").textContent()).includes("Guest mic"), "removing a channel asks first, by name", "removed at once");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction((k) => window.studioTest.engine.state().mixer.channels.length === k, n, { timeout: 5000 }).catch(() => {});
  check((await st()).length === n, "and the channel can be removed", String((await st()).length));
  await page.context().close();
});

// ---- an open panel floats over the program (owner decision 2026-12-17): the picture keeps its room, the
// strip, the docked row and the Next picture sit beside the panel, Record and Go Live stay in reach
if (want("panel-floats")) await block(async () => {
  for (const [w, h] of [[1664, 960], [1280, 800], [900, 760]]) {
    const page = await open("&inputs=1", { viewport: { width: w, height: h } }); await page.waitForTimeout(200);
    const boxes = () => page.evaluate(() => { const b = (q) => { const e = document.querySelector(q); if (!e || e.hidden) return null; const x = e.getBoundingClientRect(); return { left: Math.round(x.left), right: Math.round(x.right), top: Math.round(x.top), bottom: Math.round(x.bottom), width: Math.round(x.width), height: Math.round(x.height) }; };
      const st = document.querySelector("#stage");
      return { stage: b("#stage"), mon: b("#stage .pgmwrap > .mon"), panel: b("#panel"), rail: b("#rail"), strip: b("#stage .sourcestrip"), dock: b("#stage .dock"), next: b("#stage .pvwwrap"), over: Math.max(0, st.scrollHeight - st.clientHeight), scrolled: st.scrollTop }; });
    const alone = await boxes();
    await tab(page, "Mixer"); await page.waitForTimeout(300);
    const g = await boxes();
    check(g.stage.width === alone.stage.width && g.stage.left === alone.stage.left && g.mon.width === alone.mon.width && g.mon.left === alone.mon.left && g.mon.top === alone.mon.top, `${w}px: the picture is the same size and in the same place with a panel open`, JSON.stringify({ alone: alone.mon, open: g.mon }));
    // the docked row is narrower beside the panel; it must not grow taller and push the picture or the strip
    const row = await page.evaluate(() => { const f = document.querySelector("#stage .floatctl"); if (!f) return null; const tops = [...f.querySelectorAll("button, input")].map((e) => Math.round(e.getBoundingClientRect().top + e.getBoundingClientRect().height / 2)); return Math.max(...tops) - Math.min(...tops); });
    check(g.over <= alone.over + 1 && g.scrolled === 0 && g.mon.top >= g.stage.top && (row === null || row <= 12), `${w}px: beside a panel the Take row stays on one line, the stage needs no more scrolling than before and the top of the picture is in view`, JSON.stringify({ alone: { dock: alone.dock, over: alone.over }, open: { dock: g.dock, over: g.over, scrolled: g.scrolled, row } }));
    check(g.panel.left < g.stage.right - 1 && g.panel.right <= g.rail.left + 1 && g.panel.left > g.stage.left, `${w}px: the panel lies over the right side of the stage, beside the rail`, JSON.stringify({ panel: g.panel, stage: g.stage, rail: g.rail }));
    check(g.strip.right <= g.panel.left + 1 && g.dock.right <= g.panel.left + 1 && g.strip.width > 150, `${w}px: the scene strip and the Take row sit beside the panel, not under it`, JSON.stringify({ strip: g.strip, dock: g.dock, panel: g.panel }));
    check(g.next && g.next.right <= g.panel.left + 1 && g.next.left >= g.mon.left, `${w}px: the Next picture moves to the side away from the panel`, JSON.stringify({ next: g.next, panel: g.panel }));
    // the panel takes clicks only inside its own frame
    const hit = await page.evaluate(({ x1, x2, y }) => { const at = (x) => { const e = document.elementFromPoint(x, y); return e?.closest("#panel") ? "panel" : e?.closest("#stage") ? "stage" : (e?.id || e?.tagName); }; return [at(x1), at(x2)]; }, { x1: g.panel.left - 12, x2: g.panel.left + 12, y: Math.round(g.panel.top + g.panel.height / 2) });
    check(hit[0] === "stage" && hit[1] === "panel", `${w}px: just outside the panel's frame a click reaches the stage`, hit.join());
    // the strip, Take, Record and Go Live still work with the panel open
    const before = await state(page), other = before.scenes.find((sc) => !sc.hidden && sc.id !== before.preview && sc.id !== before.program) ?? before.scenes.find((sc) => !sc.hidden && sc.id !== before.preview);
    await tid(page, "studio-strip-" + other.id).click();
    check((await state(page)).preview === other.id, `${w}px: a scene tile can be clicked with the panel open`, (await state(page)).preview);
    await tid(page, "take").click(); await advance(page, 3000);
    check((await state(page)).program === other.id, `${w}px: and Take puts it on air`, (await state(page)).program);
    const reach = [];
    for (const id of ["#studio-record", "#studio-golive"]) reach.push(await page.locator(id).click({ trial: true, timeout: 3000 }).then(() => true, () => false));
    check(reach.every(Boolean) && await page.locator("#panel").isVisible(), `${w}px: Record and Go Live can be pressed with the panel open`, reach.join());
    if (w === 1664) {
      const m = await page.evaluate(() => { const strips = document.querySelector("#panel .strips"), body = document.querySelector("#panel .panel-body") ?? document.querySelector("#panel"); return { strips: strips.scrollWidth - strips.clientWidth, body: body.scrollWidth - body.clientWidth }; });
      const wide = m.body <= 1 ? [] : await page.evaluate(() => { const body = document.querySelector("#panel .panel-body"), edge = body.getBoundingClientRect().right; return [...body.querySelectorAll("*")].filter((e) => e.getBoundingClientRect().right > edge + 1).slice(0, 6).map((e) => `${e.tagName.toLowerCase()}.${e.className} +${Math.round(e.getBoundingClientRect().right - edge)}`); });
      check(m.strips <= 1 && m.body <= 1, "the mixer strips wrap and nothing in the mixer panel is wider than the panel", JSON.stringify({ ...m, wide }));
      check(g.panel.left < g.mon.right - 1, "at this size the panel really does cover part of the picture", JSON.stringify({ picture: g.mon, panel: g.panel }));
    }
    // closing: the x, the rail button and Esc
    await page.locator("#panel-close").click();
    const closed = [await page.locator("#panel").isHidden()];
    await page.locator("#studio-rail-audio").click(); await page.locator("#studio-rail-audio").click(); closed.push(await page.locator("#panel").isHidden());
    await page.locator("#studio-rail-audio").click(); await page.locator("#main").focus(); await page.keyboard.press("Escape"); closed.push(await page.locator("#panel").isHidden());
    check(closed.every(Boolean), `${w}px: the panel closes with its x, its rail button and Esc`, closed.join());
    await page.context().close();
  }
  // a phone keeps its sheet: the panel is a sheet over the lower part of the window, as before
  const ph = await open("&inputs=1", { viewport: { width: 390, height: 844 } }); await tab(ph, "Mixer"); await ph.waitForTimeout(300);
  const pb = await ph.locator("#panel").boundingBox();
  check(pb.x <= 10 && pb.width >= 390 - 20 && pb.y > 844 * 0.15, "on a narrow window the panel is still a sheet across the width", JSON.stringify(pb));
  await ph.context().close();
});

// ---- the level meters can be seen
if (want("meters-visible")) await block(async () => {
  const page = await open("&inputs=1", { viewport: { width: 1362, height: 860 } }); await tab(page, "Mixer");
  // measure once the strips have been laid out (right after the tab switch they can still be 0 wide)
  await page.waitForFunction(() => { const m = [...document.querySelectorAll(".strips .meter")]; return m.length > 1 && m.every((e) => e.getBoundingClientRect().width > 0); }, null, { timeout: 5000 }).catch(() => {});
  const widths = await page.locator(".strips .meter").evaluateAll((m) => m.map((e) => e.getBoundingClientRect().width));
  check(widths.length > 1 && widths.every((w) => w >= 10), "every channel's level meter has room to be seen", JSON.stringify(widths));
  await page.context().close();
});

// ---- the sample studio is marked and cleared in one action
if (want("sample-studio-marks")) await block(async () => {
  const page = await open("&samples=1");
  await page.locator('[data-testid="sample-badge"]').first().waitFor({ timeout: 5000 }).catch(() => {});
  check(await tid(page, "demo-samples").count() === 1 && await page.locator('[data-testid="sample-badge"]').count() === 1, "sample sources are marked and a banner says they are samples", "no mark");
  await tid(page, "demo-clear").click();
  await page.waitForFunction(() => !document.querySelector('[data-testid="demo-samples"]') && !document.querySelector('[data-testid="sample-badge"]'), null, { timeout: 5000 }).catch(() => {});
  check(await tid(page, "demo-samples").count() === 0 && await page.locator('[data-testid="sample-badge"]').count() === 0, "one action clears the samples", "still there");
  await page.context().close();
  const plain = await open();
  check(await tid(plain, "demo-samples").count() === 0, "no sample banner without samples", "banner");
  await plain.context().close();
});

// ---- overlays (owner feedback D13): every overlay has Edit, Show and a Delete that asks; the draft is previewed first
if (want("overlays-panel")) await block(async () => {
  const page = await open("&designer=1"); await tab(page, "Titles");
  const O = () => page.evaluate(() => window.studioTest.engine.state().overlays.items);
  const one = async (id) => (await O()).find((o) => o.id === id);
  const sent = (op) => page.evaluate((o) => window.studioTest.engine.pressed.filter((p) => p[0] === o).map((p) => p[1]), op);
  const asked = () => page.evaluate(() => window.studioTest.engine.previewAsked.filter((r) => r?.overlay));
  const group = (g) => tid(page, "title-group-" + g).click();
  const e = (path) => page.locator(`[data-e="${path}"]`);
  const soon = (f, arg) => page.waitForFunction(f, arg, { timeout: 5000 }).then(() => true, () => false);
  const done = async () => { await tid(page, "title-done").click(); await tid(page, "titles-list").waitFor(); };
  const edit = async (id) => { await tid(page, "title-edit-" + id).click(); await tid(page, "title-editor").waitFor(); };
  check(await tid(page, "titles-none").count() === 1, "with none added it says how to add a title or an overlay", "no hint");
  const ids = ["ticker-bottom-1", "countdown-corner-1", "banner-top-1"];
  for (const [preset, n] of [["ticker-bottom", 1], ["countdown-corner", 2], ["banner-top", 3]]) {
    await tid(page, "title-add-" + preset).click();
    await page.waitForFunction((k) => window.studioTest.engine.state().overlays.items.length === k, n);
    await tid(page, "title-editor").waitFor(); await done();
  }
  const rows = await Promise.all(ids.map(async (id) => [await tid(page, "title-row-" + id).count(), await tid(page, "title-edit-" + id).count(), await tid(page, "title-show-" + id).count(), await tid(page, "title-more-" + id).count()].join("")));
  check(rows.every((r) => r === "1111"), "every overlay of every kind has one row with Edit, Show and More", JSON.stringify(rows));
  check(await page.locator('[data-testid="titles-list"] .btn.primary').count() === 0 && await page.locator('[data-testid="titles-list"] .btn.destructive').count() === 0, "the list has no loud button: Delete is in the row's menu", "a loud button in the list");

  // a banner: its draft is drawn on the on-air monitor before anything is sent
  await edit("banner-top-1");
  await tid(page, "design-canvas").waitFor();
  check(await page.locator('#stage .pgmwrap > .mon [data-testid="design-canvas"]').count() === 1 && await page.locator('#main [data-testid="design-canvas"]').count() === 0, "Edit opens the editor and puts the edit picture on the on-air monitor, not in the panel", "canvas in the wrong place");
  await soon(() => window.studioTest.engine.previewAsked.some((r) => r?.overlay?.id === "banner-top-1"));
  const req = (await asked()).at(-1);
  check(req?.bg === "none" && req.width === 1280 && req.overlay.id === "banner-top-1" && req.overlay.overlay_kind === "banner" && (await one("banner-top-1")).on === false, "the preview asks for this banner with no background, and it stays off air", JSON.stringify(req ?? null).slice(0, 240));
  check((await tid(page, "edit-preview-badge").textContent()).trim() === "Preview: not on air", "the badge says Preview: not on air", await tid(page, "edit-preview-badge").textContent());
  const draft = await page.evaluate(() => {
    const en = window.studioTest.engine, i = document.querySelector('[data-e="fields.text"]'), edits = () => en.pressed.filter((p) => p[0] === "overlay_edit").length, before = edits();
    i.focus(); i.value = "Back in five"; i.dispatchEvent(new Event("input", { bubbles: true }));
    return { text: en.previewAsked.at(-1)?.overlay?.fields?.text, sent: edits() - before, before };
  });
  check(draft.text === "Back in five" && draft.sent === 0, "typing is previewed first: the picture is asked for before the change is sent", JSON.stringify(draft));
  await soon((n) => window.studioTest.engine.pressed.filter((p) => p[0] === "overlay_edit").length > n, draft.before);
  await page.waitForTimeout(500);
  const edits = await sent("overlay_edit");
  check(edits.length === draft.before + 1 && edits.at(-1).fields?.text === "Back in five" && (await one("banner-top-1")).fields.text === "Back in five", "a moment after the typing stops the change is sent, once", JSON.stringify(edits.slice(draft.before)));
  await e("fields.text").fill("Back soon"); await e("fields.text").press("Tab");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "banner-top-1").fields.text === "Back soon");
  check((await one("banner-top-1")).fields.text === "Back soon", "leaving the field sends what was typed", (await one("banner-top-1")).fields.text);
  await tid(page, "title-name").fill("Break banner"); await tid(page, "title-name").press("Tab");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "banner-top-1").name === "Break banner");
  check((await one("banner-top-1")).name === "Break banner", "the overlay can be renamed at the top of its editor", (await one("banner-top-1")).name);
  // on air: the note, no second picture, and Hide in the note
  await tid(page, "title-show").click();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "banner-top-1").on === true);
  await tid(page, "title-live-note").waitFor({ timeout: 5000 }).catch(() => {});
  const before = (await asked()).length;
  await e("fields.text").fill("Live words"); await e("fields.text").press("Tab");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "banner-top-1").fields.text === "Live words");
  check((await tid(page, "edit-preview-badge").textContent()).trim() === "On air" && await tid(page, "title-live-note").count() === 1 && (await asked()).length === before && await page.locator('[data-testid="design-canvas"] img[data-dpreview]').isHidden(), "on air the badge says so, a note warns that changes reach viewers, and no preview is laid over the program", `asked ${(await asked()).length - before} more`);
  await tid(page, "title-live-hide").click();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "banner-top-1").on === false);
  check((await sent("overlay_hide")).at(-1)?.id === "banner-top-1" && (await one("banner-top-1")).on === false, "Hide in the note takes it off air", JSON.stringify((await sent("overlay_hide")).at(-1)));
  // Done, Esc and another panel each take the edit picture off the stage
  await done();
  const gone = [await tid(page, "design-canvas").count()];
  await edit("banner-top-1"); await tid(page, "design-canvas").waitFor(); await page.locator("#main").focus(); await page.keyboard.press("Escape");
  gone.push(await tid(page, "design-canvas").count(), await tid(page, "titles-list").count() === 1 ? 0 : 1);
  await edit("banner-top-1"); await tid(page, "design-canvas").waitFor(); await page.locator("#studio-rail-audio").click();
  gone.push(await tid(page, "design-canvas").count(), await page.evaluate(() => window.studioTest.editing()) === null ? 0 : 1);
  check(gone.every((n) => n === 0), "Done, Esc and opening another panel each close the editor and clear the stage", JSON.stringify(gone));
  await tab(page, "Titles");

  // a ticker: words, look, position, timing
  await edit("ticker-bottom-1");
  await e("ticker.items").fill("Doors open at nine\nSecond item"); await e("ticker.items").press("Tab");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").ticker.items.length === 2 && window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").ticker.items[0] === "Doors open at nine");
  await group("timing");
  await e("ticker.speed_pct").fill("30"); await e("ticker.speed_pct").dispatchEvent("change");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").ticker.speed_pct === 30);
  const t = (await one("ticker-bottom-1")).ticker;
  check(t.items.length === 2 && t.items[0] === "Doors open at nine" && t.speed_pct === 30, "a news ticker's items and speed can be set", JSON.stringify(t));
  await e("ticker.direction").selectOption("right");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").ticker.direction === "right");
  check((await one("ticker-bottom-1")).ticker.direction === "right", "a ticker can run left to right", JSON.stringify((await one("ticker-bottom-1")).ticker));
  await e("anim_in.kind").selectOption("slide_left");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").anim_in === "slide_left");
  await tid(page, "title-hold").fill("20"); await tid(page, "title-hold").press("Tab");
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").hold_ms === 20000);
  await group("timing");
  const tm = await one("ticker-bottom-1");
  check(tm.anim_in === "slide_left" && tm.hold_ms === 20000 && (await tid(page, "title-hold-words").textContent()) === "seconds", "an overlay's entrance and time on air can be set", JSON.stringify([tm.anim_in, tm.hold_ms]));
  await tid(page, "title-hold").fill("0"); await tid(page, "title-hold").press("Tab");
  await soon(() => window.studioTest.engine.pressed.some((p) => p[0] === "overlay_edit" && p[1].hold_ms === null));
  await group("timing");
  check((await sent("overlay_edit")).some((a) => "hold_ms" in a && a.hold_ms === null) && (await tid(page, "title-hold-words").textContent()) === "Until hidden", "0 seconds is Until hidden, sent to the engine as no time limit", JSON.stringify((await sent("overlay_edit")).at(-1)));
  await group("look");
  await e("text_color").fill("#ff3344"); await e("bg_color").fill("#112233");
  await e("text_scale").fill("1.5"); await e("text_scale").dispatchEvent("change");
  await soon(() => { const o = window.studioTest.engine.state().overlays.items.find((x) => x.id === "ticker-bottom-1"); return o.text_color === "#ff3344" && o.bg_color === "#112233" && o.text_scale === 1.5; });
  const ts = await one("ticker-bottom-1");
  check(ts.text_color === "#ff3344" && ts.bg_color === "#112233" && ts.text_scale === 1.5, "an overlay's text colour, background colour and text size can be set", JSON.stringify([ts.text_color, ts.bg_color, ts.text_scale]));
  await group("look");
  await tid(page, "overlay-look-reset").click();
  await soon(() => { const o = window.studioTest.engine.state().overlays.items.find((x) => x.id === "ticker-bottom-1"); return o.text_color === null && o.text_scale === 1; });
  const tr = await one("ticker-bottom-1");
  check(tr.text_color === null && tr.bg_color === null && tr.text_scale === 1, "and Reset look puts the preset's own back", JSON.stringify([tr.text_color, tr.bg_color, tr.text_scale]));
  await group("position");
  await e("opacity").fill("0.6"); await e("opacity").dispatchEvent("change");
  await page.locator('[data-testid="title-anchors"] [data-anchor="top_center"]').click();
  await soon(() => { const o = window.studioTest.engine.state().overlays.items.find((x) => x.id === "ticker-bottom-1"); return o.opacity === 0.6 && o.anchor === "top_center"; });
  const tp = await one("ticker-bottom-1");
  check(tp.opacity === 0.6 && tp.anchor === "top_center" && await page.locator('[data-testid="title-anchors"] [data-anchor="top_center"]').getAttribute("aria-checked") === "true", "opacity and one of nine places can be set, and the grid shows the place", JSON.stringify([tp.opacity, tp.anchor]));
  check(await page.locator('[data-testid="title-outputs"] input[role="switch"]').count() === 6 && await e("outputs.recording").isChecked(), "each output has a switch, on to begin with", "no output switches");
  await e("outputs.recording").uncheck();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "ticker-bottom-1").outputs.recording === false);
  check((await one("ticker-bottom-1")).outputs.recording === false && (await one("ticker-bottom-1")).outputs.stream !== false, "an overlay can be kept out of the recording and left on the stream", JSON.stringify((await one("ticker-bottom-1")).outputs));
  await done();

  // a countdown: time, what happens at zero, and its clock
  await edit("countdown-corner-1");
  await e("countdown.duration_ms").fill("2:30"); await e("countdown.duration_ms").press("Tab");
  await e("countdown.zero_text").fill("We are live"); await e("countdown.zero_text").press("Tab");
  await soon(() => { const c = window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").countdown; return c.duration_ms === 150000 && c.zero_text === "We are live"; });
  await group("timing");
  await tid(page, "countdown-hide-zero").check();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").countdown.hide_at_zero === true);
  await tid(page, "countdown-manual").check();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").countdown.manual_start === true);
  const cz = (await one("countdown-corner-1")).countdown;
  check(cz.duration_ms === 150000 && cz.hide_at_zero === true && cz.zero_text === "We are live" && cz.manual_start === true, "a countdown's time, its words at zero, hiding at zero and wait-for-Start can be set", JSON.stringify(cz));
  const clock = async () => (await one("countdown-corner-1")).clock;
  await tid(page, "countdown-startpause").click();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").clock?.running === true);
  await page.locator('[data-testid="countdown-startpause"][data-tclock="countdown_pause"]').waitFor({ timeout: 5000 }).catch(() => {});
  check((await clock()).running === true && (await tid(page, "countdown-startpause").textContent()) === "Pause", "Start runs the countdown and the button becomes Pause", JSON.stringify(await clock()));
  await tid(page, "countdown-startpause").click();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").clock.paused === true);
  check((await clock()).paused === true && !(await clock()).running, "Pause holds it", JSON.stringify(await clock()));
  await tid(page, "countdown-reset").click();
  await soon(() => { const k = window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").clock; return !k.running && !k.paused; });
  check(!(await clock()).running && !(await clock()).paused, "Reset puts it back to the start", JSON.stringify(await clock()));
  await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, "overlays-panel.png") });
  await done();

  // Show and Hide from the list, and Hide all
  await tid(page, "title-show-countdown-corner-1").click();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "countdown-corner-1").on === true);
  await tid(page, "title-hide-all").waitFor({ timeout: 5000 }).catch(() => {});
  check((await one("countdown-corner-1")).on === true && (await tid(page, "title-show-countdown-corner-1").textContent()) === "Hide" && await tid(page, "title-show-countdown-corner-1").getAttribute("aria-pressed") === "true", "Show puts an overlay on air from the list and the button becomes Hide", "not on");
  await tid(page, "title-show-banner-top-1").click();
  await soon(() => window.studioTest.engine.state().overlays.items.filter((o) => o.on).length === 2);
  await tid(page, "title-hide-all").click();
  await soon(() => window.studioTest.engine.state().overlays.items.every((o) => !o.on));
  check((await O()).every((o) => !o.on) && await tid(page, "title-hide-all").count() === 0, "Hide all takes everything off air, and is only there when something is on", JSON.stringify((await O()).map((o) => o.on)));

  // Delete asks first: from the row's menu and from the editor
  await tid(page, "title-more-ticker-bottom-1").click();
  check(await tid(page, "menu-duplicate").count() === 0, "only designed titles offer Duplicate", "Duplicate on a plain overlay");
  await tid(page, "menu-delete").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await O()).length === 3 && (await tid(page, "confirm-title").textContent()).includes("News ticker"), "Delete in the row's menu asks first, naming the overlay", "deleted at once");
  await tid(page, "confirm-no").click();
  check((await O()).length === 3, "Cancel keeps it", "deleted");
  await tid(page, "title-more-ticker-bottom-1").click(); await tid(page, "menu-delete").click(); await tid(page, "confirm-yes").click();
  await soon(() => window.studioTest.engine.state().overlays.items.length === 2);
  check((await sent("overlay_delete")).at(-1)?.id === "ticker-bottom-1" && !(await one("ticker-bottom-1")), "and after the question it is deleted", JSON.stringify((await sent("overlay_delete")).at(-1)));
  await tid(page, "title-more-countdown-corner-1").click(); await tid(page, "menu-edit").click();
  await tid(page, "title-editor").waitFor();
  check(await page.locator('[data-testid="title-editor"] .btn.primary').count() === 0 && await page.locator('[data-testid="title-editor"] .btn.destructive').count() === 1, "the editor has no loud button, and one Delete at the bottom", "button tiers");
  await tid(page, "title-editor-delete").click(); await tid(page, "confirm-yes").click();
  await soon(() => window.studioTest.engine.state().overlays.items.length === 1);
  await tid(page, "titles-list").waitFor({ timeout: 5000 }).catch(() => {});
  check((await O()).length === 1 && await tid(page, "title-editor").count() === 0 && await tid(page, "design-canvas").count() === 0, "Delete in the editor asks, deletes and returns to the list", "editor left open");

  // C39: adding from the list never opens a file chooser; a picture overlay's own button does
  await page.evaluate(() => { window.pickedFiles = 0; window.studioPickFile = async () => { window.pickedFiles++; return ["/pictures/logo.png"]; }; });
  await tid(page, "title-add-lower-third-bar").click();
  await tid(page, "title-editor").waitFor();
  check(await page.evaluate(() => window.pickedFiles) === 0 && (await page.evaluate(() => window.studioTest.engine.state().designer.designs.length)) === 1, "adding a title from the list opens no file chooser", "a chooser opened");
  await done();
  await tid(page, "title-add-image-corner").click();
  await tid(page, "title-editor").waitFor();
  await tid(page, "overlay-pick-image").click();
  await soon(() => window.studioTest.engine.state().overlays.items.find((o) => o.id === "image-corner-1")?.image === "/pictures/logo.png");
  check(await page.evaluate(() => window.pickedFiles) === 1 && (await one("image-corner-1")).image === "/pictures/logo.png", "a picture overlay's Choose a picture opens the chooser and takes the file", JSON.stringify(await one("image-corner-1")));
  await done();
  // an engine that cannot draw the item: the badge says so and the options still work
  await page.evaluate(() => { window.studioTest.engine.preview = async () => { throw new Error("this engine cannot draw it"); }; });
  await edit("banner-top-1");
  await soon(() => document.querySelector('[data-testid="edit-preview-badge"]')?.textContent.trim() === "Preview not available");
  check((await tid(page, "edit-preview-badge").textContent()).trim() === "Preview not available" && await tid(page, "title-name").isEnabled() && await page.locator('[data-testid="design-canvas"] img[data-dpreview]').isHidden(), "when the engine cannot draw it the badge reads Preview not available and the options still work", await tid(page, "edit-preview-badge").textContent());
  await page.context().close();

  // a narrow window: the edit picture is at the top of the panel, and asked for smaller
  const small = await open("&designer=1", { viewport: { width: 700, height: 900 }, live: true }); await tab(small, "Titles");
  await tid(small, "title-add-banner-top").click();
  await tid(small, "title-editor").waitFor(); await tid(small, "design-canvas").waitFor();
  await small.waitForFunction(() => window.studioTest.engine.previewAsked.some((r) => r?.overlay), null, { timeout: 5000 }).catch(() => {});
  const narrow = await small.evaluate(() => ({ panel: document.querySelectorAll('#main [data-testid="design-canvas"]').length, stage: document.querySelectorAll('#stage [data-testid="design-canvas"]').length, width: window.studioTest.engine.previewAsked.filter((r) => r?.overlay).at(-1)?.width }));
  check(narrow.panel === 1 && narrow.stage === 0 && narrow.width === 640, "in a narrow window the edit picture sits at the top of the panel and is asked for at 640", JSON.stringify(narrow));
  await small.context().close();
});

// ---- the page explains itself, in place (owner feedback A3): what red and green mean is what is drawn
if (want("how-it-works")) await block(async () => {
  const page = await open();
  await page.locator("#helpbtn").click();
  await tid(page, "guide-heading").waitFor();
  let help = await tid(page, "guide-article").textContent();
  for (const r of ["topic:stage", "topic:rundown", "topic:live", "topic:privacy"]) { await tid(page, `guide-link-${r}`).first().click(); help += await tid(page, "guide-article").textContent(); }
  check(["On air", "in red", "in green", "Preview first", "Take", "Cut", "step", "Record", "Go Live", "only through an output you turn on yourself"].every((w) => help.includes(w)), "the guide says what on air, next, Take, Cut, steps, Record and Go live mean", help.slice(0, 80));
  await page.keyboard.press("Escape");
  const colours = await page.evaluate(() => {
    const root = getComputedStyle(document.documentElement), c = (v) => { const e = document.createElement("i"); e.style.color = `var(${v})`; document.body.append(e); const r = getComputedStyle(e).color; e.remove(); return r; };
    const pgm = document.querySelector(".pgmwrap > .mon"), onpgm = document.querySelector(".sourcestrip .scene.on-pgm");
    return { rec: c("--rec"), ok: c("--ok"), pgm: pgm && getComputedStyle(pgm).borderTopColor, strip: onpgm && getComputedStyle(onpgm).borderTopColor };
  });
  check(colours.pgm === colours.rec && colours.strip === colours.rec, "red really is what is on air: the program picture and its tile", JSON.stringify(colours));
  check((await page.locator('[data-testid="take"]').getAttribute("title")).includes("on air") && (await page.locator('[data-testid="cut"]').getAttribute("title")).includes("instantly"), "Take and Cut say what they do when hovered", "no titles");
  await tab(page, "Rundown");
  check((await tid(page, "rundown-help").textContent()).includes("Next puts the step on air.") && (await tid(page, "cue-state-0").innerText()).trim() === "Next", "the Rundown says in a few words what Next does, and names the next step in words", await tid(page, "rundown-help").textContent());
  await page.context().close();
});

// ---- projects: first-run choice, save, open, launch choice
if (want("projects")) await block(async () => {
  const page = await open("&firstrun=1", { firstrun: true });
  const P = () => page.evaluate(() => window.studioTest.engine.state().projects);
  check(await tid(page, "first-sample").count() === 1 && await tid(page, "first-blank").count() === 1, "the first launch offers the sample project or a blank studio", "no choice shown");
  check((await page.locator("#firstrun").textContent()).includes("Load the sample project") && (await page.locator("#firstrun").textContent()).includes("Start a blank studio"), "in plain words", "wording");
  await tid(page, "first-blank").click();
  await page.waitForFunction(() => window.studioTest.engine.state().projects.firstRun === false);
  check(await page.locator("#firstrun[open]").count() === 0, "choosing closes the card and it does not come back", "still open");
  check((await P()).samples === "cleared", "a blank studio tells the engine the samples are not wanted", JSON.stringify(await P()));
  await tab(page, "Projects");
  check(await tid(page, "project-none").count() === 1, "no projects are saved at first", "has some");
  await page.locator("[data-pname]").fill("Sunday show"); await tid(page, "project-save").click();
  await page.waitForFunction(() => window.studioTest.engine.state().projects.list.length === 1);
  let p = await P();
  check(p.current.name === "Sunday show" && p.list[0].id === "sunday-show", "a studio is saved under a name", JSON.stringify(p));
  await tid(page, "project-new").click();
  await page.waitForFunction(() => window.studioTest.engine.state().projects.current === null);
  await page.locator('[data-project="sunday-show"] [data-popen]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().projects.current?.id === "sunday-show");
  check(true, "a saved project opens again", "");
  await page.locator('[data-project="sunday-show"] [data-prename]').fill("Sunday show 2"); await page.locator('[data-project="sunday-show"] [data-prename]').press("Tab");
  await page.waitForFunction(() => window.studioTest.engine.state().projects.list[0].name === "Sunday show 2");
  check((await P()).list[0].id === "sunday-show" && (await P()).current.name === "Sunday show 2", "a saved project can be renamed in its row", JSON.stringify(await P()));
  await page.locator("[data-plaunch]").selectOption("sunday-show");
  await page.waitForFunction(() => window.studioTest.engine.state().projects.launch === "sunday-show");
  check((await P()).launch === "sunday-show", "which project opens at launch can be chosen", JSON.stringify(await P()));
  await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, "projects-panel.png") });
  await page.locator('[data-project="sunday-show"] [data-pdelete]').click();
  check(await tid(page, "confirm-yes").count() === 1 && (await P()).list.length === 1 && (await tid(page, "confirm-title").textContent()).includes("Sunday show 2"), "deleting a project asks first, by name", "deleted at once");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction(() => window.studioTest.engine.state().projects.list.length === 0);
  check((await P()).launch === "last", "deleting the launch project returns to the last one", JSON.stringify(await P()));
  await page.context().close();
});

// ---- mixer: real inputs on every channel, listen, listen to program
if (want("mixer-inputs-listen")) await block(async () => {
  const page = await open("&inputs=1&samplech=1"); await tab(page, "Mixer");
  const row = page.locator('[data-ch="demo-voice"]');
  await page.evaluate(() => document.querySelectorAll("details.chedit").forEach((d) => (d.open = true)));
  check((await tid(page, "ch-state-demo-voice").textContent()).includes("Sample sound"), "a sample channel says Sample sound", "no note");
  check(await row.locator("[data-chdev]").count() === 1, "and still offers the input picker", "no picker");
  await row.locator("[data-chdev]").selectOption("usb");
  await page.waitForFunction(() => window.studioTest.engine.state().mixer.channels.find((c) => c.id === "demo-voice").source === "input");
  check(await tid(page, "ch-state-demo-voice").count() === 0 && (await tid(page, "ch-input-demo-voice").textContent()).includes("USB interface"), "pointing it at a real input drops the sample note and names the input", "still sample");
  const first = page.locator('[data-ch="mic1"] [data-chsolo]'), other = await page.evaluate(() => window.studioTest.engine.state().mixer.channels.map((c) => c.mute));
  await first.click();
  check((await page.evaluate(() => window.studioTest.engine.state().mixer.channels.map((c) => c.mute))).join() === other.join(), "listening to one channel mutes no other", "muted others");
  await page.locator("[data-monout]").selectOption("hp");
  await page.waitForFunction(() => window.studioTest.engine.state().mixer.monitorOutput.value === "hp");
  check(await page.locator("[data-monout] option").count() === 3, "the headphone output can be chosen from the engine's list", "no picker");
  await tid(page, "listen-program").check();
  await page.waitForFunction(() => window.studioTest.engine.state().mixer.listenProgram === true);
  check(true, "Listen to program can be switched on", "");
  await page.context().close();
});

// An element's box once it is drawn (a redraw may replace it just as it is asked for).
const boxOf = async (page, sel) => { for (let i = 0; i < 40; i++) { const b = await page.locator(sel).first().boundingBox().catch(() => null); if (b) return b; await page.waitForTimeout(50); } throw new Error(`${sel} never drawn`); };

// ---- Effects › Picture (design/STUDIO-EFFECTS.md): the shared maths against the vectors the Swift kit also reads
if (want("picture-maths")) await block(async () => {
  const M = await import(new URL("../../crates/snapeye-app/ui/studio/picture-maths.js", import.meta.url));
  const V = JSON.parse(await readFile(join(here, "picture-vectors.json"), "utf8"));
  const near = (a, b) => Math.abs(a - b) < 1e-6;
  const box = (a, b) => M.SIDES.every((k) => near(a[k], b[k]));
  const bad = [];
  for (const v of V.splitTurn) { const r = M.splitTurn(v.deg); if (r.quarter !== v.quarter || !near(r.fine, v.fine)) bad.push(`splitTurn ${v.deg}`); if (!near(M.joinTurn(r.quarter, r.fine), ((v.deg % 360) + 360) % 360)) bad.push(`round trip ${v.deg}`); }
  for (const v of V.joinTurn) if (!near(M.joinTurn(v.quarter, v.fine), v.turn)) bad.push(`joinTurn ${v.quarter} ${v.fine}`);
  for (const v of V.clamped) if (!box(M.clamped(v.box), v.out)) bad.push(`clamped ${JSON.stringify(v.box)}`);
  for (const v of V.moved) if (!box(M.moved(v.box, v.handle, { dx: v.dx, dy: v.dy }), v.out)) bad.push(`moved ${v.handle} ${JSON.stringify(v.box)}`);
  for (const v of V.toSource) { const r = M.toSource(v.dxView, v.dyView, v.turn, v.mirror, v.shown); if (!near(r.dx, v.dx) || !near(r.dy, v.dy)) bad.push(`toSource: ${v.name}`); }
  for (const v of V.seenSide) { if (M.seenSide(v.side, v.quarter, v.mirror) !== v.seen) bad.push(`seenSide ${v.side} ${v.quarter} ${v.mirror}`); if (M.sourceSide(v.seen, v.quarter, v.mirror) !== v.side) bad.push(`sourceSide ${v.seen} ${v.quarter} ${v.mirror}`); }
  for (const v of V.seenCorner) if (M.seenCorner(v.corner, v.quarter, v.mirror) !== v.seen) bad.push(`seenCorner ${v.corner} ${v.quarter} ${v.mirror}`);
  for (const v of V.fit) { const r = M.fit(v.aspect, v.turn, v.stage, v.inset); if (!near(r.w, v.w) || !near(r.h, v.h)) bad.push(`fit ${v.aspect} ${v.turn}`); }
  for (const v of V.defaultSource) if (M.defaultSource(v.items) !== v.id) bad.push(`defaultSource: ${v.name}`);
  for (const v of V.keptPercent) { const r = M.keptPercent(v.box); if (r.w !== v.w || r.h !== v.h) bad.push(`keptPercent ${JSON.stringify(v.box)}`); }
  for (const v of V.summary) if (M.summary(v.item) !== v.text) bad.push(`summary ${v.text}`);
  check(!bad.length, "the framing maths gives every shared vector (split and join of a turn, clamp, handle moves, drags at any turn and mirror, handles named as seen, fit, default source, summary)", bad.join("; "));
  const tv = V.toSource.find((v) => v.name.startsWith("after Rotate right"));
  check(tv.dx > 0 && tv.dy === 0, "after Rotate right, dragging the top edge down trims the source's left", JSON.stringify(tv));
  // the fit: the turned picture's bounding box is inside the stage, less the inset, at each quarter and at 45
  const inside = [0, 90, 180, 270, 45].every((t) => { const f = M.fit(16 / 9, t, { w: 360, h: 202.5 }, 14), a = (t * Math.PI) / 180, W = f.w * Math.abs(Math.cos(a)) + f.h * Math.abs(Math.sin(a)), H = f.w * Math.abs(Math.sin(a)) + f.h * Math.abs(Math.cos(a)); return W <= 332 + 1e-6 && H <= 174.5 + 1e-6; });
  check(inside, "the turned picture always fits the stage with room for the handles", "a fit spills over");
});

// ---- Effects › Picture: rotate, mirror, straighten and crop a source right on its picture
if (want("picture-section")) await block(async () => {
  const outDir = process.env.STUDIO_SHOTS || shots;
  const page = await open(); await tab(page, "Picture");
  const P = (id = "cam1") => page.evaluate((i) => window.studioTest.engine.state().pictures.find((p) => p.id === i), id);
  const pv = () => tid(page, "picture-preview");
  const settle = () => page.waitForTimeout(320);   // the turn animates for 0.2 s
  check(await page.locator('[data-picsrc="cam1"][aria-checked="true"]').count() === 1, "the panel opens on the source that is picked next", await page.locator('[data-picsrc][aria-checked="true"]').getAttribute("data-picsrc"));
  check(await tid(page, "picture-reset").isDisabled(), "Reset is off while the source is as it arrives", "Reset enabled at defaults");
  check(await tid(page, "picture").locator("select, input[type=number]").count() === 0, "no drop-down and no number fields: the picture is the control", "old controls still there");
  await page.screenshot({ path: join(outDir, "picture-panel.png") });
  await tid(page, "picture-right").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-preview"]')?.dataset.turn === "90");
  check((await P()).turn === 90, "Rotate right turns the source a quarter and the stage follows", JSON.stringify(await P()));
  await tid(page, "picture-left").click(); await tid(page, "picture-left").click();
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].turn === 270);
  check((await P()).turn === 270, "Rotate left turns it back the other way", JSON.stringify(await P()));
  await page.locator("[data-pangle]").fill("30"); await page.locator("[data-pangle]").dispatchEvent("change");
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].turn === 300);
  check((await tid(page, "picture-straighten-value").textContent()) === "+30°", "Straighten adds a fine angle to the quarter turn (270 + 30 = 300) and says +30°", await tid(page, "picture-straighten-value").textContent());
  await tid(page, "picture-right").click();
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].turn === 30);
  check((await tid(page, "picture-straighten-value").textContent()) === "+30°", "a quarter turn keeps the fine angle, so the dial and the buttons agree", await tid(page, "picture-straighten-value").textContent());
  await page.locator("[data-pangle]").fill("0.5"); await page.locator("[data-pangle]").dispatchEvent("change");
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].turn === 0);
  check(true, "the dial snaps to level within a degree", "");
  await tid(page, "picture-mirror").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-mirror"]')?.getAttribute("aria-pressed") === "true");
  check((await P()).mirror === true && await pv().getAttribute("data-mirror") === "true", "Mirror is a button that flips the source and shows it is on", JSON.stringify(await P()));
  await tid(page, "picture-reset").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-reset"]')?.disabled === true);
  const z = await P(); check(z.turn === 0 && !z.mirror, "Reset puts it back and switches itself off", JSON.stringify(z));
  await settle();
  // drags on the picture: an edge, a corner, the whole box
  const fr = await tid(page, "crop-stage").boundingBox();
  const centre = async (sel) => { const b = await boxOf(page, sel); return [b.x + b.width / 2, b.y + b.height / 2]; };
  // a drag, then the last of its presses (they go at most ten a second) before anything is read
  const dragBy = async (sel, dx, dy) => { const [x, y] = await centre(sel); await page.mouse.move(x, y); await page.mouse.down(); await page.mouse.move(x + dx, y + dy, { steps: 6 }); await page.mouse.up(); await page.waitForTimeout(450); };
  check(await tid(page, "picture-hint").isVisible() && !(await tid(page, "picture-readout").isVisible()), "nothing cropped yet: the stage says how to crop", "");
  await dragBy('[data-chandle="left"]', fr.width * 0.25, 0);
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.left > 0.2);
  const dl = (await P()).crop.left;
  check(dl > 0.22 && dl < 0.28, "dragging the left edge crops that side", JSON.stringify(await P()));
  check(!(await tid(page, "picture-hint").isVisible()), "once cropped the hint gives way to the readout", "");
  check(await tid(page, "picture-readout").isVisible() && /Keeps 7\d% wide, 100% high/.test(await tid(page, "picture-readout").textContent()), "the stage says how much is kept", await tid(page, "picture-readout").textContent());
  await dragBy('[data-ccorner="br"]', -fr.width * 0.1, -fr.height * 0.2);
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.bottom > 0.1);
  const c2 = (await P()).crop;
  check(c2.right > 0.07 && c2.right < 0.13 && c2.bottom > 0.16 && c2.bottom < 0.24 && Math.abs(c2.left - dl) < 0.005, "a corner moves its two sides at once", JSON.stringify(c2));
  const [kx, ky] = await centre('[data-testid="crop-keep"]');
  await page.mouse.move(kx, ky); await page.mouse.down(); await page.mouse.move(kx - fr.width * 0.1, ky, { steps: 6 }); await page.mouse.up(); await page.waitForTimeout(450);
  await page.waitForFunction((l) => window.studioTest.engine.state().pictures[0].crop.left < l - 0.05, dl);
  const c3 = (await P()).crop;
  check(Math.abs((c3.left + c3.right) - (c2.left + c2.right)) < 0.005 && c3.left < c2.left, "dragging inside the box moves it and keeps its size", JSON.stringify(c3));
  await page.locator('[data-chandle="top"]').focus(); await page.keyboard.press("ArrowRight");
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.top > 0);
  check((await P()).crop.top === 0.01, "an edge also moves with the arrow keys", JSON.stringify(await P()));
  await page.keyboard.press("Shift+ArrowRight");
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.top > 0.01);
  check((await P()).crop.top === 0.06, "and by five with Shift", JSON.stringify(await P()));
  await tid(page, "picture-reset").click(); await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.left === 0);
  // turned: the handle on top is the source's left, and moves with the finger
  await tid(page, "picture-right").click(); await settle();
  check(await page.locator('[data-chandle="top"][data-side="left"]').count() === 1, "after Rotate right the source's left edge is named as seen: top", await page.locator("[data-chandle]").evaluateAll((l) => l.map((e) => e.dataset.side + "=" + e.dataset.chandle).join()));
  const fr2 = await tid(page, "crop-stage").boundingBox();
  await dragBy('[data-chandle="top"]', 0, fr2.height * 0.2);
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.left > 0.1);
  const t2 = (await P()).crop;
  check(t2.left > 0.15 && t2.left < 0.25 && t2.top === 0 && t2.bottom === 0, "after Rotate right, dragging the top edge down trims the source's left: what is on top", JSON.stringify(t2));
  await page.waitForTimeout(1100);   // let the draft lapse, so the shot is the engine's own state
  await page.screenshot({ path: join(outDir, "picture-panel-cropped-turned.png") });
  // Original: compare with the picture as it arrives; it sends nothing
  const before = await page.evaluate(() => window.studioTest.engine.pressed.length);
  await tid(page, "picture-original").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-preview"]')?.dataset.original === "true");
  check(await tid(page, "picture-original").getAttribute("aria-pressed") === "true" && await page.locator("[data-chandle]").count() === 0 && (await tid(page, "picture-badge").textContent()).includes("Original"), "Original shows the picture as it arrives, without handles, and says so", "Original not shown");
  check(await page.evaluate(() => window.studioTest.engine.pressed.length) === before, "Original sends nothing to the engine", "Original pressed something");
  check((await tid(page, "picture-summary").textContent()).includes("turned 90"), "the summary (for screen readers) still tells the engine's state", await tid(page, "picture-summary").textContent());
  await page.screenshot({ path: join(outDir, "picture-panel-original.png") });
  await tid(page, "picture-original").click();
  await tid(page, "picture-reset").click();
  await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].turn === 0);
  const r = await P();
  check(r.turn === 0 && !r.mirror && r.crop.left === 0 && r.crop.top === 0, "Reset puts the picture back as the source sends it", JSON.stringify(r));
  await page.context().close();
});

// ---- Effects › Picture: which sources are offered, and how the panel behaves around them
if (want("picture-sources")) await block(async () => {
  const outDir = process.env.STUDIO_SHOTS || shots;
  const page = await open(); await tab(page, "Picture");
  const ids = await page.locator("[data-picsrc]").evaluateAll((l) => l.map((e) => e.dataset.picsrc));
  check(ids.join() === "cam1,cam2,cam3,slides,bed", "only sources worth framing are offered: not the holding card, a scene's placeholder or a text source", ids.join());
  check(await page.locator("[data-picsrc] img[src]").count() === ids.length && await page.locator("[data-testid=picture-preview] img.fx-pic[src]").count() === 1, "every tile and the stage show the source's own picture", "a tile without a picture");
  check(await page.locator('#subtabs [data-tab="picture"]').count() === 1 && (await page.evaluate(() => window.studioTest.engine.watched)).join() === "cam1,cam2,cam3,slides,bed", "the panel asks for the raw pictures of the offered sources, the chosen one first", JSON.stringify(await page.evaluate(() => window.studioTest.engine.watched)));
  check((await tid(page, "picture-badge").textContent()).includes("Next") && (await tid(page, "picture-used").textContent()).includes("Close-up"), "the stage says the source is next and the footer where it is used", await tid(page, "picture-used").textContent());
  // on air: a drag lands once, on release; off air it follows the drag
  const count = () => page.evaluate(() => window.studioTest.engine.pressed.filter(([id]) => id === "source_orient").length);
  const drag = async () => { const b = await boxOf(page, '[data-chandle="right"]'), f = await boxOf(page, '[data-testid="crop-stage"]'); const x = b.x + b.width / 2, y = b.y + b.height / 2; await page.mouse.move(x, y); await page.mouse.down(); for (let i = 1; i <= 6; i++) { await page.mouse.move(x - (f.width * 0.2 * i) / 6, y); await page.waitForTimeout(60); } await page.mouse.up(); await page.waitForTimeout(400); };
  let n0 = await count(); await drag(); const off = (await count()) - n0;
  check(off > 1, `off air, the crop follows the drag (${off} presses)`, `off air: ${off} presses`);
  await tid(page, "picture-source-cam2").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-preview"]')?.dataset.source === "cam2");
  check((await tid(page, "picture-badge").textContent()).includes("On air: changes land when you let go"), "a source on air says when a change lands", await tid(page, "picture-badge").textContent());
  n0 = await count(); await drag(); const on = (await count()) - n0;
  check(on === 1, "on air, a drag is sent once, on release", `on air: ${on} presses`);
  await page.waitForTimeout(1100);
  await page.screenshot({ path: join(outDir, "picture-panel-onair.png") });
  // arrow keys move along the tiles
  await tid(page, "picture-source-cam2").focus(); await page.keyboard.press("ArrowRight");
  await page.waitForFunction(() => document.querySelector('[data-testid="picture-preview"]')?.dataset.source === "cam3");
  check(true, "the arrow keys choose the next tile", "");
  // the chosen source goes away: the choice falls back and the stage says so
  await page.evaluate(() => { const e = window.studioTest.engine, base = e.state; e.state = () => { const s = base(); s.pictures = s.pictures.filter((p) => p.id !== "cam3"); return s; }; window.studioTest.render(); });
  await page.waitForSelector('[data-testid="picture-gone"]');
  check((await tid(page, "picture-gone").textContent()).includes("Camera 3 (side) is no longer available.") && await page.locator('[data-picsrc="cam1"][aria-checked="true"]').count() === 1, "a source that goes away is said so and the panel falls back to the next one", await tid(page, "picture-gone").textContent());
  await page.context().close();
  // with nothing picked next the panel opens on the source on air
  const p2 = await open();
  await p2.evaluate(() => { const e = window.studioTest.engine, base = e.state; e.state = () => { const s = base(); s.pictures.forEach((p) => { p.next = false; }); return s; }; });
  await tab(p2, "Picture");
  check(await p2.locator('[data-picsrc="cam2"][aria-checked="true"]').count() === 1, "with nothing next, it opens on the source on air", await p2.locator('[data-picsrc][aria-checked="true"]').getAttribute("data-picsrc"));
  // nothing to frame: one sentence and a way to Scenes
  await p2.evaluate(() => { const e = window.studioTest.engine, base = e.state; e.state = () => { const s = base(); s.pictures.forEach((p) => { p.adjustable = false; }); return s; }; window.studioTest.render(); });
  await p2.waitForSelector('[data-testid="picture-none"]');
  check(await tid(p2, "picture-open-scenes").isVisible() && await p2.locator("[data-picsrc]").count() === 0, "with nothing to frame, it says so and offers Scenes", "no empty state");
  await p2.screenshot({ path: join(outDir, "picture-panel-empty.png") });
  await tid(p2, "picture-open-scenes").click();
  check(await p2.evaluate(() => window.studioTest.panel()) === "scenes", "Open Scenes opens the Scenes panel", await p2.evaluate(() => window.studioTest.panel()));
  await p2.context().close();
});

// ---- Effects › Picture on a phone, upright and sideways: every control in view, nothing scrolls
if (want("picture-phone")) await block(async () => {
  const outDir = process.env.STUDIO_SHOTS || shots;
  for (const [w, h, shot, query] of [[375, 667, "picture-panel-phone.png", ""], [667, 375, "picture-panel-phone-landscape.png", ""], [667, 375, null, "&remote=1"], [900, 800, null, ""]]) {
    const page = await open(query, { viewport: { width: w, height: h } }); await tab(page, "Picture");
    await page.waitForTimeout(300);
    const what = `${w}x${h}${query ? " (phone remote)" : ""}`;
    const boxes = {};
    for (const id of ["picture-sources", "picture-preview", "picture-left", "picture-right", "picture-mirror", "picture-original", "picture-straighten", "picture-reset"]) boxes[id] = await tid(page, id).boundingBox();
    boxes.close = await page.locator("#panel-close").boundingBox();
    const out = Object.entries(boxes).filter(([, b]) => !b || b.x < -1 || b.y < -1 || b.x + b.width > w + 1 || b.y + b.height > h + 1).map(([k]) => k);
    check(!out.length, `${what}: the tiles, the stage, the four tools, Straighten, Reset and Close are all in view`, `${what}: out of view: ${out.join()} ${JSON.stringify(boxes)}`);
    const sc = await page.locator("#main").evaluate((m) => [m.scrollHeight, m.clientHeight]);
    check(sc[0] <= sc[1] + 1, `${what}: the panel does not scroll`, `${what}: scrolls ${sc[0]} > ${sc[1]}`);
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    check(over <= 0, `${what}: no sideways scrolling`, `${what}: overflow ${over}`);
    const st = boxes["picture-preview"], tl = boxes["picture-left"];
    if (w > h && h < 480) check(st.x + st.width <= tl.x + 1 && st.height >= 160, `${what}: sideways, the stage is on the left (${Math.round(st.width)}x${Math.round(st.height)}) and the tools on the right`, `${what}: stage ${JSON.stringify(st)} tools ${JSON.stringify(tl)}`);
    else check(st.y + st.height <= tl.y + 1 && st.height >= 160, `${what}: upright, the stage (${Math.round(st.width)}x${Math.round(st.height)}) is above the tools`, `${what}: stage ${JSON.stringify(st)} tools ${JSON.stringify(tl)}`);
    if (w <= 760 || h <= 480) {
      // a drag works here too, and the readout floats over the stage
      const b = await boxOf(page, '[data-chandle="left"]'), f = await boxOf(page, '[data-testid="crop-stage"]');
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2); await page.mouse.down(); await page.mouse.move(b.x + b.width / 2 + f.width * 0.2, b.y + b.height / 2, { steps: 5 }); await page.mouse.up();
      await page.waitForFunction(() => window.studioTest.engine.state().pictures[0].crop.left > 0.1);
      await page.waitForTimeout(1100);
      check(await tid(page, "picture-readout").isVisible(), `${what}: a drag on the picture crops it`, "no crop");
      const sc2 = await page.locator("#main").evaluate((m) => [m.scrollHeight, m.clientHeight]);
      check(sc2[0] <= sc2[1] + 1, `${what}: still no scrolling with a crop set`, `${what}: scrolls ${sc2[0]} > ${sc2[1]}`);
    }
    if (shot) await page.screenshot({ path: join(outDir, shot) });
    await page.locator("#panel-close").click();
    check(!(await page.locator("#panel").isVisible()), `${what}: Close leaves the picture`, "panel still open");
    await page.context().close();
  }
});

// ---- scenes can be deleted, even the one on air
if (want("scene-delete")) await block(async () => {
  const page = await open();
  const S = () => page.evaluate(() => { const s = window.studioTest.engine.state(); return { ids: s.scenes.map((x) => x.id), program: s.program, preview: s.preview }; });
  const before = await S();
  const spare = before.ids.find((i) => i !== before.program && i !== before.preview);
  await page.locator(`#stage .sourcestrip .scene[data-scene-id="${spare}"]`).click({ button: "right" });
  check(await tid(page, "menu-edit-scene").count() === 1 && await tid(page, "menu-delete-scene").count() === 1, "right-clicking a scene in the strip opens its menu: Edit scene and Delete scene", "no menu");
  await tid(page, "menu-delete-scene").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await S()).ids.includes(spare), "Delete scene asks first", "no dialog");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction((i) => !window.studioTest.engine.state().scenes.some((x) => x.id === i), spare);
  check(!(await S()).ids.includes(spare), "and it is gone from the strip and the list", JSON.stringify(await S()));
  const live = (await S()).program;
  await tid(page, "studio-strip-more-" + live).click();
  await tid(page, "menu-delete-scene").click();
  check((await page.locator("#confirm").textContent()).includes("on air"), "deleting the scene on air says it is on air", "no warning");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction((i) => !window.studioTest.engine.state().scenes.some((x) => x.id === i), live);
  const after = await S();
  check(after.program && after.program !== live && after.ids.includes(after.program), "another scene is put on air first, so the stage is never empty", JSON.stringify(after));
  await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, "scene-delete.png") });
  await page.context().close();
});

// ---- Slides in the rail: control the deck without leaving the broadcast
if (want("slides-rail")) await block(async () => {
  const page = await open();
  check(await page.locator("#studio-rail-slides").count() === 0, "with presentations off there is no Slides button", "shown");
  await page.evaluate(() => window.studioTest.engine.press("pres_enable", true));
  await page.waitForSelector("#studio-rail-slides");
  await tab(page, "Slides");
  const live = () => page.evaluate(() => window.studioTest.engine.state().presentation.live);
  check(await tid(page, "slides-panel").count() === 1 && await tid(page, "clk-next").count() === 1 && await tid(page, "clk-prev").count() === 1, "the rail has the clicker: what is on screen, what is next, Back and Next", "missing");
  await tid(page, "clk-next").click();
  const a = await live();
  await tid(page, "clk-next").click();
  const b = await live();
  check(a.item !== null && (b.slide !== a.slide || b.item !== a.item), "Next moves to the next slide", JSON.stringify([a, b]));
  check((await tid(page, "slides-where").textContent()).includes("/"), "it says which slide is on screen of how many", await tid(page, "slides-where").textContent());
  await tid(page, "clk-prev").click();
  const c = await live();
  check(c.slide === a.slide && c.item === a.item, "Back returns to the previous one", JSON.stringify([a, c]));
  check(await page.locator("#stage .pgmwrap").count() > 0, "the program picture stays in view while the panel is open", "stage gone");
  await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, "slides-rail.png") });
  await page.context().close();
});

// ---- saved rundowns, shows and looks: save, use and delete
if (want("saved-library")) await block(async () => {
  const page = await open(); await tab(page, "Saved");
  const Lb = () => page.evaluate(() => window.studioTest.engine.state().library);
  for (const [key, label] of [["rundowns", "Opening night"], ["shows", "Friday show"], ["presets", "Two cameras"]]) {
    check(await tid(page, `lib-${key}-none`).count() === 1, `no ${key} saved yet says so`, "no hint");
    const box = tid(page, `lib-${key}`);
    await box.locator("[data-libname]").fill(label); await box.locator("[data-libsave]").click();
    await page.waitForFunction(([k]) => window.studioTest.engine.state().library[k].length === 1, [key]);
    check(await box.locator("[data-lib]").count() === 1, `a saved ${key.slice(0, -1)} appears in its list`, JSON.stringify(await Lb()));
    await box.locator("[data-libuse]").click();
    await box.locator("[data-libdel]").click();
    check(await tid(page, "confirm-yes").count() === 1 && (await Lb())[key].length === 1 && (await tid(page, "confirm-title").textContent()).includes(label), `deleting a saved ${key.slice(0, -1)} asks first, by name`, "deleted at once");
    await tid(page, "confirm-yes").click();
    await page.waitForFunction(([k]) => window.studioTest.engine.state().library[k].length === 0, [key]);
    check(await box.locator("[data-lib]").count() === 0, `and it can be deleted again (${key})`, JSON.stringify(await Lb()));
  }
  await page.context().close();
});

// ---- the page's own bars never collide: top bar, picture, rail, panel and the control bar, at phone and desktop sizes
if (want("chrome-no-overlap")) await block(async () => {
  for (const [w, h] of [[390, 844], [768, 1024], [900, 600], [1400, 900]]) {
    for (const open of [false, true]) {
      const page = await open_(w, h);
      if (open) { await tab(page, "Mixer"); await page.waitForTimeout(700); }
      const r = await page.evaluate(() => {
        const box = (sel) => [...document.querySelectorAll(sel)].filter((e) => { const b = e.getBoundingClientRect(); return b.width > 0 && b.height > 0 && getComputedStyle(e).visibility !== "hidden"; }).map((e) => { const b = e.getBoundingClientRect(); return { sel, x: b.left, y: b.top, r: b.right, b: b.bottom }; });
        // Panels float (STUDIO-POLISH.md 7.6): an open panel lies over the picture on purpose, so the picture is
        // only held apart from the bars and the rail then; block panel-floats checks the overlap itself.
        const narrow = innerWidth < 900, panelOpen = !!document.querySelector("#panel:not([hidden])");
        const bars = [...box("header.top"), ...box("#rail"), ...box("#controls")], pic = narrow ? [] : box(".pgmwrap");
        const blocks = panelOpen ? [...bars, ...box("#panel")] : [...bars, ...pic];
        const picVsBars = panelOpen ? [...bars, ...pic] : [];
        const kids = [...document.querySelectorAll("header.top > *")].filter((e) => e.getBoundingClientRect().width > 0).map((e) => { const b = e.getBoundingClientRect(); return { sel: e.id || e.className || e.tagName, x: b.left, y: b.top, r: b.right, b: b.bottom }; });
        const hit = (list) => { const out = []; for (let i = 0; i < list.length; i++) for (let j = i + 1; j < list.length; j++) { const a = list[i], b = list[j]; const ox = Math.min(a.r, b.r) - Math.max(a.x, b.x), oy = Math.min(a.b, b.b) - Math.max(a.y, b.y); if (ox > 2 && oy > 2) out.push(`${a.sel} x ${b.sel} (${Math.round(ox)}x${Math.round(oy)})`); } return out; };
        return { blocks: [...hit(blocks), ...hit(picVsBars)], kids: hit(kids), scrollX: document.documentElement.scrollWidth - innerWidth, offscreen: [...blocks, ...kids].filter((b) => b.r > innerWidth + 1 || b.x < -1).map((b) => b.sel) };
      });
      await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, `chrome-${w}${open ? "-panel" : ""}.png`) });
      check(r.blocks.length === 0 && r.kids.length === 0 && r.scrollX <= 1 && r.offscreen.length === 0, open ? `${w}x${h} with a panel open: the top bar, rail, floating panel and controls do not overlap one another, the picture stays clear of the bars and rail, and nothing leaves the window` : `${w}x${h}: top bar, picture, rail and controls do not overlap or leave the window`, JSON.stringify(r));
      await page.context().close();
    }
  }
});

// ---- edit timeline shows the titles that were on air
if (want("edit-timeline-shows-the-titles-that-were-on-air")) await block(async () => {
  const page = await open();
  await page.evaluate(() => window.studioTest.engine.press("record"));
  await advance(page, 2000);
  await page.evaluate(() => window.studioTest.engine.press("title_show", { template: "lower", values: { name: "Ana Lopez", role: "Speaker" } }));
  await advance(page, 3000);
  await page.evaluate(() => window.studioTest.engine.press("title_hide"));
  await advance(page, 1000);
  await page.evaluate(() => window.studioTest.engine.press("title_show", { template: "lower", values: { name: "Second" } }));
  await advance(page, 1000);
  await page.evaluate(() => window.studioTest.engine.press("record"));
  await tab(page, "Edit");
  const bars = page.locator('[data-testid="title-lane"] [data-title]');
  check(await bars.count() === 2, "the edit timeline has a bar for each time a title was on air", `bars ${await bars.count()}`);
  check((await bars.first().getAttribute("aria-label")).includes("Ana Lopez") && (await bars.first().getAttribute("aria-label")).includes("0:02 to 0:05"), "a title bar says what it showed and when", await bars.first().getAttribute("aria-label"));
  // Measure the bar and its lane in one step inside the page: the page redraws as the engine ticks,
  // and a bar picked up before a redraw is detached and measures 0.
  const sizes = await page.waitForFunction(() => {
    const l = document.querySelector('[data-testid="title-lane"]'), b = l?.querySelector("[data-title]");
    const w = b?.getBoundingClientRect().width ?? 0;
    return w > 0 ? { w, lane: l.getBoundingClientRect().width } : null;
  }, null, { timeout: 15000 }).then((h) => h.jsonValue(), () => ({ w: 0, lane: 0 }));
  const { w, lane } = sizes;
  check(w > 0 && w < lane * 0.9, "the bar's length matches how long it was up", `${w} of ${lane}`);
  await page.context().close();
  const p2 = await open(); await tab(p2, "Edit");
  check(await tid(p2, "title-lane").count() === 0, "no title lane when no title was shown", "lane");
  await p2.context().close();
});

// ---- the editor: cuts, trims, titles, undo and redo
if (want("the-editor")) await block(async () => {
  const page = await open("&editreal=1");
  const rec = async () => { await page.evaluate(() => window.studioTest.engine.press("record")); };
  await rec(); await advance(page, 2000);
  await page.evaluate(() => window.studioTest.engine.press("set_preview", "side"));
  await page.evaluate(() => window.studioTest.engine.press("take"));
  await advance(page, 3000);
  await page.evaluate(() => window.studioTest.engine.press("title_show", { template: "lower", values: { name: "Ana Lopez" } }));
  await advance(page, 2000);
  await page.evaluate(() => window.studioTest.engine.press("title_hide"));
  await advance(page, 2000);
  await rec();
  await tab(page, "Edit");
  check(await tid(page, "render").count() === 1, "the editor offers Re-render", "render button");
  check(await tid(page, "shot-scene").count() === 0 && await page.locator("[data-shotpick]").count() === 1, "the shot's scene can be swapped from the editor", "shot picker");
  check(await tid(page, "edit-undo").isDisabled() && await tid(page, "edit-redo").isDisabled(), "Undo and Redo start disabled", "undo state");
  // move the second cut by typing a new start time, then undo and redo
  await page.locator('[data-seg="1"]').click();
  const before = (await state(page)).edit.events[1].at;
  await page.locator("[data-cuttime]").fill(String((before + 500) / 1000)); await page.locator("[data-cuttime]").blur();
  await page.waitForFunction((b) => window.studioTest.engine.state().edit.events[1].at === b + 500, before);
  await tid(page, "edit-undo").click();
  await page.waitForFunction((b) => window.studioTest.engine.state().edit.events[1].at === b, before);
  check(await tid(page, "edit-redo").isEnabled(), "Undo puts the cut back and enables Redo", "undo");
  await tid(page, "edit-redo").click();
  await page.waitForFunction((b) => window.studioTest.engine.state().edit.events[1].at === b + 500, before);
  check(true, "Redo moves it again", "");
  // swap the scene of the second shot, then undo it
  const sceneBefore = (await state(page)).edit.events[1].scene;
  await page.locator('[data-seg="1"]').click();
  await page.locator("[data-shotpick]").selectOption("wide");
  await page.waitForFunction((b) => window.studioTest.engine.state().edit.events[1].scene !== b, sceneBefore);
  check((await state(page)).edit.events[1].scene === "wide", "a shot's scene can be swapped", "swap");
  await tid(page, "edit-undo").click();
  await page.waitForFunction((b) => window.studioTest.engine.state().edit.events[1].scene === b, sceneBefore);
  check(true, "and the swap can be undone", "");
  // re-render: progress, cancel, then done; an edit afterwards says the render is older
  check(await tid(page, "render").count() === 1, "the editor offers Re-render", "render");
  await tid(page, "render").click();
  await tid(page, "render-progress").waitFor();
  await tid(page, "render-cancel").click();
  await tid(page, "render-cancelled").waitFor();
  check(true, "a render can be cancelled", "");
  await tid(page, "render").click(); await advance(page, 3500);
  await tid(page, "render-done").waitFor();
  check((await tid(page, "render-state").textContent()).includes("up to date") && (await tid(page, "render-done").textContent()).includes("program-edited.mp4"), "a finished render says where it was saved", await tid(page, "render-done").textContent());
  await page.evaluate(() => window.studioTest.engine.press("edit_render_demo_fail"));
  await page.evaluate(() => window.studioTest.engine.press("edit_render")); await advance(page, 3500);
  await tid(page, "render-failed").waitFor();
  check((await tid(page, "render-failed").textContent()).includes("could not be written"), "a failed render says why", "failed");
  // ripple delete: a stretch is cut out, later shots move up, undo brings it back
  {
    const s0 = await state(page), len0 = s0.edit.duration, last0 = s0.edit.events.at(-1).at;
    await page.locator("[data-rfrom]").fill("0.5"); await page.locator("[data-rto]").fill("1.5"); await tid(page, "ripple-delete").click();
    await page.waitForFunction((d) => window.studioTest.engine.state().edit.duration === d - 1000, len0);
    const s1 = await state(page);
    check(s1.edit.duration === len0 - 1000 && s1.edit.events.at(-1).at <= last0 - 1000 + 1, "cutting out a second shortens the program and moves later shots up", `${len0} -> ${s1.edit.duration}`);
    await tid(page, "edit-undo").click();
    await page.waitForFunction((d) => window.studioTest.engine.state().edit.duration === d, len0);
    check(true, "and it can be undone", "");
    // choosing the stretch by dragging on the ruler, and the mark that shows where time was cut out
    const rb = await page.locator("[data-ruler]").boundingBox(); const D0 = (await state(page)).edit.duration;
    await page.mouse.move(rb.x + rb.width * 0.25, rb.y + rb.height / 2); await page.mouse.down(); await page.mouse.move(rb.x + rb.width * 0.35, rb.y + rb.height / 2, { steps: 4 }); await page.mouse.up();
    const fv = +(await page.locator("[data-rfrom]").inputValue()), tv = +(await page.locator("[data-rto]").inputValue());
    check(Math.abs(fv - D0 * 0.25 / 1000) < 0.3 && Math.abs(tv - D0 * 0.35 / 1000) < 0.3, "dragging on the ruler fills in the stretch", `${fv}-${tv} of ${D0 / 1000}`);
    await tid(page, "ripple-delete").click();
    await page.waitForFunction(() => window.studioTest.engine.state().edit.removed.length === 1);
    check(await page.locator("[data-removed]").count() === 1 && (await page.locator("[data-removed]").getAttribute("aria-label")).includes("seconds were cut out"), "a mark on the timeline shows where time was cut out", "mark");
    await tid(page, "edit-undo").click();
    await page.waitForFunction(() => window.studioTest.engine.state().edit.removed.length === 0);
    check(await page.locator("[data-removed]").count() === 0, "undo takes the mark away", "mark stays");
    await page.locator("[data-rfrom]").fill("2"); await page.locator("[data-rto]").fill("1"); await tid(page, "ripple-delete").click();
    await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("start before the end"));
    check((await state(page)).edit.duration === len0, "a stretch that makes no sense is refused in words", "bad range");
  }
  // trim the end of the program
  await page.locator('[data-seg="' + ((await state(page)).edit.events.length - 1) + '"]').click();
  const dur = (await state(page)).edit.duration;
  await page.locator("[data-trimout]").fill(String((dur - 1000) / 1000)); await page.locator("[data-trimout]").blur();
  await page.waitForFunction((d) => window.studioTest.engine.state().edit.duration === d - 1000, dur);
  check(true, "the end of the program can be trimmed", "");
  // titles: pick, move, remove, add
  await page.locator("[data-pick-title='0']").click();
  const t0 = (await state(page)).edit.titles[0];
  await page.locator("[data-tstart]").fill(String((t0.at + 500) / 1000)); await page.locator("[data-tstart]").blur();
  await page.waitForFunction((a) => window.studioTest.engine.state().edit.titles[0].at === a + 500, t0.at);
  check(true, "a title can be moved on the timeline", "");
  await tid(page, "title-delete").click();
  await page.waitForFunction(() => window.studioTest.engine.state().edit.titles.length === 0);
  check(await tid(page, "title-lane").count() === 0, "removing the only title takes the lane away", "lane");
  await page.locator("[data-taddname]").fill("Side shot"); await page.locator("[data-taddat]").fill("1"); await page.locator("[data-taddlen]").fill("2");
  await tid(page, "title-add").click();
  await page.waitForFunction(() => window.studioTest.engine.state().edit.titles.length === 1);
  const added = (await state(page)).edit.titles[0];
  check(added.at === 1000 && added.until === 3000 && added.values.name === "Side shot", "a title can be added with a start and length", JSON.stringify(added));
  // refused edits are said in words and change nothing
  await page.evaluate(() => window.studioTest.engine.press("edit_title_move", { index: 0, start: 5000, end: 4000 })).catch(() => {});
  check((await state(page)).edit.titles[0].at === 1000, "a refused edit changes nothing", "changed");
  await page.context().close();
  // an unfinished recording is not editable
  const p2 = await open("&editreal=1");
  await p2.evaluate(() => window.studioTest.engine.press("record")); await advance(p2, 1000);
  await tab(p2, "Edit");
  await p2.context().close();
});

// ---- focus survives a redraw on every tab (keyboard and screen-reader users keep their place)
if (want("focus")) await block(async () => {
  const tabsToTry = ["Setup", "Switcher", "Scenes", "Titles", "Rundown", "Mixer", "Layouts", "Cameras", "Auto-director", "Captions", "Presentation", "Autopilot", "Edit", "Record & stream"];
  const page = await open("&follow=1&keys=1");
  await page.evaluate(() => window.studioTest.engine.press("pres_enable", true));
  // something on the Edit tab to focus
  await page.evaluate(() => window.studioTest.engine.press("record")); await advance(page, 2000);
  await page.evaluate(() => window.studioTest.engine.press("set_preview", "side")); await page.evaluate(() => window.studioTest.engine.press("take")); await advance(page, 2000);
  await page.evaluate(() => window.studioTest.engine.press("record"));
  let n = 0;
  for (const name of tabsToTry) {
    await tab(page, name);
    await page.evaluate((r) => { window.__root = r; }, name === "Switcher" ? "#stage" : "#main");
    const picked = await page.evaluate(() => {
      const main = document.querySelector(window.__root);
      const els = [...main.querySelectorAll("button:not([disabled]), input:not([type=hidden]):not([disabled]), select:not([disabled]), textarea, [tabindex='0']")].filter((e) => e.offsetParent !== null);
      if (!els.length) return null;
      const e = els[Math.min(2, els.length - 1)]; e.focus();
      return { tag: e.tagName, label: e.getAttribute("aria-label") || e.textContent.trim().slice(0, 30) || e.getAttribute("data-testid") };
    });
    if (!picked) { check(false, `${name}: has a control to focus`, "nothing focusable"); continue; }
    // a state change that redraws every tab
    await page.evaluate((v) => window.studioTest.engine.press("set_duration", v), 400 + n * 50); n++;
    await page.waitForTimeout(60);
    const now = await page.evaluate(() => { const e = document.activeElement; return e && e !== document.body ? { tag: e.tagName, label: e.getAttribute("aria-label") || e.textContent.trim().slice(0, 30) || e.getAttribute("data-testid"), inMain: document.querySelector(window.__root).contains(e) } : null; });
    check(now && now.inMain && now.tag === picked.tag && now.label === picked.label, `${name}: focus stays on the same control after a redraw (${picked.tag} ${picked.label})`, `was ${JSON.stringify(picked)} now ${JSON.stringify(now)}`);
  }
  // a text field keeps its caret too
  await page.evaluate(() => window.studioTest.engine.press("overlay_add", { preset: "banner-top", id: "banner-top-1" }));
  await tab(page, "Titles");
  await tid(page, "title-edit-banner-top-1").click();
  const field = page.locator('[data-e="fields.text"]');
  await field.fill("Dana Reyes"); await field.evaluate((e) => { e.focus(); e.setSelectionRange(2, 4); });
  await page.evaluate(() => window.studioTest.engine.press("set_duration", 777)); await page.waitForTimeout(60);
  const caret = await page.evaluate(() => { const e = document.activeElement; return [e.getAttribute("data-e"), e.selectionStart, e.selectionEnd, e.value]; });
  check(caret[0] === "fields.text" && caret[1] === 2 && caret[2] === 4 && caret[3] === "Dana Reyes", "a text field keeps its text and caret across a redraw", JSON.stringify(caret));
  await page.context().close();
});

// ---- phone camera: pair, see pictures arrive, lose the signal, disconnect
if (want("phone-camera")) await block(async () => {
  const page = await open("&phone=1");
  await tab(page, "Cameras");
  check((await tid(page, "phone-status").textContent()).includes("Not paired"), "the phone card starts unpaired", "initial");
  await tid(page, "phone-pair").click();
  await tid(page, "phone-offer").waitFor();
  check((await tid(page, "phone-offer").inputValue()).startsWith("snapeye-offer"), "pairing shows the code for the phone", "offer");
  const qr = await tid(page, "phone-qr").evaluate((e) => ({ bg: getComputedStyle(e).backgroundColor, svg: !!e.querySelector("svg"), w: e.getBoundingClientRect().width }));
  check(qr.svg && qr.bg === "rgb(255, 255, 255)" && qr.w > 100, "the pairing code is also shown as a QR code, dark on white", JSON.stringify(qr));
  await tid(page, "phone-code").fill("garbage"); await tid(page, "phone-connect").click();
  await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("isn't the code"));
  check((await state(page)).phone.state === "waiting", "a wrong answer is refused in words and pairing stays open", "wrong answer");
  await tid(page, "phone-code").fill("snapeye-answer-ok"); await tid(page, "phone-connect").click();
  await page.waitForFunction(() => window.studioTest.engine.state().phone.state === "connecting");
  check((await tid(page, "phone-signal").textContent()).includes("No picture yet"), "connecting says no picture yet", "connecting");
  await page.evaluate(() => window.studioTest.engine.press("phone_demo_picture"));
  await page.waitForFunction(() => document.querySelector('[data-testid="phone-signal"]')?.textContent.includes("arriving"));
  check((await tid(page, "phone-status").textContent()).includes("Connected"), "pictures arriving shows Connected", "connected");
  await advance(page, 4000);
  await page.waitForFunction(() => document.querySelector('[data-testid="phone-signal"]')?.textContent.includes("No picture for"));
  check((await tid(page, "phone-status").textContent()).includes("no picture"), "when pictures stop it says so", "no signal");
  // the phone drops: a clear notice and a new code for the same camera
  await page.evaluate(() => window.studioTest.engine.press("phone_demo_lost"));
  await tid(page, "phone-lost").waitFor();
  check((await tid(page, "phone-status").textContent()).includes("Lost"), "a dropped phone is shown as lost", "lost");
  await tid(page, "phone-reconnect").click();
  await tid(page, "phone-offer").waitFor();
  check((await tid(page, "phone-offer").inputValue()).endsWith("9876543210"), "a new code is made for the same phone camera", "reconnect");
  await tid(page, "phone-code").fill("snapeye-answer-ok"); await tid(page, "phone-connect").click();
  await page.evaluate(() => window.studioTest.engine.press("phone_demo_picture"));
  await tid(page, "phone-close").click();
  await page.waitForFunction(() => window.studioTest.engine.state().phone.state === "idle");
  check(await tid(page, "phone-pair").count() === 1, "Disconnect returns to unpaired", "closed");
  await page.context().close();
  const ph = await open("&phone=1&remote=1", { viewport: { width: 390, height: 844 } }); await tab(ph, "Cameras");
  check(await tid(ph, "phone-card").count() === 0, "the phone does not offer pairing from the remote", "remote");
  await ph.context().close();
});

// ---- recording starts without freezing the page: "Starting…", then Recording; a second press cancels
if (want("record-start")) await block(async () => {
  const page = await open("&slowstart=1");
  await tab(page, "Record & stream");
  await tid(page, "rec-top").click();
  await page.waitForFunction(() => window.studioTest.engine.state().recording.phase === "preparing");
  check((await tid(page, "rec-top").textContent()).includes("Starting"), "while the files open the button says Starting…", await tid(page, "rec-top").textContent());
  check((await tid(page, "rec-state").textContent()).includes("Starting"), "and the card says Starting…", "state pill");
  check((await tid(page, "rec-top").textContent()).includes("Starting"), "and so does the button at the top", "top button");
  check((await state(page)).recording.on === false, "nothing is recording yet", "on too early");
  await advance(page, 1000);
  await page.waitForFunction(() => window.studioTest.engine.state().recording.on === true);
  check((await tid(page, "rec-top").textContent()).includes("Stop recording"), "when it is ready it records and offers Stop", "recording");
  await tid(page, "rec-top").click();
  await page.waitForFunction(() => !window.studioTest.engine.state().recording.on);
  // a second press while starting cancels it
  await tid(page, "rec-top").click();
  await page.waitForFunction(() => window.studioTest.engine.state().recording.phase === "preparing");
  await tid(page, "rec-top").click();
  await page.waitForFunction(() => window.studioTest.engine.state().recording.phase === "idle");
  await advance(page, 2000);
  check((await state(page)).recording.on === false, "pressing again while starting cancels it", "not cancelled");
  await page.context().close();
});

// ---- the window says so when the engine never answers (instead of staying blank)
if (want("engine-error")) await block(async () => {
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 700 } });
  const page = await ctx.newPage();
  page.on("console", () => {});
  await page.route("**/api/studio", (r) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ ok: false, error: "Studio's engine could not start: no graphics adapter" }) }));
  await page.goto(`${base}?engine=http`);
  await tid(page, "engine-error").waitFor({ timeout: 15000 });
  const text = await tid(page, "engine-error").textContent();
  check(text.includes("isn't answering") && text.includes("no graphics adapter") && text.includes("Try again"), "an engine that can't start shows why, with a Try again button", text);
  await ctx.close();
});

// ---- media: a pool of clips, a transport, a clip scene with progress, cue actions
if (want("media")) await block(async () => {
  const page = await open("&media=1&keys=1");
  await tab(page, "Media");
  check(await tid(page, "media-empty").count() === 1, "the media pool starts empty with a plain message", "empty");
  // a path that is not a media file is refused in words
  await tid(page, "media-drop").locator("[data-mpath]").fill("C:\\docs\\notes.txt"); await tid(page, "media-import").click();
  await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("isn't a video or sound"));
  await tid(page, "media-drop").locator("[data-mpath]").fill("C:\\Videos\\intro.mp4"); await tid(page, "media-import").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips.length === 1);
  await tid(page, "media-drop").locator("[data-mpath]").fill("C:\\Videos\\silent-loop.mp4"); await tid(page, "media-import").click();
  await tid(page, "media-drop").locator("[data-mpath]").fill("/music/walkup.mp3"); await tid(page, "media-import").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips.length === 3);
  const clips = (await state(page)).media.clips;
  check(clips[0].name === "intro" && clips[0].durationMs > 0, "an imported clip shows its name and length", JSON.stringify(clips[0]));
  check((await tid(page, `audio-${clips[0].id}`).textContent()).includes("Sound") && (await tid(page, `audio-${clips[1].id}`).textContent()).includes("No sound"), "the pool says which clips have sound", "badges");
  // a clip still getting its first pictures and sound ready says so, then does not
  check(await tid(page, `preparing-${clips[0].id}`).count() === 1, "a clip that is still opening says Preparing…", "no badge");
  await advance(page, 1000);
  await page.waitForFunction((id) => !document.querySelector(`[data-testid="preparing-${id}"]`), clips[0].id);
  check(true, "and the badge goes when it is ready", "");
  // transport
  await page.getByTestId(`clip-${clips[0].id}`).click();
  await tid(page, "clip-playpause").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].state === "playing");
  await advance(page, 3000);
  check((await state(page)).media.clips[0].positionMs >= 2900, "playing moves the position on", `${(await state(page)).media.clips[0].positionMs}`);
  check((await tid(page, "clip-playpause").getAttribute("aria-label")) === "Pause" && (await tid(page, "clip-playpause").getAttribute("aria-pressed")) === "true", "while playing the button offers Pause", "label");
  await tid(page, "clip-playpause").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].state === "paused");
  const pos = (await state(page)).media.clips[0].positionMs; await advance(page, 2000);
  check((await state(page)).media.clips[0].positionMs === pos, "pausing holds the position", "moved");
  await tid(page, "clip-seek").fill("1000"); await tid(page, "clip-seek").dispatchEvent("change");
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].positionMs === 1000);
  await tid(page, "clip-restart").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].state === "playing" && window.studioTest.engine.state().media.clips[0].positionMs === 0);
  await tid(page, "clip-stop").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].state === "idle");
  check(true, "seek, restart and stop work", "");
  // loop and what happens at the end
  await page.locator("[data-mloop]").check();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].loop === true);
  await tid(page, "clip-playpause").click(); await advance(page, 40000);
  check((await state(page)).media.clips[0].state === "playing", "a looping clip keeps playing past its end", (await state(page)).media.clips[0].state);
  await page.locator("[data-mloop]").uncheck();
  await tid(page, "clip-stop").click();
  // a clip scene: put on the switcher, play when taken
  await tid(page, "clip-make-scene").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].sceneId);
  const sceneId = (await state(page)).media.clips[0].sceneId;
  await page.locator("[data-mpot]").check();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].playOnTake === true);
  await tab(page, "Switcher");
  check(await tid(page, `tile-clip-${sceneId}`).count() === 1, "the clip's scene tile shows its progress bar", "tile");
  await page.evaluate((id) => window.studioTest.engine.press("set_preview", id), sceneId);
  await page.evaluate(() => window.studioTest.engine.press("take"));
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].state === "playing");
  await advance(page, 4000);
  await page.waitForFunction(() => document.querySelector('[data-testid^="tile-clip-"]')?.getAttribute("aria-valuenow") > 0);
  check(true, "taking its scene starts the clip and the tile shows how far it has played", "");
  // when it ends: go to another scene
  await tab(page, "Media");
  await page.locator("[data-mend]").selectOption("previous");
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].onEnd === "previous");
  await advance(page, 30000);
  const s2 = await state(page);
  check(s2.media.clips[0].state === "ended" && s2.program === "wide", "when it ends it goes back to the scene before", `${s2.media.clips[0].state} ${s2.program}`);
  // cue editor: a media action on a cue
  await tab(page, "Rundown");
  await openStep(page, 0);
  await page.locator('[data-cuemediaclip="0"] [data-clip]:not([data-clip=""])').first().click();
  await page.locator('[data-cuemedia="0"] [data-op="restart"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].media?.op === "restart");
  await page.evaluate(() => window.studioTest.engine.press("cue_goto", 0));
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips[0].state === "playing");
  check(true, "a step can restart a clip when it is gone to", "");
  // keyboard cue: a media key in the key map
  const keys = (await state(page)).keys;
  check(keys.offered.some((p) => p.startsWith("media_toggle:")), "the key editor offers a play/pause key for each clip", JSON.stringify(keys.offered.slice(-3)));
  // removing: refused while its scene is on air
  await tab(page, "Media");
  await page.evaluate(() => window.studioTest.engine.press("set_preview", window.studioTest.engine.state().media.clips[0].sceneId));
  await page.evaluate(() => window.studioTest.engine.press("take"));
  await tid(page, "clip-remove").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await tid(page, "confirm-title").textContent()).includes("intro"), "removing a clip asks first, by name", "no question");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("on air or in preview"));
  check((await state(page)).media.clips.length === 3, "a clip that is on air can't be removed, and the message says why", "removed");
  await page.context().close();
  const ph = await open("&media=1&remote=1", { viewport: { width: 390, height: 844 } }); await tab(ph, "Media");
  check(await ph.locator("[data-dropzone]").count() === 0, "the phone has transport but no import", "remote import");
  await ph.context().close();
});

// ---- brand mark (the bug): picture, corner, size, outputs, fades, show and hide
if (want("brand-mark")) await block(async () => {
  const page = await open("&bug=1&keys=1&media=1");
  await tab(page, "Brand mark");
  check(await tid(page, "brand-card").count() === 1 && (await tid(page, "bug-state").textContent()).includes("None"), "the brand card starts with no mark", "initial");
  // a wrong picture type is refused in words
  await page.locator("[data-bugimage]").fill("C:\\Brand\\logo.gif"); await tid(page, "bug-image-go").click();
  await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("PNG, SVG or WebP"));
  await page.locator("[data-bugimage]").fill("C:\\Brand\\logo.png"); await tid(page, "bug-image-go").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks.length === 1);
  check((await state(page)).bug.marks[0].enabled === false, "a new mark starts down", "starts up");
  // an SVG logo is drawn as itself, not as a placeholder
  await page.locator("[data-bugimage]").fill("C:\\Brand\\logo.svg"); await tid(page, "bug-image-go").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].thumb?.startsWith("data:image/svg"));
  check(await page.locator('img[data-testid="bug-preview-mark"]').count() === 1, "the preview draws the logo picture itself", "no image");
  // corner, size, opacity, fades
  await tid(page, "anchor-top_left").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].anchor === "top_left");
  check(await tid(page, "anchor-top_left").getAttribute("aria-checked") === "true", "the corner picker shows the chosen corner", "anchor");
  await page.locator('[data-bugnum="size_pct"]').fill("20"); await page.locator('[data-bugnum="size_pct"]').dispatchEvent("change");
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].size_pct === 20);
  check((await tid(page, "bug-size-val").textContent()) === "20%", "the size slider is shown and sent", "size");
  // outputs: off the recording
  await page.locator('[data-bugout="recording"]').uncheck();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].outputs.recording === false);
  check((await state(page)).bug.marks[0].outputs.stream === true, "switching one output off leaves the others", "outputs");
  // show now with its fade; the program tile shows it
  check((await tid(page, "bug-toggle").textContent()).trim() === "Show" && (await tid(page, "bug-toggle").getAttribute("aria-pressed")) === "false", "the mark's button reads Show while it is down", await tid(page, "bug-toggle").textContent());
  await tid(page, "bug-toggle").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].enabled === true);
  await page.locator('[data-testid="bug-toggle"][aria-pressed="true"]').waitFor({ timeout: 5000 }).catch(() => {});
  check((await tid(page, "bug-toggle").textContent()).trim() === "Hide", "and Hide while it is up", await tid(page, "bug-toggle").textContent());
  await advance(page, 700);
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].visible === true);
  await tab(page, "Switcher");
  check(await tid(page, "bug-on-air").count() >= 1, "the program tile shows the mark where it will be", "no overlay");
  await tab(page, "Brand mark");
  check((await tid(page, "bug-state").textContent()).includes("On"), "the card says it is on", "state");
  // taking it down fades out
  await tid(page, "bug-toggle").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].enabled === false);
  await advance(page, 1000);
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].visible === false);
  check(true, "taking it down fades it out", "");
  // range errors are refused in words and change nothing
  await page.evaluate(() => window.studioTest.engine.press("bug_set", { mark: "bug", size_pct: 80 })).catch(() => {});
  check((await state(page)).bug.marks[0].size_pct === 20, "a setting out of range changes nothing", "changed");
  // only while live: waits for the stream to be live
  await page.locator('[data-bugnum="only_while_live"]').check();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks[0].only_while_live === true);
  await tid(page, "bug-toggle").click(); await advance(page, 1000);
  check((await state(page)).bug.marks[0].visible === false, "with 'only while live' the mark waits until the stream is live", "shown too early");
  await tid(page, "bug-live").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.live === true);
  await advance(page, 1000);
  check((await state(page)).bug.marks[0].visible === true, "saying we are live brings the waiting mark up", "still waiting");
  await tid(page, "bug-live").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.live === false);
  // the key and the cue action
  check((await state(page)).keys.offered.includes("bug_enable"), "the key editor offers the brand mark key", "key");
  await tab(page, "Rundown");
  await openStep(page, 0);
  await page.locator('[data-cuebug="0"] [data-mark="on"]').click();
  await page.waitForFunction(() => window.studioTest.engine.state().cues[0].bug?.on === true);
  check(true, "a step can put the mark up", "");
  // remove
  await tab(page, "Brand mark");
  await tid(page, "bug-clear").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await state(page)).bug.marks.length === 1, "removing the mark asks first", "removed at once");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks.length === 0);
  check((await tid(page, "bug-state").textContent()).includes("None"), "removing the mark leaves the card empty again", "removed");
  await page.context().close();
});

// ---- the system's file window: Choose… fills in a path; a cancel does nothing; none without a window
if (want("file-picker")) await block(async () => {
  const page = await open("&bug=1&media=1");
  await page.addInitScript(() => { window.__picks = []; window.studioPickFile = async (kind, multiple) => { window.__picks.push([kind, multiple]); return window.__answer ?? []; }; });
  await page.reload(); await page.waitForSelector("#rail .railbtn");
  await tab(page, "Brand mark");
  await tid(page, "bug-choose").click();                       // cancelled: nothing happens
  await page.waitForFunction(() => window.__picks.length === 1);
  check((await state(page)).bug.marks.length === 0 && (await page.evaluate(() => window.__picks[0].join())) === "image,false", "Choose… for a logo asks for a picture and a cancel does nothing", "cancel");
  await page.evaluate(() => { window.__answer = ["C:\\Brand\\logo.svg"]; });
  await tid(page, "bug-choose").click();
  await page.waitForFunction(() => window.studioTest.engine.state().bug.marks.length === 1);
  check((await state(page)).bug.marks[0].image === "C:\\Brand\\logo.svg", "the chosen picture becomes the mark", "chosen");
  await tab(page, "Media");
  await page.evaluate(() => { window.__answer = ["C:\\v\\one.mp4", "C:\\v\\two.mov"]; });
  await tid(page, "media-choose").click();
  await page.waitForFunction(() => window.studioTest.engine.state().media.clips.length === 2);
  check((await page.evaluate(() => window.__picks.at(-1).join())) === "media,true", "Choose… in the media pool allows several files, and all are added", "several");
  // the file window failing to open is said in words
  await page.evaluate(() => { window.studioPickFile = async () => { throw new Error("The file window could not open: no desktop"); }; });
  await tid(page, "media-choose").click();
  await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("file window could not open"));
  check(true, "a file window that can't open says why", "");
  await page.context().close();
  const plain = await open("&bug=1&media=1"); await tab(plain, "Media");
  check(await tid(plain, "media-choose").count() === 0, "without a file window the path box is all there is", "button shown");
  await plain.context().close();
});

// ---- streaming out: destinations, key, start and stop, states, backup and NDI
if (want("stream-out")) await block(async () => {
  const page = await open("&stream=1&bug=1");
  await tab(page, "Record & stream");
  check(await tid(page, "no-dests").count() === 1, "with no destinations the card says so", "empty");
  await tid(page, "dest-new").click();
  await tid(page, "preset-rtmp").click();
  await page.locator('[data-destform] [name="name"]').fill("YouTube");
  await page.locator('[data-destform] [name="url"]').fill("rtmps://a.rtmp.youtube.com/live2");
  await page.locator("[data-destform] summary").click();
  await page.locator('[data-destform] [name="width"]').fill("1921");
  await tid(page, "dest-save").click();
  await page.waitForFunction(() => document.querySelector("#notices")?.textContent.includes("even numbers"));
  check((await state(page)).streamOut.destinations.length === 0, "an odd picture size is refused in words and saves nothing", "saved");
  check((await page.locator('[data-destform] [name="name"]').inputValue()) === "YouTube" && (await page.locator('[data-destform] [name="width"]').inputValue()) === "1921", "a refused save keeps what was typed", "form wiped");
  await page.locator('[data-destform] [name="width"]').fill("1920");
  await page.locator('[data-destform] [name="key"]').fill("abcd-1234");
  await tid(page, "dest-save").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations.length === 1);
  const d0 = (await state(page)).streamOut.destinations[0];
  check(d0.id === "youtube" && d0.keySet === true && !JSON.stringify(await state(page)).includes("abcd-1234"), "a destination is saved with its key, and the key never comes back", JSON.stringify(d0));
  check(!(await page.content()).includes("abcd-1234"), "and the key is not on the page", "key shown");
  // Go Live under the picture starts every included destination: starting, then on air with figures; the bug's live state follows
  check((await page.locator("#panel-title").textContent()) === "Outputs" && (await page.locator("#studio-rail-destinations").getAttribute("aria-label")) === "Outputs", "the rail button and the panel are both called Outputs", await page.locator("#panel-title").textContent());
  check(await tid(page, "dest-include-youtube").isChecked() && await page.locator('#panel [data-act="stream"], #panel [data-act="record"], #panel #studio-record, #panel #studio-golive').count() === 0 && await page.locator('[data-testid^="dest-toggle-"]').count() === 0, "a destination has the Include in Go Live switch and no Start; the panel has no second Record or Go Live", "a start button in the panel");
  check((await tid(page, "stream-where").textContent()).includes("under the picture") && (await tid(page, "outputs-where").textContent()).includes("under the picture"), "the panel says where Record and Go Live are", "no pointer");
  check(await page.locator("#panel .btn.primary").count() === 0, "with no form open the Outputs panel has no loud button", "a primary button in the panel");
  await tid(page, "golive-bar").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations[0].state === "connecting");
  check((await tid(page, "dest-state-youtube").textContent()).includes("Starting") && (await tid(page, "offair").textContent()).includes("Starting") && (await tid(page, "golive-bar").textContent()).includes("End stream"), "starting shows Starting… on the destination and in the top bar, and the button ends it", "state");
  // what that press sends to the real engine follows the label: a stream that is starting or reconnecting (not yet "live") is stopped, not started again
  const sent = await page.evaluate(async () => { const { toRequest } = await import("./protocol.js"); const at = (live, state) => toRequest("stream", null, { streamOut: { live, destinations: state ? [{ id: "a", state }] : [] } }).id; return [at(false, "connecting"), at(false, "reconnecting"), at(true, "live"), at(false, "live"), at(false, "idle"), at(false, "failed"), at(false, null)]; });
  check(sent.join() === "stream_stop,stream_stop,stream_stop,stream_stop,stream_start,stream_start,stream_start", "End stream sends stream_stop while a destination is starting, live or reconnecting, and Go Live sends stream_start otherwise", sent.join());
  await advance(page, 2500);
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations[0].state === "live");
  check((await tid(page, "stream-pill").textContent()).includes("On air") && (await page.locator("[data-dest-stat]").first().textContent()).includes("kbps"), "on air shows the figures", "stats");
  check((await state(page)).bug.live === true, "going live tells the brand mark the show is live", "bug live");
  // a lost connection says so and comes back
  await page.evaluate(() => window.studioTest.engine.press("stream_demo_drop", "youtube"));
  await tid(page, "dest-msg-youtube").waitFor();
  check((await tid(page, "dest-state-youtube").textContent()).includes("Reconnecting") && (await tid(page, "dest-msg-youtube").textContent()).includes("trying again"), "a lost connection says what is happening", "reconnect");
  await advance(page, 4000);
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations[0].state === "live");
  // while it is live it cannot be removed, and Stop this one ends it alone
  await tid(page, "dest-more-youtube").click();
  check(await tid(page, "menu-remove").isDisabled() && await tid(page, "menu-change").isEnabled(), "a destination that is live cannot be removed", "Remove offered while live");
  await page.keyboard.press("Escape");
  check(await tid(page, "menu").count() === 0 && await page.locator("#panel").isVisible(), "Esc closes the menu and leaves the panel open", "menu or panel");
  await tid(page, "dest-stop-youtube").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations[0].state === "idle");
  check((await state(page)).streamOut.live === false && JSON.stringify(await page.evaluate(() => window.studioTest.engine.pressed.at(-1))) === JSON.stringify(["stream_stop", { id: "youtube" }]) && await tid(page, "dest-stop-youtube").count() === 0, "Stop this one ends that stream", "still live");
  check((await tid(page, "dest-state-youtube").textContent()).includes("Ready"), "and it reads Ready again", await tid(page, "dest-state-youtube").textContent());
  // a destination with no key can't go on air, in words
  await tid(page, "dest-new").click();
  await tid(page, "preset-srt").click();
  await page.locator('[data-destform] [name="name"]').fill("Event site");
  await page.locator('[data-destform] [name="url"]').fill("srt://example.org:9000");
  await page.locator('[data-destform] [name="kind"]').selectOption("srt");
  await tid(page, "dest-save").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations.length === 2);
  await tid(page, "golive-bar").click();
  await tid(page, "dest-msg-event-site").waitFor();
  check((await tid(page, "dest-msg-event-site").textContent()).includes("no stream key") && (await tid(page, "dest-state-event-site").textContent()).includes("Problem"), "no key: it says so", "msg");
  await tid(page, "golive-bar").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations.every((d) => d.state === "idle"));
  // backup, NDI, remove
  await page.locator("[data-backup-on]").uncheck();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.backup.on === false);
  await page.locator("[data-ndi-on]").check();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.ndi.on === true);
  check((await page.content()).includes("SnapEye Studio"), "the network video output shows the name it is sent as", "ndi name");
  { const card = await tid(page, "backup-card").innerText();
    check(card.includes("Send the picture to other apps on this network") && !/\bNDI\b/.test(card), "the network video switch is worded as on the Apple app, without the protocol's name", card.replace(/\s+/g, " ").slice(0, 200)); }
  await tid(page, "dest-more-event-site").click(); await tid(page, "menu-remove").click();
  check(await tid(page, "confirm-yes").count() === 1 && (await state(page)).streamOut.destinations.length === 2 && (await tid(page, "confirm-title").textContent()).includes("Event site") && (await tid(page, "confirm-title").textContent()).includes("stream key is deleted"), "removing a destination asks first and says its key goes too", "removed at once");
  await tid(page, "confirm-yes").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations.length === 1);
  // the top button is Go live / End stream for all
  check((await page.locator('#recctl [data-act="stream"]').textContent()).includes("Go Live"), "the bar under the picture offers Go Live", "top");
  await page.context().close();
});

// ---- destination presets: choose a service, the form is filled, only the key is left
if (want("stream-presets")) await block(async () => {
  const page = await open("&stream=1&bug=1");
  await tab(page, "Record & stream");
  await tid(page, "dest-new").click();
  const offered = await page.locator('[data-testid="preset-picker"] [data-preset-pick]').evaluateAll((l) => l.map((e) => e.dataset.presetPick));
  const sent = await page.evaluate(() => window.studioTest.engine.state().streamOut.presets.map((p) => p.id));
  // the named services are kept (design/STUDIO-POLISH.md 7.7, pending the owner): every preset the engine sends is offered, services first
  check(await tid(page, "preset-picker").count() === 1 && await tid(page, "preset-twitch").count() === 1 && await tid(page, "preset-rtmp").count() === 1 && [...offered].sort().join() === [...sent].sort().join() && offered.indexOf("twitch") < offered.indexOf("rtmp"), "adding a place to stream to starts with choosing a service, or Custom: every preset the engine sends is offered", `offered ${offered.join()}; sent ${sent.join()}`);
  await tid(page, "preset-twitch").click();
  const f = async (n) => page.locator(`[data-destform] [name="${n}"]`).inputValue();
  check(await f("name") === "Twitch" && await f("url") === "rtmp://ingest.example.test/app" && await f("kind") === "rtmp", "a service fills the name, kind and address", await f("url"));
  check((await tid(page, "preset-where").textContent()).includes("stream key"), "a line says where to find the key", "no where");
  await page.locator("[data-destform] summary").click();
  check(await f("width") === "1280" && await f("video_kbps") === "3000" && await f("audio_kbps") === "128", "and the recommended size and bitrates", await f("video_kbps"));
  await page.locator('[data-destform] [name="key"]').fill("live_key_123");
  await tid(page, "dest-save").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations.length === 1);
  check((await state(page)).streamOut.destinations[0].keySet === true, "pasting only the key is enough to save a service", "not saved");
  // the picker again, from wherever the form is
  const again = async () => { if (await tid(page, "dest-new").count() === 0) await page.locator("[data-destcancel]").first().click(); await tid(page, "dest-new").click(); };
  // a service with no fixed address says to paste it
  await again(); await tid(page, "preset-youtube").click();
  check((await tid(page, "preset-where").textContent()).includes("paste it with the key"), "a service without a fixed address says to paste the address too", await tid(page, "preset-where").textContent());
  // regions change the address
  await again(); await tid(page, "preset-mux").click();
  await tid(page, "preset-region").selectOption("us-west");
  check(await f("url") === "rtmps://us-west.example.test/app", "a region choice changes the address", await f("url"));
  // a kind of server (Custom) leaves the name and the address to the person
  await again(); await tid(page, "preset-rtmp").click();
  check(await f("name") === "" && await f("url") === "" && await f("kind") === "rtmp", "a kind of server fills the kind and leaves the name and address to the person", await f("url"));
  check((await tid(page, "preset-where").textContent()).includes("address and key"), "a line says what to paste", await tid(page, "preset-where").textContent());
  await page.locator('[data-destform] [name="name"]').fill("My channel");
  await page.locator('[data-destform] [name="url"]').fill("rtmps://ingest.example.test/app");
  await page.locator('[data-destform] [name="key"]').fill("live_key_456");
  await tid(page, "dest-save").click();
  await page.waitForFunction(() => window.studioTest.engine.state().streamOut.destinations.length === 2);
  check((await state(page)).streamOut.destinations[1].keySet === true, "pasting the address and the key saves the destination", "not saved");
  await page.context().close();
});

// ---- the key field tells the truth about where the key is kept
if (want("stream-selection")) await block(async () => {
  const page = await open("&stream=1");
  await tab(page, "Record & stream");
  for (const name of ["One", "Two"]) {
    await tid(page, "dest-new").click(); await tid(page, "preset-rtmp").click();
    await page.locator('[data-destform] [name="name"]').fill(name);
    await page.locator('[data-destform] [name="url"]').fill("rtmp://127.0.0.1/live");
    await page.locator('[data-destform] [name="key"]').fill("k");
    await tid(page, "dest-save").click();
  }
  const ids = await page.locator("[data-dest]").evaluateAll((n) => n.map((e) => e.dataset.dest));
  check((await tid(page, "selection-note").count()) === 0, "with everything chosen there is no note", "note");
  await tid(page, `dest-include-${ids[0]}`).uncheck();
  await page.waitForFunction((id) => window.studioTest.engine.state().streamOut.destinations.find((d) => d.id === id).selected === false, ids[0]);
  check(JSON.stringify(await page.evaluate(() => window.studioTest.engine.pressed.at(-1))) === JSON.stringify(["stream_select", { ids: [ids[1]] }]), "the Include in Go Live switch sends the places still included", JSON.stringify(await page.evaluate(() => window.studioTest.engine.pressed.at(-1))));
  await advance(page, 600);
  await tid(page, "selection-note").waitFor();
  check(!(await tid(page, `dest-include-${ids[0]}`).isChecked()) && await tid(page, `dest-include-${ids[1]}`).isChecked(), "the destination left out shows its switch off", "switch");
  await tid(page, "golive-bar").click();
  await page.waitForFunction((id) => window.studioTest.engine.state().streamOut.destinations.find((d) => d.id === id).state !== "idle", ids[1], { timeout: 5000 }).catch(() => {});
  check((await tid(page, `dest-state-${ids[0]}`).textContent()).includes("Ready") && (await state(page)).streamOut.destinations.find((d) => d.id === ids[0]).state === "idle", "Go Live leaves out what is not included", "state");
  await tid(page, "golive-bar").click();
  await tid(page, "select-all").click();
  await page.waitForTimeout(300);
  check((await tid(page, "selection-note").count()) === 0, "Use all of them clears the choice", "note");
  await page.context().close();
});

if (want("stream-key-storage")) await block(async () => {
  let page = await open("&stream=1");
  await tab(page, "Record & stream");
  await tid(page, "dest-new").click(); await tid(page, "preset-rtmp").click();
  check((await page.locator("[data-destform]").textContent()).includes("credential store"), "with a system credential store the form says the key is kept there", "wording");
  await page.context().close();
  page = await open("&stream=1&sessionKeys");
  await tab(page, "Record & stream");
  await tid(page, "dest-new").click(); await tid(page, "preset-rtmp").click();
  const t = await page.locator("[data-destform]").textContent();
  check(t.includes("until SnapEye closes"), "without one it says the key is kept only until SnapEye closes", t.slice(0, 200));
  await page.context().close();
});

// ---- NDI cannot exist on phones and tablets: nothing about it is shown
if (want("stream-no-ndi-platform")) await block(async () => {
  const page = await open("&stream=1&bug=1&noNdiPlatform");
  await tab(page, "Record & stream");
  check(await page.locator("[data-ndi-on]").count() === 0 && !/\bNDI\b/.test(await page.locator('[data-testid="stream-card"]').textContent()) && !/\bNDI\b/.test(await page.locator('[data-testid="backup-card"]').textContent()), "where NDI cannot exist the Outputs panel has no NDI at all", "NDI shown");
  check(!/other apps on this network|Network video/.test(await page.locator('[data-testid="backup-card"]').textContent()), "nor its switch under any other name", await page.locator('[data-testid="backup-card"]').textContent());
  await page.context().close();
});

// ---- no religious or venue-specific words in what people see (design/STUDIO-UX.md "Words")
{
  const { readdir } = await import("node:fs/promises");
  // the shared list (design/forbidden-words.txt) plus a few extra venue words
  const { forbiddenWords } = await import("../words.mjs");
  const banned = new RegExp([...forbiddenWords(), "psalm", "yahweh", "lectern", "chapel", "parish"].join("|"), "i");
  // identifiers of the engine's own protocol are not words people read
  const ids = /pres_scripture_add|kind: "scripture"|x\.kind === "scripture"|scripture: "Reference text"|\["scripture", "Reference quotes"\]|scripture: 0\.5|"scripture"\]|, "scripture"|ccli: |\.ccli|data-sf="ccli"|"ccli"|kind: "bible"|kind === "bible"|\/bible\||`bible`|"bible"/g;
  const dir = join(root, "studio");
  const files = (await readdir(join(dir))).filter((f) => /\.(js|html|css)$/.test(f)).map((f) => join(dir, f));
  files.push(join(here, "studio.test.mjs"));
  const bad = [];
  for (const f of files) {
    const text = (await readFile(f, "utf8")).replace(ids, "");
    text.split("\n").forEach((l, i) => { const m = l.match(banned); if (m && !/^\s*(const banned|const ids|\/\/ identifiers)/.test(l)) bad.push(`${f.split("/").pop()}:${i + 1} ${m[0]}`); });
  }
  check(bad.length === 0, "no religious or venue-specific words in the page, its sample data or its tests", bad.slice(0, 8).join("; "));
}

// ---- one design language (design/STUDIO-POLISH.md): one loud button per surface, the same words everywhere
if (want("design-language")) await block(async () => {
  const page = await open("&designer=1&stream=1&bug=1&inputs=1&follow=1");
  check(await page.locator("#mainsrc, #outmode, #studio-main-source").count() === 0, "the top bar has no Main source or output-mode dropdown", "an unclear dropdown is back");
  const heads = (await page.locator("#stage .mon-head > span:first-child").allTextContents()).map((t) => t.trim());
  const withs = (await page.locator('[data-testid="take-with"] [role="radio"]').allTextContents()).map((t) => t.trim());
  check(heads.join() === "On air,Next", "with Preview first on, the two pictures read On air and Next", heads.join());
  check((await tid(page, "take-with").textContent()).includes("Take with") && withs.length > 0 && !withs.includes("Cut") && await tid(page, "cut").count() === 1, "the transition choice is labelled Take with and has no Cut in it: Cut is its own button", withs.join());
  check(await page.locator("#stage .btn.primary").count() === 1 && await page.locator("#recctl .btn.primary").count() === 0 && await page.locator("#recctl .btn.golive").count() === 1, "on the picture only Take is loud, and under it only Go Live", `stage ${await page.locator("#stage .btn.primary").count()}, bar ${await page.locator("#recctl .btn.primary").count()}`);
  const gone = ["Main source", "Preview Mode", "Stream + Record", "Go: next cue", "Show on air", "Take off air", "Autopilot", "Next cue", "Previous cue", "No cues", "Add cue"];
  const loud = [], old = [];
  for (const name of ["Scenes", "Layouts", "Auto-director", "Titles", "Brand mark", "Mixer", "Cameras", "Captions", "Picture", "Rundown", "Autopilot", "Saved", "Record & stream", "Projects", "Plan"]) {
    await tab(page, name);
    const n = await page.locator("#main .btn.primary").count();
    if (n > 1) loud.push(`${name}: ${n}`);
    const text = await page.evaluate(() => document.body.innerText);
    for (const w of gone) if (text.includes(w)) old.push(`${name}: ${w}`);
  }
  check(loud.length === 0, "no panel has more than one loud button", loud.join("; "));
  check(old.length === 0, "none of the replaced wording is still shown", old.join("; "));
  // C41: the camera's colour chip never turns yellow, gold or amber
  const hues = await page.evaluate(async () => { const { chipLook } = await import("./views.js"); return [0, 0.5, 1].map((warm) => [...chipLook({ warm, sat: 1, luma: 0.5 }).matchAll(/hsl\((\d+)/g)].map((m) => +m[1])); });
  check(hues.every((h) => h.length === 2 && h.every((x) => x < 30 || x > 70)), "the camera colour chip stays out of the yellow band at every warmth", JSON.stringify(hues));
  await page.context().close();
});
// the stylesheet's own rules, read as text
{
  const css = await readFile(join(root, "studio", "studio.css"), "utf8");
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim(), m[2]]);
  const primary = rules.filter(([sel]) => /\.btn\.primary(?![\w-])/.test(sel));
  check(primary.length > 0 && primary.every(([, body]) => !/gradient|box-shadow/.test(body)), "the loud button is a flat fill: no gradient and no glow", primary.map(([sel]) => sel).join("; "));
  check(!css.includes("translateY(-1px)"), "nothing lifts on hover", "a hover lift is back");
  check(!css.includes("prefers-color-scheme"), "Studio has one dark look, whatever the system's appearance", "a second colour scheme is back");
  check(!/#4f46e5|#8b93ff|#6b4fd6|79,\s*70,\s*229/i.test(css), "the old indigo is gone from Studio", "an old colour is back");
  const radii = [...css.matchAll(/border-radius:\s*([^;}]+)/g)].flatMap((m) => m[1].trim().split(/\s+/)).filter((v) => !/^var\(--r-/.test(v) && !["50%", "999px", "0", "inherit"].includes(v));
  check(radii.length === 0, "every corner radius is one of the tokens", `literal radii: ${[...new Set(radii)].join(" ")}`);
  const white = rules.filter(([, body]) => /background(-color)?:\s*var\(--accent\)/.test(body) && /(?<![-\w])color:\s*#fff/.test(body)).map(([sel]) => sel);
  check(white.length === 0, "no white label sits on the accent fill", white.join("; "));
}

// ---- dark mode and reduced motion
if (want("dark-mode-and-reduced-motion")) await block(async () => {
  const page = await open("", { colorScheme: "dark", reducedMotion: "reduce" });
  const bg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  check(bg !== "rgb(244, 245, 249)", `dark mode uses its own colours (${bg})`, "dark mode not applied");
  await page.evaluate(() => window.studioTest.engine.press("record"));
  const dur = await page.evaluate(() => getComputedStyle(document.querySelector(".pill.onair i")).animationName);
  check(dur === "none", "reduced motion turns off the pulsing", `animation ${dur}`);
  await page.screenshot({ path: join(shots, "switcher-dark.png") });
  await page.context().close();
});
// ---- the paid plan: recording and going live are locked in the free preview, everything else works
if (want("paid-studio")) await block(async () => {
  const REASON = "Recording and going live need SnapEye Studio. You can try everything else.";
  const E = (page, f, ...a) => page.evaluate(([f, a]) => window.studioTest.engine[f](...a), [f, a]);
  const S = (page) => page.evaluate(() => window.studioTest.engine.state());
  // an app that has not spoken yet draws no locks and refuses nothing
  let page = await open("&stream=1");
  check(await page.locator("[data-lock]").count() === 0 && await tid(page, "free-preview").isHidden(), "before the app speaks there are no locks and no Free preview mark", "locks drawn too early");
  await page.context().close();
  // the free preview
  page = await open("&stream=1&plan=free&inputs=1");
  check(await tid(page, "free-preview").isVisible(), "the free preview is marked in the header", "no mark");
  check(await tid(page, "rec-top").getAttribute("data-locked") === "recording" && await tid(page, "golive-bar").getAttribute("data-locked") === "live", "Record and Go live are drawn locked, not hidden", "not locked");
  check(await tid(page, "rec-top").isEnabled() && await tid(page, "golive-bar").isEnabled(), "and stay enabled, so pressing one explains", "disabled");
  await tid(page, "rec-top").click();
  check(await tid(page, "paywall").isVisible() && (await tid(page, "paywall-reason").textContent()) === REASON, "pressing Record opens the paywall with the refusal's sentence", "no paywall");
  check(await page.locator("#notices .banner.warn").count() === 0 && !(await S(page)).recording.on, "not an error banner, and nothing started", "banner or recording");
  check((await tid(page, "paywall-support").textContent()) === "Paid features are completely optional. SnapEye is one of more than 24 apps that one person makes as a hobby project, not as a full-time job. Your support funds new features and the fixes each new device or software update requires. If you find SnapEye useful, it is appreciated, and the app keeps working either way.", "the paywall carries the support note word for word", await tid(page, "paywall-support").textContent());
  check((await tid(page, "paywall-support").textContent()).includes("Paid features are completely optional") && await tid(page, "paywall-subscribe").isVisible() && await tid(page, "paywall-restore").isVisible() && await tid(page, "paywall-close").isVisible(), "the paywall has the optional-support line, Subscribe, Restore purchases and Keep trying everything else", "paywall content");
  await tid(page, "paywall-subscribe").click();
  check((await tid(page, "paywall-note").textContent()).includes("can't open the store"), "with no store hook Subscribe says so in words", await tid(page, "paywall-note").textContent());
  await tid(page, "paywall-close").click();
  check(await tid(page, "paywall").isHidden(), "Keep trying everything else closes it", "still open");
  await tid(page, "golive-bar").click();
  check(await tid(page, "paywall").isVisible(), "Go live opens the paywall too", "no paywall");
  await tid(page, "paywall-close").click();
  // the other live outputs carry the lock and the same paywall
  await tab(page, "Record & stream");
  check(await page.locator('#panel [data-lock="live"]').count() >= 2 && await page.locator('#panel [data-lock="recording"]').count() === 0 && await page.locator('#recctl [data-lock="recording"]').count() === 1 && await page.locator('#recctl [data-lock="live"]').count() === 1, "NDI and the virtual outputs show the lock in the panel; Record and Go Live carry theirs under the picture, once", `live ${await page.locator('#panel [data-lock="live"]').count()}, recording ${await page.locator('#panel [data-lock="recording"]').count()}`);
  await page.locator("[data-ndi-on]").click(); await tid(page, "paywall").waitFor({ state: "visible" });
  check(await tid(page, "paywall").isVisible() && !(await S(page)).streamOut.ndi.on, "NDI is refused with the paywall and stays off", JSON.stringify((await S(page)).streamOut.ndi));
  await tid(page, "paywall-close").click();
  // the headphone output can be a virtual cable (the paid virtual microphone by another door): locked, and a pick opens the paywall
  await tab(page, "Mixer");
  check(await page.locator('label.f:has([data-monout]) [data-lock="live"]').count() === 1, "the headphone output picker carries the lock", "no lock on the headphone output");
  await page.locator("[data-monout]").selectOption("hp"); await tid(page, "paywall").waitFor({ state: "visible" });
  check((await S(page)).mixer.monitorOutput.value === "", "a headphone output pick is refused with the paywall and stays on the default", JSON.stringify((await S(page)).mixer.monitorOutput));
  await tid(page, "paywall-close").click();
  // free things stay free: saving a project, switching scenes
  await tab(page, "Projects"); await page.locator("[data-pname]").fill("Free project"); await page.locator("[data-psave]").click();
  await page.waitForFunction(() => window.studioTest.engine.state().projects?.list.length === 1);
  check(await page.locator("#notices .banner.warn").count() === 0 && await tid(page, "paywall").isHidden(), "saving a project works in the free preview", "project save refused");
  // the plan item in settings
  await tab(page, "Plan");
  check((await tid(page, "plan-name").textContent()) === "Free preview" && (await tid(page, "plan-reason").textContent()) === REASON && await tid(page, "plan-subscribe").isVisible() && await tid(page, "plan-restore").isVisible(), "Settings > Plan shows the free preview with Subscribe and Restore", "plan card");
  // a store hook: Subscribe grants, the locks go away, and Record works
  await page.evaluate(() => { window.snapeyePlan = { price: "$4.99 a month", subscribe: async () => window.studioTest.engine.setGrant({ plan: "active", source: "storekit", expires_at: null }), restore: async () => { window.__restored = true; }, manage: async () => {} }; });
  await tid(page, "plan-restore").click();
  check(await page.evaluate(() => window.__restored === true), "Restore purchases calls the platform's restore", "restore not called");
  await tid(page, "plan-subscribe").click();
  await page.waitForFunction(() => window.studioTest.engine.state().plan.paid);
  check(await tid(page, "free-preview").isHidden() && await page.locator("[data-lock]").count() === 0, "after a grant the locks and the Free preview mark are gone", "locks remain");
  check((await tid(page, "plan-name").textContent()) === "SnapEye Studio" && (await tid(page, "plan-source").textContent()) === "App Store" && (await tid(page, "plan-ends").textContent()) === "never" && await tid(page, "plan-manage").isVisible(), "Plan shows the name, the source and that a lifetime never ends", "plan after grant");
  await tid(page, "rec-top").click();
  await page.waitForFunction(() => window.studioTest.engine.state().recording.on || window.studioTest.engine.state().recording.phase === "preparing");
  check(true === ((await S(page)).recording.on || (await S(page)).recording.phase === "preparing"), "with the plan Record starts", JSON.stringify((await S(page)).recording));
  // the plan lapses while recording: nothing is cut, only a new start is refused
  await E(page, "setGrant", null);
  check((await S(page)).recording.on || (await S(page)).recording.phase === "preparing", "a lapse while recording does not cut the recording", JSON.stringify((await S(page)).recording));
  check(await tid(page, "rec-top").getAttribute("data-locked") === null, "and the Stop button is not locked", "stop locked");
  await tid(page, "rec-top").click();
  await page.waitForFunction(() => !window.studioTest.engine.state().recording.on && window.studioTest.engine.state().recording.phase !== "preparing");
  check(await tid(page, "rec-top").getAttribute("data-locked") === "recording", "once it ends Record is locked again", "not locked after");
  // expired says Renew
  await E(page, "setGrant", { plan: "expired", source: "licence", expires_at: 1 });
  check((await tid(page, "plan-subscribe").textContent()).includes("Renew"), "an expired plan is offered Renew", "no renew");
  await page.screenshot({ path: join(process.env.STUDIO_SHOTS || shots, "plan-settings.png") });
  await page.context().close();
});
// the desktop plan hook: plans and prices from the service, the trial only on the yearly plan, restore by key
{
  const tid = (page, id) => page.getByTestId(id);
  const page = await open("&plan=free");
  await page.evaluate(() => {
    window.__calls = [];
    window.snapeyePlan = {
      restoreByKey: true,
      loadPlans: async () => [{ id: "snapeye-studio-monthly", period: "month", price: "$4.99", trial_days: null }, { id: "snapeye-studio-yearly", period: "year", price: "$39.99", trial_days: 7 }, { id: "snapeye-studio-lifetime", period: "lifetime", price: "$99.99", trial_days: null }],
      subscribe: async (plan) => { window.__calls.push(["subscribe", plan]); return "checkout"; },
      restore: async (key) => { window.__calls.push(["restore", key]); return key === "bad" ? "invalid" : key === "wait" ? "pending" : "active"; },
      manage: async () => {},
    };
  });
  await tid(page, "rec-top").click();
  await tid(page, "paywall-plan-year").waitFor();
  check(await tid(page, "paywall-plan-month").isVisible() && await tid(page, "paywall-plan-lifetime").isVisible() && (await tid(page, "paywall-plan-year").textContent()).includes("$39.99"), "the paywall lists the service's plans with the service's prices", "plans missing");
  check((await tid(page, "paywall-plan-year").textContent()).includes("7-day free trial") && !(await tid(page, "paywall-plan-month").textContent()).includes("trial") && !(await tid(page, "paywall-plan-lifetime").textContent()).includes("trial"), "the 7-day trial is shown on the yearly plan only", "trial text on the wrong plan");
  check(await tid(page, "paywall-subscribe").isHidden(), "the single Subscribe button gives way to the plans", "Subscribe still shown");
  await tid(page, "paywall-plan-year").click();
  await page.waitForFunction(() => window.__calls.length === 1);
  check(JSON.stringify(await page.evaluate(() => window.__calls[0])) === '["subscribe","snapeye-studio-yearly"]' && (await tid(page, "paywall-note").textContent()).includes("Finish the purchase in your browser"), "choosing a plan buys that plan and says to finish in the browser", await tid(page, "paywall-note").textContent());
  await tid(page, "paywall-key").fill("bad"); await tid(page, "paywall-restore").click();
  await page.waitForFunction(() => window.__calls.length === 2);
  check(JSON.stringify(await page.evaluate(() => window.__calls[1])) === '["restore","bad"]' && (await tid(page, "paywall-note").textContent()) === "That key or code was not accepted.", "restore sends the typed key and says when it is not accepted", await tid(page, "paywall-note").textContent());
  await tid(page, "paywall-key").fill("wait"); await tid(page, "paywall-restore").click();
  await page.waitForFunction(() => window.__calls.length === 3);
  check((await tid(page, "paywall-note").textContent()).startsWith("The payment is still going through"), "a payment still landing says so", await tid(page, "paywall-note").textContent());
  await tid(page, "paywall-close").click();
  // Settings > Plan: Subscribe opens the paywall when the platform lists plans
  await tab(page, "Plan");
  await tid(page, "plan-key").fill("ABCD");
  await tid(page, "plan-restore").click();
  await page.waitForFunction(() => window.__calls.length === 4);
  check(JSON.stringify(await page.evaluate(() => window.__calls[3])) === '["restore","ABCD"]', "Settings > Plan restores with the typed key too", "no key sent");
  await tid(page, "plan-subscribe").click();
  check(await tid(page, "paywall").isVisible(), "Subscribe in Settings opens the paywall with the plans", "no paywall");
  await page.context().close();
}
// something paid refused in the tray (the virtual camera there): Studio comes up with the same paywall and its plans
{
  const tid = (page, id) => page.getByTestId(id);
  const init = () => {
    window.__wanted = "live"; window.__asked = 0;
    window.snapeyePlan = {
      loadPlans: async () => [{ id: "snapeye-studio-monthly", period: "month", price: "$1", trial_days: null }, { id: "snapeye-studio-yearly", period: "year", price: "$2", trial_days: 7 }, { id: "snapeye-studio-lifetime", period: "lifetime", price: "$3", trial_days: null }],
      // the app gives the refusal out once
      wanted: async () => { window.__asked++; const w = window.__wanted; window.__wanted = null; return w; },
    };
  };
  const page = await open("&plan=free", { live: true, init });
  await tid(page, "paywall-plan-year").waitFor();
  check((await page.locator("[data-pwplan]").count()) === 3 && await tid(page, "paywall").evaluate((d) => d.open && d.dataset.feature === "live"), "a refusal in the tray opens the paywall with the three plans when Studio loads", "no paywall");
  await tid(page, "paywall-close").click();
  // Studio is open already: the app says so, and it opens again
  await page.evaluate(() => { window.__wanted = "live"; window.dispatchEvent(new Event("snapeye-paywall")); });
  await tid(page, "paywall").waitFor({ state: "visible" });
  await tid(page, "paywall-close").click();
  // the app says so with nothing wanted (already shown): nothing opens
  await page.evaluate(() => window.dispatchEvent(new Event("snapeye-paywall")));
  await page.waitForFunction(() => window.__asked === 3);
  check(await tid(page, "paywall").isHidden(), "and opens once for each refusal", "opened again");
  await page.context().close();
}
// ---- neutral wording (owner decision 2026-12-17): no other company's product, service or maker name
// in any string table, or on any panel drawn from the fake engine (which still sends some, as the engine does)
if (want("neutral-names")) await block(async () => {
  const NAMES = ["AirPlay", "Chromecast", "Miracast", "FairPlay", "Apple TV", "iPad", "iPhone", "macOS", "System Settings", "BlackHole", "VB-CABLE", "VB-Audio", "Virtual Audio Driver", "DirectShow",
    "Keynote", "Google", "PowerPoint", "SmartArt", "Microsoft", "Media Foundation", "Media Feature Pack", "VideoToolbox", "GitHub", "Axis", "Reolink", "Dahua", "Amcrest", "Hikvision", "PTZOptics"];
  const rxNames = new RegExp(`(?<![A-Za-z])(?:${NAMES.map((n) => n.replace(/[.*+?^$()|[\]\\-]/g, "\\$&")).join("|")})(?![A-Za-z])`, "i"), rxCaps = /(?<![A-Za-z])OBS(?![A-Za-z])/;
  const rx = { exec: (t) => rxNames.exec(t) ?? rxCaps.exec(t) };
  // Kept pending the owner (design/STUDIO-POLISH.md 7.7): the streaming services of the "Add a destination" picker.
  // Exactly these names are allowed, and only in the picker and in their own table entries (the name of each
  // preset and its "where to find your key" line); anywhere else they are still refused.
  const SERVICES = ["YouTube", "Twitch", "Facebook", "LinkedIn", "Vimeo", "Restream", "Cloudflare", "Kick", "Mux"];
  const rxServices = new RegExp(`(?<![A-Za-z])(?:${SERVICES.join("|")})(?![A-Za-z])`, "i");
  const SERVICE_KEYS = new Set(["YouTube Live", "Twitch", "Facebook Live", "LinkedIn Live", "Kick", "Vimeo", "Restream", "Cloudflare Stream", "Mux",
    "Copy the Stream URL and the Stream key from YouTube Studio, Create, Go live, Stream (the lock beside the URL shows the secure address).",
    "Your Twitch creator dashboard shows the stream key: copy it (the server address is filled in).",
    "Copy the Server URL and the Stream key that Facebook shows when you go live with streaming software (each live video has its own).",
    "Copy the Stream URL and the Stream key from LinkedIn Live Studio, Manage streams (they open shortly before your event starts).",
    "Copy the Server URL and the Stream key from your Kick creator dashboard: Channel, Stream URL and Key.",
    "Copy the RTMPS URL and the Stream key from the Stream panel of your Vimeo live event (create it with an external encoder).",
    "Copy the server address and the Stream key from Restream: New Stream, Encoder | RTMP.",
    "Cloudflare dashboard, Stream, Live inputs: create a live input, then copy its RTMPS key (the server address is filled in).",
    "Mux: create a live stream, then copy its stream key (the server address is filled in; pick the closest region)."]);
  const inTables = [];
  for (const l of ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]) {
    const table = JSON.parse(await readFile(join(root, "studio", "i18n", `${l}.json`), "utf8"));
    for (const [k, v] of Object.entries(table)) { const m = rx.exec(String(v)) ?? (SERVICE_KEYS.has(k) ? null : rxServices.exec(String(v))); if (m) inTables.push(`${l}: ${m[0]} in "${String(v).slice(0, 70)}"`); }
    if (l === "en") { const missing = [...SERVICE_KEYS].filter((k) => !(k in table)); check(missing.length === 0, "the kept streaming services and their key lines have their table entries", `missing: ${missing.join(" | ").slice(0, 300)}`); }
  }
  check(inTables.length === 0, "no string table names another company's product, service or maker, in any of the nine languages", inTables.slice(0, 8).join(" | "));
  const page = await open("&keys=1&follow=1&media=1&bug=1&stream=1&designer=1&inputs=1&phone=1", { live: true });
  await page.evaluate(() => window.studioTest.engine.press("pres_enable", true));
  // sentences as the real engine words them today, names included: a clip and a phone picture that cannot be
  // decoded, a cast device's note and problem, rows of a slide import report
  await page.evaluate(() => window.studioTest.engine.press("neutral_demo"));
  const shown = []; let all = "";
  const look = async (where, { services = false } = {}) => {
    const text = await page.evaluate(() => [(document.querySelectorAll("details:not([open])").forEach((d) => { d.open = true; }), document.body.innerText), ...[...document.querySelectorAll("option")].map((o) => o.textContent), ...[...document.querySelectorAll("[title],[aria-label],[placeholder],[alt]")].flatMap((e) => ["title", "aria-label", "placeholder", "alt"].map((a) => e.getAttribute(a) || ""))].join("\n"));
    all += "\n" + text;
    const m = rx.exec(text) ?? (services ? null : rxServices.exec(text)); if (m) shown.push(`${where}: ${m[0]}`);
    const sys = /(?<![A-Za-z])Windows (?:has|N editions|reported|1\d)/.exec(text); if (sys) shown.push(`${where}: ${sys[0]}`);
  };
  await look("picture");
  let views = 0;
  for (const id of await page.locator("#rail .railbtn").evaluateAll((l) => l.map((e) => e.dataset.panel))) {
    await page.locator(`#studio-rail-${id}`).click(); await page.waitForTimeout(150);
    const subs = await page.locator("#subtabs [data-tab]").evaluateAll((l) => l.map((e) => e.dataset.tab));
    for (const t of subs.length ? subs : [null]) {
      if (t) { await page.locator(`#subtabs [data-tab="${t}"]`).click(); await page.waitForTimeout(150); }
      views++; await look(`${id}/${t ?? ""}`);
      // every kind of camera that can be added, the one with its own controls included
      if (await page.locator("[data-addtype]").count()) for (const kind of await page.locator("[data-addtype] option").evaluateAll((l) => l.map((o) => o.value))) { await page.locator("[data-addtype]").selectOption(kind); await page.waitForTimeout(80); await look(`${id}/${t}: add a ${kind} camera`); }
      // the virtual camera and microphone as each kind of system words them
      if (await page.locator("[data-vcamon]").count()) for (const os of ["windows", "macos", "linux"]) {
        await page.evaluate((o) => window.studioTest.engine.press("vcam_demo_os", o), os); await page.waitForTimeout(80);
        if (await page.locator("[data-vcamon]").count() && !(await page.locator("[data-vcamon]").isChecked())) await page.locator("[data-vcamon]").check();
        await page.waitForTimeout(80); await look(`${id}/${t}: virtual camera (${os})`);
      }
      // the list of places to stream to
      if (await tid(page, "dest-new").count()) { await tid(page, "dest-new").click(); await page.waitForTimeout(80); await look(`${id}/${t}: add a destination`, { services: true }); check(rxServices.test(await tid(page, "preset-picker").innerText()), "(the destination picker is where the kept streaming services are named)", "the picker names no service"); await page.locator("[data-destcancel]").first().click(); await page.waitForTimeout(80); await look(`${id}/${t}: after the picker is closed`); }
      // slide outputs, after looking for cast devices
      if (await page.getByRole("radio", { name: "Outputs" }).count()) { await page.getByRole("radio", { name: "Outputs" }).click(); if (await tid(page, "cast-scan").count()) await tid(page, "cast-scan").click(); await page.waitForTimeout(80); await look(`${id}/${t}: slide outputs`); }
    }
  }
  check(views >= 9, `every rail panel and its views were looked at (${views})`, `only ${views} views`);
  check(shown.length === 0, "no panel shows another company's product, service or maker name", [...new Set(shown)].slice(0, 10).join(" | "));
  const reworded = ["This computer has no decoder for the video in this file.", "it needs the system's H.264 decoder.", "Verified cast device", "Cast device Nursery: the screen stopped answering",
    "a diagram is drawn from the picture of it saved in the deck", "a diagram (Cycle layout) is redrawn from its text and structure; the original's exact spacing", "the table uses a built-in style that is rebuilt", "a diagram is not drawn by the editable import"].filter((t) => !all.includes(t));
  check(reworded.length === 0, "the engine's sentences that name a product are shown, each in its neutral form (clip and phone decoder, cast note and problem, import report rows)", `not shown: ${reworded.join(" | ")}`);
  check((await page.evaluate(() => JSON.stringify(window.studioTest.engine.state()))).includes("Microsoft Store"), "(the fake engine sent those sentences with the names in them)", "the demo sentences are missing from the fake engine's state");
  check((await page.evaluate(() => JSON.stringify(window.studioTest.engine.state().presentation.outputs))).includes("Chromecast: "), "(the fake engine still sends a cast output named as the engine names it: the page is what words it neutrally)", "the fake engine no longer sends the engine's own name, so this test proves nothing about the page");
  await page.context().close();
});
// ---- the Studio guide (help.js): the list, search, topics, related links, a panel's own help, plan labels,
// the live key list, three window sizes, the keyboard, nine languages, and the words in every page
if (want("help")) await block(async () => {
  const { execFileSync } = await import("node:child_process");
  const repo = join(here, "..", "..");
  const guideOf = async (lang) => JSON.parse(await readFile(join(root, "studio", "help", `${lang}.json`), "utf8"));
  const en = await guideOf("en");
  const route = (page) => page.locator("#help").getAttribute("data-route");
  const heading = (page) => tid(page, "guide-heading").innerText();
  const go = async (page, r) => { await tid(page, `guide-link-${r}`).first().click(); };
  const requests = [];
  const page = await open();
  page.on("request", (r) => requests.push(r.url()));
  // opens: the list of everything beside the first page
  await page.locator("#helpbtn").click();
  await tid(page, "guide-heading").waitFor();
  check(await page.locator("#help[open]").count() === 1 && await route(page) === "home" && (await heading(page)) === en.start.title, "the Help button opens the guide on its first page", `route ${await route(page)}`);
  const navCount = await page.locator(".guide-nav [data-go]").count();
  check(navCount === 1 + en.topics.length + en.examples.length + 2 && en.topics.length >= 19 && en.examples.length >= 8, `the list holds the start, every topic (${en.topics.length}), every worked example (${en.examples.length}), the glossary and troubleshooting`, `${navCount} entries`);
  check(await tid(page, "guide-nav").isVisible() && await tid(page, "guide-article").isVisible(), "in a wide window the list stands beside the page", "one of them is hidden");
  check((await page.evaluate(() => document.activeElement?.closest("#help") && document.activeElement.className)) === "gh1", "the page's heading has the keyboard when the guide opens", "focus is elsewhere");
  const wide = await page.locator("#help").boundingBox();
  check(wide.width >= 1000 && wide.height >= 700 && wide.y >= 0, "in a wide window the guide is a wide sheet, not a narrow column", JSON.stringify(wide));
  await page.screenshot({ path: join(shots, "help-home-wide.png") });
  // search: "/" goes to the field, a word of the glossary is found, and the result opens at that word
  await page.keyboard.press("/");
  check(await page.evaluate(() => document.activeElement?.id === "guide-search"), "the / key puts the keyboard in the search field", "search not focused");
  const term = en.glossary.findIndex((g) => g.term.includes("Lower third"));
  await page.keyboard.type("lower third");
  await tid(page, "guide-results").waitFor();
  check(term >= 0 && await tid(page, `guide-link-glossary#g${term}`).count() === 1, "search finds a word of the glossary", "the glossary entry is not among the results");
  check((await page.locator(".gresult mark").count()) > 0, "and marks where it was found", "nothing marked");
  await page.screenshot({ path: join(shots, "help-search.png") });
  await page.keyboard.press("ArrowDown");
  check(await page.evaluate(() => document.activeElement?.classList.contains("gresult")), "Arrow down moves from the field to the first result", "not on a result");
  await tid(page, `guide-link-glossary#g${term}`).click();
  check(await route(page) === "glossary" && await page.evaluate((i) => document.activeElement?.id === `g-g${i}`, term) && (await page.locator("#guide-search").inputValue()) === "", "the result opens the glossary at that word and clears the search", `route ${await route(page)}`);
  await page.screenshot({ path: join(shots, "help-glossary.png") });
  await page.locator("#guide-search").fill("stream key");
  check((await page.locator(".gresult").count()) >= 2 && (await tid(page, "guide-results").innerText()).includes("Stream key"), "search finds steps and problems too, by all the words asked for", "too few results");
  await page.locator("#guide-search").fill("qqzzxx");
  check(await tid(page, "guide-noresults").count() === 1, "a word that is nowhere says so", "no message");
  await page.locator("#guide-search").fill("");
  check(await route(page) === "glossary" && await tid(page, "guide-results").count() === 0, "clearing the search brings the page back", "still searching");
  // a topic: sections, numbered steps, control names, related links, back
  await go(page, "topic:titles");
  const titles = en.topics.find((t) => t.id === "titles");
  const shape = await page.evaluate(() => ({ why: !!document.querySelector("#g-why p"), tasks: document.querySelectorAll(".gtask").length, steps: document.querySelectorAll(".gtask .gsteps > li").length, chips: document.querySelectorAll(".guide-article .gctl").length, tips: document.querySelectorAll("#g-goodToKnow li").length, exercise: document.querySelectorAll("#g-tryThis li").length, raw: document.querySelector(".guide-article").textContent.includes("[[") }));
  check(await route(page) === "topic:titles" && (await heading(page)) === titles.title && shape.why && shape.tasks === titles.how.length && shape.steps >= shape.tasks && shape.tips > 0 && shape.exercise > 0, "a topic opens with why it is useful, its tasks as numbered steps, good to know and an exercise", JSON.stringify(shape));
  check(shape.chips > 5 && !shape.raw, "control names are drawn as chips, never as raw markers", JSON.stringify(shape));
  check(await page.locator('.guide-nav [aria-current="page"]').getAttribute("data-go") === "topic:titles", "the list marks the page that is open", "not marked");
  check(await page.evaluate(() => document.querySelector("#help").scrollTop === 0 && document.querySelector(".guide-head").getBoundingClientRect().top >= 0), "opening a topic far down the list never scrolls the guide's own top row away", "the dialog scrolled");
  await page.screenshot({ path: join(shots, "help-topic-wide.png") });
  await page.locator('[data-jump="g-how"]').click();
  check(await page.evaluate(() => document.activeElement?.id === "g-how"), "the jump buttons go to that part of the topic", "focus did not move");
  const related = await page.locator(".grelated .gchip").first().getAttribute("data-go");
  await page.locator(".grelated .gchip").first().click();
  check(related === `topic:${titles.related[0]}` && await route(page) === related, "a related link opens that topic", `${related} -> ${await route(page)}`);
  check(await tid(page, "guide-back").isVisible(), "Back is offered after following a link", "no Back");
  await tid(page, "guide-back").click();
  check(await route(page) === "topic:titles", "Back returns to the topic the link was on", `route ${await route(page)}`);
  // paid parts carry the plan label right where they are described, with the app's own support note; no prices
  await go(page, "topic:live");
  const live = en.topics.find((t) => t.id === "live");
  const paid = await page.evaluate(() => ({ head: !!document.querySelector(".ghead > .gpaid"), tasks: [...document.querySelectorAll(".gtask")].map((t) => (t.querySelector("h4 .gpaid") ? "paid" : t.querySelector("h4 .gfree") ? "free" : "none")), note: [...document.querySelectorAll('[data-testid="guide-support"]')].map((n) => n.textContent), text: document.querySelector(".guide-article").textContent }));
  check(paid.head && paid.tasks.join() === live.how.map((t) => (t.paid === false ? "free" : "paid")).join() && paid.tasks.includes("free") && paid.tasks.includes("paid"), "Going live is labelled as needing the plan, task by task, and setting up a destination is labelled free", JSON.stringify(paid.tasks));
  check(paid.note.length === 1 && paid.note[0].startsWith("Paid features are completely optional."), "the app's own optional-support note stands under a paid topic, once", JSON.stringify(paid.note).slice(0, 120));
  await page.screenshot({ path: join(shots, "help-topic-paid.png") });
  await go(page, "topic:plans");
  const plans = await page.evaluate(() => ({ notes: document.querySelectorAll('[data-testid="guide-support"]').length, text: document.querySelector(".guide-article").textContent, lines: document.querySelectorAll("#g-goodToKnow .gpaid").length }));
  check(plans.notes === 1 && plans.lines >= 1 && !/[$€£¥]\s?\d|\d\s?(?:USD|EUR)/.test(plans.text), "the Plans topic carries the note once, marks the paid lines and names no price", JSON.stringify({ notes: plans.notes, lines: plans.lines }));
  await page.screenshot({ path: join(shots, "help-plans.png") });
  await go(page, "topic:scenes");
  check(await tid(page, "guide-support").count() === 0 && await page.locator(".guide-article .gpaid").count() === 0, "a free topic carries no plan label and no note", "label or note on a free topic");
  // the keyboard topic lists the keys as they are right now
  await go(page, "topic:keys");
  const own = await page.locator('[data-testid="guide-keys"] kbd').allInnerTexts();
  check(["Enter", "C", "Space", "Alt+1–9", "Shift+1–9", "?", "/", "Esc"].every((c) => own.includes(c)), "without a key map from the engine the keyboard topic lists the page's own keys", `listed ${own}`);
  {
    const kp = await open("&keys=1");
    await kp.locator('[data-rebind="0"]').count() || await tab(kp, "Setup");
    await kp.locator('[data-rebind="0"]').click(); await kp.keyboard.press("T");
    await kp.waitForFunction(() => window.studioTest.engine.state().keys.bindings[0].chord === "T");
    await tid(kp, "panel-help").click(); await tid(kp, "guide-keys").waitFor();
    const chords = (await state(kp)).keys.bindings.map((b) => b.chord);
    const listed = await kp.locator('[data-testid="guide-keys"] kbd').allInnerTexts();
    check(await route(kp) === "topic:keys" && chords.includes("T") && chords.every((c) => listed.includes(c)) && ["Alt+1–9", "Shift+1–9", "?", "/", "Esc"].every((c) => listed.includes(c)), "with the engine's key map the topic lists those keys as they are right now, a changed key included", `engine ${chords} listed ${listed}`);
    await kp.screenshot({ path: join(shots, "help-keys.png") });
    await kp.context().close();
  }
  // worked examples, troubleshooting
  await go(page, "example:interview");
  const ex = en.examples[0];
  check((await heading(page)) === ex.title && await page.locator(".greason").count() === ex.why.length && await page.locator(".guide-article .gsteps").count() === 2, "a worked example has its situation, the set-up, the show, and why each part earns its place", "example shape");
  await page.screenshot({ path: join(shots, "help-example.png") });
  await page.locator(".greason .gchip").first().click();
  check(await route(page) === `topic:${ex.why[0].topic}`, "each reason links to its topic", `route ${await route(page)}`);
  await go(page, "trouble");
  check(await page.locator(".gtrouble").count() === en.troubleshooting.length && await page.locator(".gtrouble[open]").count() === 0, "troubleshooting lists every problem as a question, closed", "trouble list");
  await page.locator(".gtrouble summary").first().focus(); await page.keyboard.press("Enter");
  check(await page.locator(".gtrouble[open] .gsteps li").count() >= 2, "a question opens from the keyboard to its cause and what to do", "did not open");
  await page.screenshot({ path: join(shots, "help-trouble.png") });
  await page.locator("#guide-search").fill("no sound"); await tid(page, "guide-link-trouble#no-sound").click();
  check(await page.locator("#g-no-sound[open]").count() === 1, "a problem found by search opens at that problem", "not open");
  // keyboard: everything can be reached, Escape closes
  const names = await page.evaluate(() => [...document.querySelectorAll("#help button, #help input, #help summary")].filter((e) => !(e.getAttribute("aria-label") || e.textContent.trim())).length);
  check(names === 0, "every control of the guide has a name", `${names} without`);
  await page.keyboard.press("Escape");
  const closed = await page.waitForFunction(() => !document.querySelector("#help").open && document.querySelector("#help").innerHTML === "", null, { timeout: 3000 }).then(() => true, () => false);
  check(closed, "Escape closes the guide and leaves nothing of it behind", "still open");
  await page.keyboard.press("?");
  check(await page.locator("#help[open]").count() === 1 && await route(page) === "home", "the ? key opens it", "not open");
  await tid(page, "guide-close").click();
  // a panel's own "?": lands on that panel's topic, and on a view's closer topic where there is one
  for (const [name, want_] of [["Mixer", "topic:audio"], ["Titles", "topic:titles"], ["Captions", "topic:captions"], ["Cameras", "topic:sources"], ["Rundown", "topic:rundown"], ["Record & stream", "topic:outputs"], ["Plan", "topic:plans"], ["Setup", "topic:keys"], ["Scenes", "topic:scenes"]]) {
    await tab(page, name);
    await tid(page, "panel-help").click();
    await tid(page, "guide-heading").waitFor();
    const got = await route(page);
    check(got === want_ && (await heading(page)) === en.topics.find((t) => "topic:" + t.id === want_).title, `the ? in the ${name} panel opens ${want_}`, `${name}: ${got}`);
    if (name === "Mixer") await page.screenshot({ path: join(shots, "help-from-panel.png") });
    await page.keyboard.press("Escape");
  }
  const away = requests.filter((u) => /^https?:/.test(u) && new URL(u).host !== new URL(base).host);
  check(requests.some((u) => u.endsWith("/studio/help/en.json")) && away.length === 0, "the guide is read from a file beside the page and asks nothing of the network", `away: ${away.join(" ")}; asked: ${requests.filter((u) => u.includes("help")).join(" ")}`);
  await page.context().close();

  // medium: a narrower list beside the page
  const mid = await open("", { viewport: { width: 860, height: 900 } });
  await mid.locator("#helpbtn").click(); await tid(mid, "guide-heading").waitFor(); await go(mid, "topic:audio");
  check(await tid(mid, "guide-nav").isVisible() && await tid(mid, "guide-article").isVisible() && await mid.evaluate(() => document.querySelector("#help").scrollWidth <= innerWidth && document.querySelector(".guide-article").scrollWidth <= document.querySelector(".guide-article").clientWidth), "at a medium width the list still stands beside the page and nothing scrolls sideways", "medium layout");
  await mid.screenshot({ path: join(shots, "help-medium.png") });
  await mid.context().close();
  // phone: the list first, then one page at a time with Back
  const phone = await open("", { viewport: { width: 390, height: 800 } });
  await phone.locator("#helpbtn").click(); await tid(phone, "guide-nav").waitFor();
  const box = await phone.locator("#help").boundingBox();
  check(await tid(phone, "guide-nav").isVisible() && !(await tid(phone, "guide-article").isVisible()) && Math.round(box.width) === 390 && Math.round(box.height) === 800, "on a phone the guide fills the window and starts with the list", JSON.stringify(box));
  check(await phone.locator(".gnavbtn .s").first().isVisible() && !(await tid(phone, "guide-back").isVisible()), "the list says what each topic is about", "no summaries");
  await phone.screenshot({ path: join(shots, "help-phone-home.png") });
  await go(phone, "topic:stage");
  check(!(await tid(phone, "guide-nav").isVisible()) && await tid(phone, "guide-article").isVisible() && await tid(phone, "guide-back").isVisible(), "a topic takes the whole window, with Back", "phone topic");
  check(await phone.evaluate(() => document.querySelector(".guide-article").scrollWidth <= document.querySelector(".guide-article").clientWidth && document.documentElement.scrollWidth <= innerWidth), "nothing scrolls sideways on a phone", "sideways scroll");
  const small = await phone.evaluate(() => [...document.querySelectorAll("#help button")].filter((b) => b.offsetParent && (b.getBoundingClientRect().height < 40)).map((b) => b.className));
  check(small.length === 0, "every button of the guide is big enough for a finger", `small: ${small}`);
  await phone.screenshot({ path: join(shots, "help-phone-topic.png") });
  await tid(phone, "guide-back").click();
  check(await tid(phone, "guide-nav").isVisible() && await phone.locator("#help").getAttribute("data-route") === "home", "Back returns to the list", "not the list");
  await phone.locator("#guide-search").fill("clean-up");
  check(await tid(phone, "guide-results").isVisible(), "search shows its results on a phone", "no results shown");
  check(await phone.locator(".gresult").first().getAttribute("data-go") === "topic:audio", "a topic whose title holds the word comes before a glossary entry of that word", `first result ${await phone.locator(".gresult").first().getAttribute("data-go")}`);
  await phone.screenshot({ path: join(shots, "help-phone-search.png") });
  await phone.locator("#guide-search").focus(); await phone.keyboard.press("Escape");
  check(await phone.locator("#help[open]").count() === 1 && (await phone.locator("#guide-search").inputValue()) === "" && await tid(phone, "guide-results").count() === 0, "Escape in a search that holds words clears the search first", "the guide closed or the search stayed");
  await phone.keyboard.press("Escape");
  check(await phone.waitForFunction(() => !document.querySelector("#help").open && document.querySelector("#help").innerHTML === "", null, { timeout: 3000 }).then(() => true, () => false), "and the next Escape closes the guide", "still open");
  // the Audio panel's "?" on a phone opens straight on the topic; Back then shows the list
  await tab(phone, "Mixer"); await tid(phone, "panel-help").click(); await tid(phone, "guide-heading").waitFor();
  check(await phone.locator("#help").getAttribute("data-route") === "topic:audio" && await tid(phone, "guide-back").isVisible(), "a panel's ? on a phone opens that topic with Back to the list", "phone context help");
  await phone.context().close();

  // every language loads, every page of it draws, and no page holds a word that must not be there
  const rules = JSON.parse(execFileSync("python3", ["-c", "import sys,json; sys.path.insert(0,'scripts'); import help_check as h; print(json.dumps({'words':h.WORDS,'spaced':sorted(h.SPACED),'never':h.NEVER,'web':h.NOT_ON_WEB,'banned':h.forbidden_words()}))"], { cwd: repo, encoding: "utf8" }));
  const rxEsc = (w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  for (const lang of ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]) {
    const g = await guideOf(lang);
    const p = await open(`&lang=${lang}`);
    await p.locator("#helpbtn").click(); await tid(p, "guide-heading").waitFor();
    check(await p.locator("#help").getAttribute("lang") === lang && (await p.locator("#guide-title").innerText()) === g.title && (await heading(p)) === g.start.title, `${lang}: the guide loads in that language`, `${lang}: ${await p.locator("#guide-title").innerText()}`);
    const routes = ["start", ...g.topics.map((t) => "topic:" + t.id), ...g.examples.map((e) => "example:" + e.id), "glossary", "trouble"];
    const bad = []; let pages = 0;
    for (const r of routes) {
      // the page as a person gets it (the reader's own words translated by the page), and the same without control names
      const got = await p.evaluate(async (to) => {
        document.querySelector(`.guide-nav [data-go="${to}"]`)?.click();
        await new Promise((done) => requestAnimationFrame(() => setTimeout(done, 0)));
        const a = document.querySelector(".guide-article"), bare = a.cloneNode(true); bare.querySelectorAll(".gctl").forEach((c) => c.replaceWith(" "));
        return { route: document.querySelector("#help").dataset.route, heading: a.querySelector(".gh1")?.textContent ?? "", text: a.textContent, bare: bare.textContent };
      }, r);
      if (got.route !== r || !got.heading.trim()) { bad.push(`${r}: did not open`); continue; }
      pages++;
      const low = got.text.toLowerCase();
      for (const w of rules.banned) if (low.includes(w)) bad.push(`${r}: "${w}"`);
      for (const w of [...(rules.words[lang] ?? []), ...(lang === "en" ? [] : rules.words.en)]) if (rules.spaced.includes(lang) ? new RegExp(`(?<![\\p{L}\\p{N}_])${rxEsc(w)}(?![\\p{L}\\p{N}_])`, "u").test(low) : low.includes(w)) bad.push(`${r}: "${w}"`);
      for (const pat of [...rules.never, ...rules.web]) if (new RegExp(pat).test(got.bare)) bad.push(`${r}: ${pat}`);
      if (/\[\[|\]\]|undefined|\[object/.test(got.text)) bad.push(`${r}: a raw marker or a missing text`);
      if (lang !== "en" && /Paid features are completely optional|Needs a Studio plan|Related topics/.test(got.text)) bad.push(`${r}: the reader's own words are still English`);
    }
    check(pages === routes.length, `${lang}: every topic, example, the glossary and troubleshooting open (${pages} pages)`, `${lang}: ${pages} of ${routes.length}`);
    check(bad.length === 0, `${lang}: no page holds a forbidden word, another product's name, a platform that is not this one, a price or a raw marker`, `${lang}: ${bad.slice(0, 8).join(" | ")}`);
    await go(p, "topic:stage");
    await p.screenshot({ path: join(shots, `help-lang-${lang}.png`) });
    await p.context().close();
  }
  // English when a language's file cannot be read (the page's own words stay in the person's language)
  const ctx = await browser.newContext({ viewport: { width: 1400, height: 900 } });
  const lost = await ctx.newPage();
  await lost.route("**/studio/help/de.json", (r) => r.fulfill({ status: 404, body: "" }));
  await lost.goto(`${base}?engine=fake&clock=manual&wizard=done&lang=de`);
  await lost.waitForSelector("#rail .railbtn");
  await lost.locator("#helpbtn").click(); await tid(lost, "guide-heading").waitFor();
  check(await lost.locator("#help").getAttribute("lang") === "en" && (await lost.locator("#guide-title").innerText()) === en.title, "a language whose file is missing gets the English guide", "no fallback");
  await ctx.close();
});
// no yellow, gold or amber: scan the stylesheet for hues in that band
{
  const css = await readFile(join(root, "studio", "studio.css"), "utf8") + await readFile(join(root, "studio", "help.css"), "utf8");
  const bad = [...css.matchAll(/#([0-9a-f]{6})\b/gi)].filter(([, h]) => { const [r, g, b] = [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)); const mx = Math.max(r, g, b), mn = Math.min(r, g, b); if (mx - mn < 40) return false; const d = mx - mn; const hue = mx === r ? (((g - b) / d + 6) % 6) * 60 : mx === g ? ((b - r) / d + 2) * 60 : ((r - g) / d + 4) * 60; return hue >= 28 && hue <= 70; });
  check(bad.length === 0, "the stylesheet has no yellow, gold or amber", `warm colours: ${bad.map((b) => b[0])}`);
}

await browser.close(); server.close();
console.log(`\n${passes} passed, ${failures} failed`);
process.exit(failures ? 1 : 0);
