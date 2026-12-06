// Translates what the page shows. The pages write English; this module swaps it for the person's
// language after rendering, so no render code carries translation calls and engine-supplied text
// (control labels, preset names, error texts) is covered by the same tables.
//
// Tables: one JSON file per language next to this module (de.json ...), keyed by the English text.
// A key may hold placeholders {1} {2} ... that match any text (numbers, names); the translation
// repeats them in its own order. The nine languages: en de es fr it ja ko pt-BR zh-Hans (en is the
// source and needs no table). Language: ?lang=, else the browser's, else English.
// Text a person typed (a scene or file name) is left alone unless it equals a key exactly.
// Audit mode (?i18n=audit): English text with no table entry is collected in window.__i18n.missing,
// and the entries the page did use in window.__i18n.used (so a test can prove a screen was shown).

export const LANGUAGES = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"];
const ATTRS = ["aria-label", "title", "placeholder", "alt", "aria-description", "aria-roledescription"];
const SKIP = new Set(["SCRIPT", "STYLE", "TEXTAREA", "CODE", "PRE"]);

export function pickLanguage(want) {
  const w = String(want || "").toLowerCase();
  if (w.startsWith("zh")) return "zh-Hans";
  if (w.startsWith("pt")) return "pt-BR";
  return LANGUAGES.find((l) => l.toLowerCase() === w.split("-")[0]) || "en";
}

const norm = (s) => s.replace(/\s+/g, " ").trim();
const rx = (s) => s.replace(/[.*+?^$()|[\]\\]/g, "\\$&");

/** A matcher over one table: exact keys in a Map, placeholder keys as anchored patterns. */
export function compile(table, hit = () => {}) {
  const exact = new Map(); const patterns = [];
  for (const [k, v] of Object.entries(table)) {
    if (/\{\d+\}/.test(k)) {
      const order = []; const src = rx(norm(k)).replace(/\\?\{(\d+)\\?\}/g, (_, n) => { order.push(+n); return "(.+?)"; });
      patterns.push({ re: new RegExp(`^${src}$`, "s"), order, to: v, key: k });
    } else exact.set(norm(k), v);
  }
  const t = (s) => {
    const key = norm(s);
    if (exact.has(key)) return exact.get(key);
    for (const p of patterns) {
      const m = p.re.exec(key); if (!m) continue;
      const got = {}; p.order.forEach((n, i) => { got[n] = t(m[i + 1]) ?? m[i + 1]; });
      return p.to.replace(/\{(\d+)\}/g, (_, n) => got[n] ?? "");
    }
    return undefined;
  };
  // For a key that already carries {n} for the parts to keep: the table's own wording for it, untouched.
  const exactOrPattern = (key) => {
    if (exact.has(key)) return exact.get(key);
    for (const p of patterns) { const m = p.re.exec(key); if (!m) continue;
      const got = {}; p.order.forEach((n, i) => { got[n] = m[i + 1]; });
      return p.to.replace(/\{(\d+)\}/g, (_, n) => got[n] ?? ""); }
    return undefined;
  };
  const has = (s) => {
    const key = norm(s);
    if (exact.has(key)) { hit(key); return true; }
    const p = patterns.find((q) => q.re.test(key)); if (p) hit(p.key);
    return !!p;
  };
  return { t, exactOrPattern, has };
}

let table = null; let known = null; let observer = null;
const original = new WeakMap(); // node or element -> {text} or {attr: english}
const letters = (s) => /[A-Za-z]{3,}/.test(s.replace(/\b\d+(?:\.\d+)?\s?(?:dB|ms|fps|kbps|Mbps|px|Hz|kHz|s)\b/g, ""));
export const missing = new Set();
const used = new Set();

function text(node) {
  if (!node.parentElement || SKIP.has(node.parentElement.tagName) || node.parentElement.closest("[data-no-i18n]")) return;
  const now = node.data; const rec = original.get(node);
  if (rec && now === rec.shown) return; // our own write
  const lead = now.match(/^\s*/)[0]; const trail = now.match(/\s*$/)[0];
  const body = norm(now); if (!body) return;
  const to = table?.t(body);
  if (to !== undefined) { const shown = lead + to + trail; original.set(node, { en: now, shown }); if (node.data !== shown) node.data = shown; }
  else { original.delete(node); if (known && letters(body) && !known.has(body)) missing.add(body); }
}
function attrs(el) {
  for (const a of ATTRS) {
    if (!el.hasAttribute(a)) continue;
    let rec = original.get(el); rec = rec || {}; original.set(el, rec);
    const now = el.getAttribute(a);
    if (rec[a] && now === rec[a].shown) continue;
    const to = table?.t(now);
    if (to !== undefined) { rec[a] = { en: now, shown: to }; el.setAttribute(a, to); }
    else { delete rec[a]; if (known && now.trim() && letters(now) && !known.has(norm(now))) missing.add(norm(now)); }
  }
}
// A sentence with a person's own text inside it ("Scene <span data-no-i18n>Wide</span> is live"):
// the marked parts become {1} {2} ... in the key, and the translation is rebuilt around the same elements.
function mixed(el) {
  const kids = [...el.childNodes];
  const table_ = table || known; // English audit: match against the English keys, so the same sentences are checked
  if (!table_ || !kids.some((k) => k.nodeType === 1 && k.hasAttribute("data-no-i18n")) || !kids.some((k) => k.nodeType === 3 && k.data.trim())) return false;
  if (kids.some((k) => k.nodeType === 1 && !k.hasAttribute("data-no-i18n"))) return false;
  const users = []; let key = "";
  for (const k of kids) key += k.nodeType === 3 ? k.data : (users.push(k), `{${users.length}}`);
  const k2 = norm(key); if (!/[A-Za-z]/.test(k2.replace(/\{\d+\}/g, ""))) return false;
  const to = table_.exactOrPattern(k2, users.map((u) => `\u0001${users.indexOf(u) + 1}\u0001`));
  if (known && !known.has(k2) && letters(k2.replace(/\{\d+\}/g, ""))) missing.add(k2);
  if (to === undefined) return false;
  const parts = to.split(/(\{\d+\})/);
  el.replaceChildren(...parts.map((p) => {
    const m = /^\{(\d+)\}$/.exec(p); if (m) return users[+m[1] - 1] || "";
    const n = document.createTextNode(p); original.set(n, { en: key, shown: p }); return n;
  }));
  return true;
}
function walk(root) {
  if (root.nodeType === 3) return text(root);
  if (root.nodeType !== 1 && root.nodeType !== 11) return;
  if (root.nodeType === 1) { if (SKIP.has(root.tagName) || root.closest?.("[data-no-i18n]")) return; attrs(root); }
  if (root.nodeType === 1 && mixed(root)) return;
  for (const n of root.childNodes) walk(n);
}
const all = (root) => { walk(root); root.querySelectorAll?.("[aria-label],[title],[placeholder],[alt]").forEach(attrs); };

async function load(lang) {
  const res = await fetch(new URL(`./${lang}.json`, import.meta.url));
  if (!res.ok) throw new Error(`${lang}.json: ${res.status}`);
  return res.json();
}

/** Load the tables and start translating `root` (default: the whole document) as it changes. */
export async function start({ lang, root = document, audit = false, tables = null } = {}) {
  const params = new URLSearchParams(location.search);
  lang = pickLanguage(lang || params.get("lang") || navigator.language);
  audit = audit || params.get("i18n") === "audit";
  try {
    table = tables ? compile(tables[lang] || {}) : lang === "en" ? null : compile(await load(lang));
    if (audit) known = compile(tables ? tables.en || {} : await load("en"), (k) => used.add(k));
  } catch (e) { console.warn("i18n:", e); table = null; }
  document.documentElement.lang = lang;
  window.__i18n = { lang, missing, used, translate: (s) => table?.t(s) ?? s };
  const body = root.documentElement || root;
  const pass = (n) => { observer?.disconnect(); all(n); observer?.observe(body, OPTS); };
  const OPTS = { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRS };
  observer = new MutationObserver((list) => {
    observer.disconnect();
    for (const m of list) {
      if (m.type === "childList") m.addedNodes.forEach((n) => all(n));
      else if (m.type === "characterData") text(m.target);
      else if (m.type === "attributes") attrs(m.target);
    }
    observer.observe(body, OPTS);
  });
  pass(body);
  if (table && document.title) { const t = table.t(document.title); if (t) document.title = t; }
  return lang;
}
