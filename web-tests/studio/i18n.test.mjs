// Localisation of the Studio page and the shell windows (crates/snapeye-app/ui, tables in
// ui/studio/i18n/<lang>.json). Three things are proven:
//  1. every table has the same keys and a translation for each, with the same {n} placeholders;
//  2. rendering every panel and view against the fake engine finds no English text without a table
//     entry (audit mode), so a new string fails here until all nine languages carry it;
//  3. the translator leaves a person's own text alone and does not slow the fast-updating parts.
// `node studio/i18n.test.mjs --harvest out.json` writes the English strings the page shows instead
// (the starting point for new tables).
import { chromium } from "playwright-core";
import http from "node:http";
import { readFile, writeFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const ui = join(here, "..", "..", "crates", "snapeye-app", "ui");
const LANGS = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"];
const harvest = process.argv.includes("--harvest") ? process.argv[process.argv.indexOf("--harvest") + 1] : null;
let failures = 0, passes = 0;
const check = (ok, good, bad) => { console.log(`${ok ? "ok  " : "FAIL"}  ${ok ? good : bad}`); ok ? passes++ : failures++; };

// ---- 1. the tables
const tables = {};
for (const l of LANGS) tables[l] = JSON.parse(await readFile(join(ui, "studio", "i18n", `${l}.json`), "utf8"));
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

// ---- 2. render everything, look for English with no entry
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".png": "image/png" };
const server = http.createServer(async (req, res) => {
  const p = normalize(decodeURIComponent(req.url.split("?")[0])).replace(/^(\.\.[/\\])+/, "");
  try { const b = await readFile(join(ui, p === "/" ? "index.html" : p)); res.writeHead(200, { "content-type": types[extname(p)] || "application/octet-stream" }); res.end(b); }
  catch { res.writeHead(404); res.end(); }
}).listen(0);
const port = server.address().port;
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM_PATH || undefined });
const studio = `http://127.0.0.1:${port}/studio/index.html?engine=fake&clock=manual`;

async function newPage(query, viewport = { width: 1400, height: 900 }, locale = "en-US") {
  const ctx = await browser.newContext({ viewport, locale });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => { console.log("page error:", e.message); failures++; });
  return page;
}
const used = new Set();
// What the page could not translate, noting on the way which entries it did use.
async function drain(page) {
  const got = await page.evaluate(() => ({ missing: [...window.__i18n.missing], used: [...window.__i18n.used] }));
  got.used.forEach((k) => used.add(k));
  return got.missing;
}
async function walkStudio(page) {
  await page.waitForSelector("#rail .railbtn");
  const seen = new Set();
  const snap = async () => { for (const s of await drain(page)) seen.add(s); };
  // the guide: its own words (not its content, which is already translated) on the first page, a paid topic, the key list and an empty search
  await page.locator("#helpbtn").click().catch(() => {}); await page.locator('[data-testid="guide-heading"]').waitFor({ timeout: 5000 }).catch(() => {}); await snap();
  for (const r of ["topic:live", "topic:keys"]) { await page.locator(`[data-testid="guide-link-${r}"]`).first().click({ timeout: 5000 }).catch(() => {}); await snap(); }
  await page.locator("#guide-search").fill("qqzzxx", { timeout: 5000 }).catch(() => {}); await snap();
  await page.locator('[data-testid="guide-close"]').click({ timeout: 5000 }).catch(() => page.keyboard.press("Escape"));   // Escape in a filled search only clears it
  await page.waitForFunction(() => !document.querySelector("#help")?.open, null, { timeout: 5000 }).catch(() => {});
  await page.locator("#previewmode").click().catch(() => {}); await snap(); await page.locator("#previewmode").click().catch(() => {});
  const rail = await page.locator("#rail .railbtn").count();
  for (let i = 0; i < rail; i++) {
    await page.locator("#rail .railbtn").nth(i).click(); await snap();
    const tabs = await page.locator("#subtabs [role=tab]").count();
    for (let j = 0; j < tabs; j++) { await page.locator("#subtabs [role=tab]").nth(j).click(); await snap();
      // open every disclosure and press nothing: states that need a press are reached by the studio suite
      await page.evaluate(() => document.querySelectorAll("details").forEach((d) => (d.open = true))); await snap(); }
  }
  return [...seen].sort();
}
const found = new Set();
for (const q of ["&wizard=done", "&wizard=done&live", "", "&wizard=done&remote=1&t=x", "&wizard=done&designer=1&inputs=1&samples=1", "&wizard=done&stream=1&bug=1&media=1&follow=1"]) {
  const page = await newPage(q);
  await page.goto(`${studio}&i18n=audit&lang=en${q}`);
  try { for (const s of await walkStudio(page)) found.add(s); } catch (e) { console.log("walk:", e.message.split("\n")[0]); }
  await page.context().close();
}
// Screens a walk through the tabs does not reach: they need a title made, a channel opened, a button pressed.
{
  const page = await newPage("");
  await page.goto(`${studio}&i18n=audit&lang=en&wizard=done&designer=1&inputs=1&samples=1`);
  await page.waitForSelector("#rail .railbtn");
  const snap = async () => { await page.waitForTimeout(60); for (const s of await drain(page)) found.add(s); };
  const press = async (sel) => { await page.locator(sel).first().click({ timeout: 5000 }); await snap(); };
  const area = async (panel, sub) => { await press(`#studio-rail-${panel}`); if (await page.locator(`#subtabs [role=tab]:has-text("${sub}")`).count()) await press(`#subtabs [role=tab]:has-text("${sub}")`); };
  await snap();                                                                     // the sample banner
  // a channel carrying sample sound, which the pretend engine never makes by itself
  await page.evaluate(() => { const e = window.studioTest.engine, base = e.state; e.state = () => { const s = base(); return s && { ...s, mixer: { ...s.mixer, channels: s.mixer.channels.map((c, i) => (i === 2 ? { ...c, deviceState: "demo" } : c)) } }; }; });
  await area("audio", "Mixer");
  await press('[data-testid="ch-add"]');
  for (const d of await page.locator("[data-chedit] > summary").all()) await d.click();
  await snap();
  // the title editor: a designed title with every kind of layer, each group of options, on air and off
  await area("titles", "Titles");
  const group = (g) => press(`[data-testid="title-group-${g}"]`);
  await press('[data-testid="title-add-lower-third-bar"]');
  await page.locator('[data-testid="design-canvas"]').waitFor();
  await snap();
  await group("layers");
  for (const kind of ["box", "text"]) await press(`[data-dkind="${kind}"]`);
  await page.evaluate(() => { window.studioPickFile = async () => ["C:\\Brand\\logo.png"]; });
  await press('[data-dkind="image"]');
  await group("look");
  for (const id of await page.locator('[data-testid="design-layer-chips"] [data-dlayer]').evaluateAll((l) => l.map((e) => e.dataset.dlayer))) {
    const chip = `[data-testid="design-layer-chips"] [data-dlayer="${id}"]`;
    if ((await page.locator(chip).getAttribute("aria-pressed")) !== "true") await press(chip); else await snap();
    if (await page.locator("[data-dfill]").count()) { await page.locator("[data-dfill]").selectOption("gradient"); await snap(); }
  }
  for (const g of ["text", "position", "timing", "layers"]) await group(g);
  const g = await page.locator('[data-testid="design-grip"]').boundingBox();
  await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2); await page.mouse.down(); await page.mouse.move(g.x + 90, g.y - 40, { steps: 4 }); await page.mouse.up();
  await snap();
  await group("position");                                                          // "Placed by hand…"
  await press('[data-testid="title-show"]');                                        // on air: the badge and the note
  await press('[data-testid="title-live-hide"]');
  await page.locator("[data-dsavename]").fill("Mine"); await press('[data-testid="title-save-preset"]');
  await press('[data-testid="title-done"]');
  await press('[data-testid^="title-preset-more-"]'); await page.keyboard.press("Escape");
  // every other kind of overlay, each group of its editor
  for (const preset of ["lower-third", "social-handle", "comment", "banner-top", "ticker-bottom", "countdown-corner", "image-corner"]) {
    await press(`[data-testid="title-add-${preset}"]`);
    await page.locator('[data-testid="title-editor"]').waitFor();
    for (const k of ["text", "look", "position", "timing"]) if (await page.locator(`[data-testid="title-group-${k}"]`).count()) await group(k);
    if (preset === "countdown-corner") for (const b of ["countdown-startpause", "countdown-startpause", "countdown-reset"]) await press(`[data-testid="${b}"]`);
    await press('[data-testid="title-done"]');
  }
  await press('[data-testid^="title-show-"]');                                      // Hide, and Hide all
  await press('[data-testid="title-hide-all"]');
  await press('[data-testid^="title-more-"]'); await press('[data-testid="menu-delete"]'); await press('[data-testid="confirm-no"]');
  // menus and questions elsewhere: a scene's menu, adding a source, the rundown's edit mode
  await press('[data-testid^="studio-strip-more-"]'); await press('[data-testid="menu-delete-scene"]'); await press('[data-testid="confirm-no"]');
  await area("scenes", "Scenes"); await press('[data-testid="scene-add-source"]'); await page.keyboard.press("Escape");
  // the rundown: running, the step editor with each of its fields, the question before a step is removed
  await area("rundown", "Rundown"); await press('[data-testid="rd-go"]'); await press('[data-cuearm="3"]'); await press('[data-testid="rd-edit"]');
  await press('[data-cueopen="0"]');
  for (const sel of ['[data-testid="step-titles-set"]', '[data-testid="step-auto"]', '[data-testid="step-duplicate"]']) if (await page.locator(sel).count()) await press(sel);
  await press('[data-testid="step-remove"]'); await press('[data-testid="confirm-no"]');
  await press('[data-testid="cue-add-empty"]'); await press('[data-testid="rd-edit"]');
  await press('[data-testid="demo-clear"]');
  await page.context().close();
}
// The rundown before it has a step, its examples, and a step that goes on by itself; Follow speech with no words.
{
  const page = await newPage("");
  await page.goto(`${studio}&i18n=audit&lang=en&wizard=done&norundown=1&media=1&bug=1&follow=1`);
  await page.waitForSelector("#rail .railbtn");
  const snap = async () => { await page.waitForTimeout(60); for (const s of await drain(page)) found.add(s); };
  const press = async (sel) => { await page.locator(sel).first().click({ timeout: 5000 }); await snap(); };
  await press("#studio-rail-rundown");
  if (await page.locator('#subtabs [data-tab="rundown"]').count()) await press('#subtabs [data-tab="rundown"]');
  await press('[data-testid="rd-example-interview"]');
  await press('[data-testid="step-auto"]'); await press('[data-testid="rd-edit"]');
  await press('[data-testid="rd-go"]');                                             // "Next in 10 s", and the next step is empty
  await press('[data-testid="rd-go"]'); await press('[data-testid="rd-go"]'); await press('[data-testid="rd-go"]');   // the end
  if (await page.locator('#subtabs [data-tab="follow"]').count()) await press('#subtabs [data-tab="follow"]');
  await page.context().close();
}
// The screens whose translations once vanished unnoticed must stay in this audit's reach: every
// entry of these fragments has to be shown by something above (short words are not recorded).
// Unreachable with the pretend engine: an engine without a designer, and a video this computer can't read.
const mustSee = async () => {
  const never = new Set(["This engine has no title designer.", "This computer can't read this video yet: {1}"]);
  const keys = [];
  for (const f of ["studio-desktop", "desktop-12-06", "trim-stills"]) keys.push(...Object.keys(JSON.parse(await readFile(join(ui, "studio", "i18n", "fragments", `${f}.json`), "utf8"))));
  return keys.filter((k) => !used.has(k) && !never.has(k) && /[A-Za-z]{3,}/.test(k));
};
// The shell windows call window.__TAURI__.core.invoke; a stub answers each command with the reply
// the Rust side gives (shapes read from the page scripts), so every state and text paints.
const PNG = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const settingsObj = (over = {}) => ({
  hotkeys: { screen: "Ctrl+Shift+3", region: "Ctrl+Shift+4", window: "Ctrl+Shift+5", record: "Ctrl+Shift+6", replay: "Ctrl+Shift+7" },
  destination: "desktop", folder: null, image_format: "png", show_thumbnail: true, capture_delay_seconds: 0, start_at_login: false,
  remote: { enabled: false }, captions: { enabled: false, library: null, model: null }, replay: { enabled: false, seconds: 30 },
  video: { fps: 30, show_cursor: true, hardware_encode: true, audio: { system_audio: true, microphone: false, separate_tracks: false, app: null, clean_microphone: false },
    webcam: { overlay: false, corner: "bottom_right", size_fraction: 0.2, save_separate_full_res: false }, game_mode: { enabled: false, fps: 60 } },
  ...over,
});
// Installed in the page before its scripts: replies[cmd] is the answer, {__seq: [...]} answers one
// call after another (the last repeats), {__throw: text} rejects; a few commands compute theirs.
function installStub(replies) {
  const calls = {}; window.__calls = [];
  const computed = {
    trim_plan: (a) => ({ method: a.startUs > 0 ? "reencode" : "copy", start_us: a.startUs, end_us: a.endUs, length_us: a.endUs - a.startUs }),
    markup_set: (a) => ({ can_undo: true, can_redo: false, doc: JSON.parse(a.doc) }),
    markup_undo: () => ({ can_undo: false, can_redo: true, doc: { shapes: [], crop: null } }),
    markup_redo: () => ({ can_undo: true, can_redo: false, doc: { shapes: [], crop: null } }),
  };
  window.__TAURI__ = {
    core: {
      convertFileSrc: (p) => "about:blank#" + p,
      invoke: async (cmd, args) => {
        window.__calls.push(cmd);
        let r = computed[cmd] ? computed[cmd](args || {}) : replies[cmd];
        if (r && r.__seq) { const n = calls[cmd] = (calls[cmd] ?? -1) + 1; r = r.__seq[Math.min(n, r.__seq.length - 1)]; }
        if (r && r.__throw) throw r.__throw;
        return r === undefined ? null : r;
      },
    },
    window: { getCurrentWindow: () => ({ close() { window.__closed = true; } }) },
  };
}
async function shellPage(name, replies, query = "") {
  const page = await newPage();
  await page.addInitScript(`(${installStub.toString()})(${JSON.stringify(replies)})`);
  await page.goto(`http://127.0.0.1:${port}/${name}.html?i18n=audit&lang=en${query}`);
  await page.waitForFunction(() => window.__i18n);
  await page.waitForTimeout(250);
  const snap = async () => { for (const s of await drain(page)) found.add(s); };
  return { page, snap };
}
const set = (page, sel, value) => page.evaluate(([s, v]) => { const e = document.querySelector(s); e.value = v; e.dispatchEvent(new Event("input", { bubbles: true })); e.dispatchEvent(new Event("change", { bubbles: true })); }, [sel, value]);
const tick = (page, sel, on) => page.evaluate(([s, v]) => { const e = document.querySelector(s); e.checked = v; e.dispatchEvent(new Event("change", { bubbles: true })); }, [sel, on]);

// settings: not installed, the phone remote on (first without a network, then paired), every message
{
  const apps = [{ name: "Spotify", pid: 1, playing: true }, { name: "Chrome", pid: 2, playing: false }];
  const s = settingsObj({ remote: { enabled: true }, video: { ...settingsObj().video, audio: { ...settingsObj().video.audio, app: "Zoom" } } });
  const { page, snap } = await shellPage("settings", {
    get_state: { settings: s, version: "1.4.0", installed: false }, list_audio_apps: apps, save_settings: null,
    remote_pair_code: { link: "snapeye://pair?v=2&h=192.168.1.20&p=8765&k=abc&c=def", qr: '<svg viewBox="0 0 2 2"><rect width="1" height="1"/></svg>', expiresIn: 120 },
    remote_cancel_code: null, remote_answer: null, remote_revoke: null, remote_remove_all: null, remote_reset: null,
    get_remote: { __seq: [{ running: false, error: "The phone remote couldn't start on port 8765: address in use" },
      { running: true, devices: [], pending: null, reused: false, keyInFile: false },
      { running: true, devices: [{ id: "a1", name: "Pixel", paired_at: 1796000000, last_used: 1796000000 }], pending: null, reused: true, keyInFile: true }] },
  });
  await snap();
  await page.locator('input[data-hk="screen"]').focus(); await page.keyboard.press("KeyA"); await snap();           // "Include Ctrl, Alt or Win"
  await page.keyboard.press("Control+KeyK"); await page.locator("#reset-hk").click();
  await page.locator('#dest button[data-v="folder"]').click(); await page.locator("#save").click(); await snap();    // "Choose a folder to save into."
  await set(page, "#folder", "C:\\Users\\me\\Pictures"); await page.locator("#save").click(); await page.waitForTimeout(100); await snap(); // "Saved."
  await page.locator("#remote-pair").click(); await page.waitForTimeout(100); await snap();
  await page.locator("#remote-copy").click(); await snap();
  await page.locator("#remote-cancel").click(); await page.locator("#remote-all").click(); await page.locator("#remote-reset").click(); await snap(); // "Click again to confirm"
  await page.evaluate(() => { document.getElementById("remote-ask").style.display = ""; }); await snap();
  await tick(page, "#remote", false); await tick(page, "#remote", true); await snap();                                // "Press Save to turn the remote on."
  await page.locator("#app-refresh").click(); await page.waitForTimeout(100); await snap();
  await page.context().close();
}
// settings: installed, nothing special
{
  const { page, snap } = await shellPage("settings", { get_state: { settings: settingsObj(), version: "1.4.0", installed: true }, list_audio_apps: [] });
  await snap(); await page.context().close();
}
// toolbar: the options panel open, with and without a headset
for (const vr of [{ ready: true, headset: "Valve Index" }, { ready: false }]) {
  const { page, snap } = await shellPage("toolbar", { get_state: { settings: settingsObj(), vr, micClean: true }, toolbar_resize: null, set_option: null, action: null });
  await snap(); await page.locator("#opts").click(); await page.waitForTimeout(100); await snap();
  await page.locator('[data-opt="destination"] button[data-v="clipboard"]').click(); await snap();
  await page.locator("#close").click(); await page.context().close();
}
// trim: a clip with sound; start moved off a keyframe (quick re-encode), too short, saved, and the playback labels
{
  const info = { path: "C:\\Videos\\clip.mp4", name: "clip.mp4", duration_us: 10_000_000, fps_num: 30, fps_den: 1, keyframes_us: [0, 2_000_000, 4_000_000], width: 1920, height: 1080, audio_tracks: 1 };
  const { page, snap } = await shellPage("trim", { trim_state: info, trim_apply: { method: "reencode", path: "C:\\Videos\\clip trimmed.mp4", seconds: 1.4 }, reveal: null });
  await page.waitForTimeout(200); await snap();
  await page.evaluate(() => setPlay(true)); await snap(); await page.evaluate(() => setPlay(false));
  await page.locator("#setOut").click(); await page.locator("#save").click(); await snap();                // the clip would be only ...
  await page.evaluate(() => { setOut(9e6); setIn(4.5e6); tick(); }); await page.waitForTimeout(250); await snap();
  await page.locator("#save").click(); await page.waitForTimeout(200); await snap();                      // Re-encoding... / Saved ...
  await page.context().close();
  const copy = await shellPage("trim", { trim_state: { ...info, audio_tracks: 0 }, trim_apply: { method: "copy", path: "C:\\Videos\\clip trimmed.mp4", seconds: 0.2 } });
  await copy.page.waitForTimeout(200); await copy.snap(); await copy.page.locator("#save").click(); await copy.page.waitForTimeout(200); await copy.snap();
  await copy.page.context().close();
}
// trim: marking moments, saving them and one frame, removing a mark
{
  const info = { path: "C:\\Videos\\clip.mp4", name: "clip.mp4", duration_us: 10_000_000, fps_num: 30, fps_den: 1, keyframes_us: [0], width: 1920, height: 1080, audio_tracks: 0 };
  const { page, snap } = await shellPage("trim", { trim_state: info, frames_save: { paths: ["C:\\Videos\\clip frame 01.png", "C:\\Videos\\clip frame 02.png"] }, still_markup: null });
  await page.waitForTimeout(200);
  await page.locator("#markBtn").click(); await page.evaluate(() => step(60)); await page.locator("#markBtn").click(); await snap();
  await page.locator("#saveMarks").click(); await page.waitForTimeout(200); await snap();                    // Saved 2 pictures, Mark up
  await page.locator("#frameBtn").click(); await page.waitForTimeout(200); await snap();
  await page.locator("#chips [aria-label]").first().click(); await snap();
  await page.context().close();
}
// trim: one saved picture, and asking to save with nothing marked
{
  const info = { path: "C:\\Videos\\clip.mp4", name: "clip.mp4", duration_us: 10_000_000, fps_num: 30, fps_den: 1, keyframes_us: [0], width: 1920, height: 1080, audio_tracks: 0 };
  const { page, snap } = await shellPage("trim", { trim_state: info, frames_save: { paths: ["C:\\Videos\\clip frame 01.png"] } });
  await page.waitForTimeout(200);
  await page.locator("#frameBtn").click(); await page.waitForTimeout(200); await snap();
  await page.evaluate(() => saveFrames([])); await snap();
  await page.context().close();
}
// markup: every tool, a crop, text, undo and the discard hint, a failed save
{
  const glyphs = Array.from({ length: 96 }, () => [0, 0, 0, 0, 0]);
  const { page, snap } = await shellPage("markup", { markup_state: { width: 400, height: 300, image: PNG, name: "Screenshot 1.png", glyphs, history: { can_undo: false, can_redo: false, doc: { shapes: [], crop: null } } },
    markup_finish: { __throw: "no space" } });
  await page.waitForFunction(() => window.__markupReady); await snap();
  for (const key of "arotHpbc") await page.keyboard.press(key === "H" ? "h" : key);
  await page.keyboard.press("2");
  const box = await page.locator("#view").boundingBox();
  await page.mouse.move(box.x + 10, box.y + 10); await page.mouse.down(); await page.mouse.move(box.x + 120, box.y + 90); await page.mouse.up();   // crop (tool c)
  await page.waitForTimeout(150); await snap();
  await page.keyboard.press("t"); await page.mouse.click(box.x + 30, box.y + 30); await page.keyboard.type("Hi"); await page.keyboard.press("Enter"); await snap();
  await page.keyboard.press("Escape"); await snap();                                                          // "Press Esc again to discard your changes"
  await page.keyboard.press("Control+KeyZ"); await page.waitForTimeout(100);
  await page.locator("#save").click(); await page.waitForTimeout(100); await snap();
  await page.context().close();
}
// captions and the preview card: every kind of toast
{
  const { page, snap } = await shellPage("captions", { get_caption: "Welcome to the show" }); await page.waitForTimeout(300); await snap(); await page.context().close();
}
for (const toast of [
  { kind: "image", title: "Screenshot saved", detail: "C:\\Pictures\\Screenshot 1.png", path: "C:\\Pictures\\Screenshot 1.png", data_url: PNG, markable: true },
  { kind: "image", title: "Copied to the clipboard", detail: "Paste it anywhere", path: null, data_url: PNG, markable: true },
  { kind: "image", title: "Markup saved", detail: "C:\\Pictures\\Screenshot 1 markup.png", path: "C:\\Pictures\\Screenshot 1 markup.png", data_url: PNG, markable: false },
  { kind: "video", title: "Recording saved", detail: "12s, 1920x1080, with system sound and microphone", path: "C:\\Videos\\Recording.mp4", data_url: null, markable: false },
  { kind: "error", title: "Couldn't capture", detail: "nothing to capture", path: null, data_url: null, markable: false },
]) {
  const { page, snap } = await shellPage("thumb", { get_toast: toast, reveal: null, markup_open_last: null, trim_open_last: null });
  await snap(); await page.context().close();
}
// File paths and the names the stubs hand out (a headset, an app, a file, a caption) are data, not interface text.
const DATA = new Set(["Valve Index", "Chrome", "Zoom (not running)", "clip.mp4", "Screenshot 1.png", "Welcome to the show", "no space"]);
for (const s of [...found]) if (/^[A-Za-z]:\\/.test(s) || DATA.has(s)) found.delete(s);
if (harvest) { await writeFile(harvest, JSON.stringify([...found].sort(), null, 1)); console.log(`harvested ${found.size} strings to ${harvest}`); }
else {
  // The fake engine's sample studio: names of cameras, scenes, sources and devices are data from design/demo-studio, not UI text.
  const SAMPLE = /^(?:cam\d|camera|content|image|screen|smart:\w+|Host mic|Room mic|Side mic|Desk|Lobby camera|Wide|Close-up|Side shot|Two-up|Mic \d+|Slides(?: .*)?|(?:Show )?Camera \d.*|.*ONVIF|.*Stage left.*)$/;
  const unknown = [...found].filter((s) => !(s in tables.en) && !SAMPLE.test(s));
  const unshown = await mustSee();
  check(!unshown.length, "the mixer, title designer, sample marks and stills screens are all rendered by this audit", `${unshown.length} never shown: ${unshown.join(" | ")}`);
  check(!unknown.length, "every English string the page shows has a table entry", `${unknown.length} English strings have no entry: ${unknown.slice(0, Number(process.env.I18N_SHOW || 12)).join(" | ")}`);
}
await browser.close(); server.close();
if (!harvest) { console.log(`${passes} passed, ${failures} failed`); process.exit(failures ? 1 : 0); }
