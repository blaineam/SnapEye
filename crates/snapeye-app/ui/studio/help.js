// The Studio guide: the in-app manual, drawn in the Help dialog.
//
// Content: ./help/<lang>.json, made by scripts/help_build.py from design/help/studio-guide.<lang>.json
// (rules in design/STUDIO-HELP.md). The files ship beside this page, so opening help reads a local
// file and never a service. The person's language is the page's; English when a file is missing.
//
// What is drawn: a list of everything (start, topics, worked examples, the glossary, troubleshooting),
// a search over all of it, and one page at a time with numbered steps. A control's name, written
// [[name]] in the content, is drawn as a quiet chip. Paid parts carry the guide's plan label, and
// the app's own optional-support note stands wherever the plan is described.
//
// Translation: the guide's text is already in the person's language, so every element that holds it
// is marked data-no-i18n. The few words of the reader itself (Back, Free, the key list, the note)
// are written in English like the rest of the page and translated by i18n.js.
import { optionalSupport } from "./plan.js";
import { what } from "./keys.js";
import { pickLanguage } from "./i18n/i18n.js";

/** The page's own keys when the engine brings no key map (the same ones studio.js listens for). */
export const BUILTIN_KEYS = [["Enter", "Take (the next scene goes on air)"], ["C", "Cut"], ["1–9", "Choose the next scene"], ["Space", "Next step"], ["B", "Previous step"], ["Shift+S", "Go to the standby card (you can undo it)"], ["Shift+R", "Start or stop recording"]];
/** Keys the page answers whatever the engine's map says. */
export const PAGE_KEYS = [["Shift+1–9", "Switch to that layout"], ["Alt+1–9", "Open a panel"], ["?", "Open this guide"], ["/", "Search the guide"], ["Esc", "Close"]];
/** The key list as it is right now: the engine's map when it has one, else the page's own keys. */
export const keyRows = (keys) => [...(keys?.bindings ? keys.bindings.map((b) => [b.chord, what(b)]) : BUILTIN_KEYS), ...PAGE_KEYS];

// Which topic a panel's "?" opens. A view inside a panel can have a closer topic than its panel.
const TAB_TOPIC = { cameras: "sources", captions: "captions", presentation: "slides", follow: "slides", edit: "recording", plan: "plans", setup: "keys", support: "privacy" };
const PANEL_ALIAS = { destinations: "outputs" };
/** The route for a panel (and the view open in it): its own topic, else the first topic that lists it. */
export function routeFor(guide, panel, tab) {
  const has = (id) => guide.topics.some((t) => t.id === id);
  if (tab && TAB_TOPIC[tab] && has(TAB_TOPIC[tab])) return "topic:" + TAB_TOPIC[tab];
  const p = PANEL_ALIAS[panel] ?? panel;
  if (!p) return "home";
  if (has(p)) return "topic:" + p;
  const t = guide.topics.find((x) => x.panels?.includes(p));
  return t ? "topic:" + t.id : "home";
}

const h = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const MARK = /\[\[(.+?)\]\]/g;
/** Guide text as HTML: escaped, with each [[control name]] as a chip. */
export const rich = (text) => h(text).replace(MARK, (_, name) => `<span class="gctl">${name}</span>`);
/** Guide text as plain words (for search). */
export const plain = (text) => String(text ?? "").replace(MARK, "$1");
const textOf = (it) => (typeof it === "string" ? it : it?.text ?? "");
const ICON = {
  lock: '<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/></svg>',
  back: '<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="M15 5l-7 7 7 7"/></svg>',
  close: '<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>',
  search: '<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/></svg>',
  go: '<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="M9 5l7 7-7 7"/></svg>',
};
// The plan label is the guide's own (labels.paid); in the list it is a lock with the same words for a screen reader.
const paidTag = (guide) => `<span class="gpaid">${ICON.lock}<span data-no-i18n>${h(guide.labels.paid)}</span></span>`;
const paidDot = (guide) => `<span class="gpaid dot">${ICON.lock}<span class="gsr" data-no-i18n>${h(guide.labels.paid)}</span></span>`;
const FREE = `<span class="gfree">Free</span>`;
const C = (text, tag = "span", attrs = "") => `<${tag} data-no-i18n${attrs ? " " + attrs : ""}>${rich(text)}</${tag}>`;
const link = (route, inner, cls = "glink", attrs = "") => `<button type="button" class="${cls}" data-go="${h(route)}" data-testid="guide-link-${h(route)}"${attrs}>${inner}</button>`;

/** One page of the guide as HTML. `env.keys` is the engine's key map (or null). */
export function page(guide, route, env = {}) {
  const L = guide.labels, [path, anchor] = route.split("#"), [kind, id] = path.split(":"), PAID = paidTag(guide);
  const st = { paid: false, note: false };   // did the page show a paid part, and did it carry the note already
  const note = () => { st.note = true; return `<p class="gsupport" data-testid="guide-support">${h(optionalSupport)}</p>`; };
  const keys = () => `<table class="gkeys" data-testid="guide-keys"><tbody>${keyRows(env.keys).map(([k, w]) => `<tr><td><kbd data-no-i18n>${h(k)}</kbd></td><td>${h(w)}</td></tr>`).join("")}</tbody></table>`;
  const insert = (name) => (name === "supportNote" ? note() : name === "keys" ? keys() : "");
  // An item is a line of text, a line with a paid mark, or a place where the app puts something of its own.
  const line = (it, tag) => {
    if (it && typeof it === "object" && it.insert) return tag === "li" ? `<li class="ginsert">${insert(it.insert)}</li>` : insert(it.insert);
    const paid = typeof it === "object" && it.paid === true; if (paid) st.paid = true;
    return `<${tag}>${C(textOf(it))}${paid ? PAID : ""}</${tag}>`;
  };
  const paras = (items) => (items ?? []).map((it) => line(it, "p")).join("");
  const steps = (items) => `<ol class="gsteps">${(items ?? []).map((it) => line(it, "li")).join("")}</ol>`;
  const bullets = (items) => `<ul class="gbullets">${(items ?? []).map((it) => line(it, "li")).join("")}</ul>`;
  const titleOf = (tid) => (tid === guide.start.id ? guide.start.title : guide.topics.find((t) => t.id === tid)?.title);
  const routeOf = (tid) => (tid === guide.start.id ? "start" : "topic:" + tid);
  const chips = (ids, label) => (ids?.length ? `<section class="grelated"><h3>${label}</h3><div class="gchips">${ids.filter(titleOf).map((t) => link(routeOf(t), C(titleOf(t)) + ICON.go, "gchip")).join("")}</div></section>` : "");
  const more = (tid) => (tid && titleOf(tid) ? link(routeOf(tid), C(titleOf(tid)) + ICON.go, "gchip") : "");
  const head = (title, summary, paid) => { if (paid) st.paid = true; return `<header class="ghead"><h2 class="gh1" tabindex="-1" data-testid="guide-heading">${C(title)}</h2>${paid ? PAID : ""}${summary ? C(summary, "p", 'class="glead"') : ""}</header>`; };
  let out = "", title = guide.title;

  if (kind === "topic" && guide.topics.some((t) => t.id === id)) {
    const t = guide.topics.find((x) => x.id === id); title = t.title;
    const parts = [["why", t.why?.length], ["how", t.how?.length], ["goodToKnow", t.goodToKnow?.length], ["tryThis", t.tryThis?.length]].filter(([, n]) => n);
    out = head(t.title, t.summary, t.paid)
      + `<div class="gjump" role="group">${parts.map(([k]) => `<button type="button" class="gjumpbtn" data-jump="g-${k}">${C(L[k])}</button>`).join("")}</div>`
      + (t.why?.length ? `<section id="g-why" class="gwhy" tabindex="-1"><h3>${C(L.why)}</h3>${paras(t.why)}</section>` : "")
      + (t.how?.length ? `<section id="g-how" tabindex="-1"><h3>${C(L.how)}</h3>${t.how.map((task, i) => {
        // In a paid topic every task needs the plan unless it says it is free; elsewhere only a marked one does.
        const paid = task.paid === true || (t.paid && task.paid !== false); if (task.paid === true) st.paid = true;
        return `<section class="gtask" id="g-t${i}" tabindex="-1"><h4>${C(task.title)}${paid ? PAID : t.paid ? FREE : ""}</h4>${steps(task.steps)}${task.insert ? insert(task.insert) : ""}</section>`;
      }).join("")}</section>` : "")
      + (t.goodToKnow?.length ? `<section id="g-goodToKnow" tabindex="-1"><h3>${C(L.goodToKnow)}</h3>${bullets(t.goodToKnow)}</section>` : "")
      + (t.tryThis?.length ? `<section id="g-tryThis" class="gtry" tabindex="-1"><h3>${C(L.tryThis)}</h3>${steps(t.tryThis)}</section>` : "")
      + chips(t.related, C(L.related));
  } else if (kind === "example" && guide.examples.some((e) => e.id === id)) {
    const e = guide.examples.find((x) => x.id === id); title = e.title;
    out = `<p class="gkicker">${C(L.examples)}</p>` + head(e.title, e.situation, e.paid)
      + `<section><h3>${C(L.setup)}</h3>${steps(e.setup)}</section>`
      + `<section><h3>${C(L.show)}</h3>${steps(e.show)}</section>`
      + `<section class="gwhyeach"><h3>${C(L.whyEach)}</h3>${(e.why ?? []).map((w) => `<div class="greason"><h4>${C(w.feature)}</h4>${C(w.text, "p")}${more(w.topic)}</div>`).join("")}</section>`
      + chips(e.uses, C(L.topics));
  } else if (kind === "glossary") {
    title = L.glossary;
    out = head(L.glossary) + `<dl class="gglossary">${guide.glossary.map((g, i) => `<div class="gterm" id="g-g${i}" tabindex="-1"><dt>${C(g.term)}</dt><dd>${C(g.text, "p")}${g.insert ? insert(g.insert) : ""}${more(g.topic)}</dd></div>`).join("")}</dl>`;
  } else if (kind === "trouble") {
    title = L.troubleshooting;
    out = head(L.troubleshooting) + guide.troubleshooting.map((x) => `<details class="gtrouble" id="g-${h(x.id)}" data-testid="guide-trouble-${h(x.id)}"${anchor === x.id ? " open" : ""}><summary>${C(x.question)}</summary><h4>${C(L.cause)}</h4>${C(x.cause, "p")}<h4>${C(L.fix)}</h4>${steps(x.fix)}${more(x.topic)}</details>`).join("");
  } else {   // start (and home on a wide window, where the list stands beside it)
    const s = guide.start; title = s.title;
    out = head(s.title, s.summary) + s.sections.map((sec) => `<section><h3>${C(sec.title)}</h3>${sec.steps ? steps(sec.steps) : paras(sec.body)}</section>`).join("") + chips(s.related, C(L.related));
  }
  if (st.paid && !st.note) out += note();
  return { title, html: out };
}

/** The list of everything in the guide. */
export function nav(guide, route) {
  const L = guide.labels, here = route.split("#")[0];
  const row = (r, title, summary, paid) => `<li>${link(r, `<span class="t">${C(title)}${paid ? paidDot(guide) : ""}</span>${summary ? C(summary, "span", 'class="s"') : ""}`, "gnavbtn", here === r ? ' aria-current="page"' : "")}</li>`;
  return `<ul class="gnavlist">${row("start", guide.start.title, guide.start.summary)}</ul>`
    + `<h2>${C(L.topics)}</h2><ul class="gnavlist">${guide.topics.map((t) => row("topic:" + t.id, t.title, t.summary, t.paid)).join("")}</ul>`
    + `<h2>${C(L.examples)}</h2><ul class="gnavlist">${guide.examples.map((e) => row("example:" + e.id, e.title, "", e.paid)).join("")}</ul>`
    + `<ul class="gnavlist gnavmore">${row("glossary", L.glossary)}${row("trouble", L.troubleshooting)}</ul>`;
}

// ---- search: every topic, task, example, word and problem; all words of the question must be there
// Marks that sit on a letter are dropped so "camara" finds "cámara"; the NFC at the end puts Korean syllables back together,
// so a word never matches half a syllable.
const fold = (s) => String(s).normalize("NFD").replace(/[̀-ͯ]/g, "").normalize("NFC").toLocaleLowerCase();
/** `text` folded, and for every folded character where it began in `text` (one more at the end). */
function foldMap(text) {
  let folded = "", at = 0; const map = [];
  for (const ch of text) { const f = fold(ch); for (let k = 0; k < f.length; k++) map.push(at); folded += f; at += ch.length; }
  map.push(at);
  return [folded, map];
}
const join = (items) => (items ?? []).map((it) => plain(textOf(it))).join(" ");
/** Everything that can be found, built once per guide. */
export function entries(guide) {
  const L = guide.labels, out = [];
  const add = (route, kind, title, text, weight) => out.push({ route, kind, title: plain(title), text: plain(text), ft: fold(plain(title)), fx: fold(plain(text)), weight });
  const s = guide.start;
  add("start", L.start, s.title, s.summary + " " + s.sections.map((x) => x.title + " " + join(x.body) + " " + join(x.steps)).join(" "), 2);
  for (const t of guide.topics) {
    add("topic:" + t.id, L.topics, t.title, [t.summary, join(t.why), join(t.goodToKnow), join(t.tryThis)].join(" "), 40);
    (t.how ?? []).forEach((task, i) => add(`topic:${t.id}#t${i}`, t.title, task.title, join(task.steps), 3));
  }
  for (const e of guide.examples) add("example:" + e.id, L.examples, e.title, [e.situation, join(e.setup), join(e.show), (e.why ?? []).map((w) => w.feature + " " + w.text).join(" ")].join(" "), 2);
  guide.glossary.forEach((g, i) => add("glossary#g" + i, L.glossary, g.term, g.text, 3));
  for (const x of guide.troubleshooting) add("trouble#" + x.id, L.troubleshooting, x.question, x.cause + " " + join(x.fix), 3);
  return out;
}
/** The entries that hold every word of `q`, best first. */
export function search(list, q) {
  const words = fold(q).split(/\s+/).filter(Boolean); if (!words.length) return [];
  const hits = [];
  for (const e of list) {
    let score = e.weight;
    for (const w of words) { if (e.ft.includes(w)) score += e.ft === w ? 30 : e.ft.startsWith(w) ? 14 : 10; else if (e.fx.includes(w)) score += 1; else { score = -1; break; } }
    if (score >= 0) hits.push({ e, score });
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, 40).map((x) => x.e);
}
/** A piece of the entry's text around the first word found, with every place a word was found marked (accents ignored, as in the search). */
function snippet(e, q) {
  const words = fold(q).split(/\s+/).filter(Boolean), [ft, map] = foldMap(e.text);
  let at = -1; for (const w of words) { at = ft.indexOf(w); if (at >= 0) break; }
  const from = Math.max(0, (at >= 0 ? map[at] : 0) - 50), to = Math.min(e.text.length, from + 150);
  const ranges = [];
  for (const w of words) for (let i = ft.indexOf(w); i >= 0; i = ft.indexOf(w, i + w.length)) ranges.push([map[i], map[i + w.length]]);
  ranges.sort((a, b) => a[0] - b[0]);
  let out = (from > 0 ? "…" : ""), pos = from;
  for (const [a, b] of ranges) {
    const x = Math.max(a, pos), y = Math.min(b, to);
    if (y <= x) continue;
    out += h(e.text.slice(pos, x)) + `<mark>${h(e.text.slice(x, y))}</mark>`; pos = y;
  }
  return out + h(e.text.slice(pos, to)) + (to < e.text.length ? "…" : "");
}
/** The search results as HTML. */
export function results(guide, list, q) {
  const found = search(list, q);
  return `<header class="ghead"><h2 class="gh1" tabindex="-1" data-testid="guide-heading">${C(guide.labels.search)}</h2></header>`
    + (found.length ? `<ul class="gresults" data-testid="guide-results">${found.map((e) => `<li>${link(e.route, `<span class="k" data-no-i18n>${h(e.kind)}</span><span class="t" data-no-i18n>${h(e.title)}</span><span class="s" data-no-i18n>${snippet(e, q)}</span>`, "gresult")}</li>`).join("")}</ul>`
      : `<p class="muted" data-testid="guide-noresults">Nothing found. Try another word.</p>`);
}

// ---- the dialog
const cache = new Map();
/** The guide in `lang` (one of the nine codes), English when that file cannot be read. Read once. */
export function loadGuide(lang) {
  if (!cache.has(lang)) cache.set(lang, fetch(new URL(`./help/${lang}.json`, import.meta.url)).then((r) => { if (!r.ok) throw new Error(`${lang}.json: ${r.status}`); return r.json(); })
    .catch((e) => { if (lang === "en") { cache.delete(lang); throw e; } return loadGuide("en"); }));
  return cache.get(lang);
}
if (typeof document !== "undefined" && !document.querySelector("link[data-guide-css]")) {
  const css = document.createElement("link"); css.rel = "stylesheet"; css.href = new URL("./help.css", import.meta.url).href; css.setAttribute("data-guide-css", ""); document.head.append(css);
}

/**
 * Open the guide in `dialog`. With `panel` (and the view `tab` open in it) it opens that panel's topic;
 * with `route` that page; else the start. `keys()` gives the engine's key map as it is at that moment.
 */
export async function openGuide({ dialog, panel = null, tab = null, route = null, keys = () => null, lang = null } = {}) {
  const d = dialog; if (!d) return;
  d.classList.add("guide");
  d.innerHTML = `<div class="guide-wait" role="status" aria-live="polite"></div>`;
  if (!d.open) d.showModal();
  let guide;
  try { guide = await loadGuide(pickLanguage(lang || document.documentElement.lang || "en")); }
  catch { d.innerHTML = `<p role="alert" data-testid="guide-error">The guide could not be loaded.</p><form method="dialog" class="row end"><button class="btn quiet">Close</button></form>`; return; }
  const list = entries(guide), stack = [];
  let at = route ?? (panel ? routeFor(guide, panel, tab) : "home"), q = "";
  d.lang = guide.language;
  d.innerHTML = `<header class="guide-head">
      <button type="button" class="btn quiet icon" data-guide-back data-testid="guide-back" aria-label="Back" title="Back">${ICON.back}</button>
      <h1 class="guide-title" id="guide-title" data-no-i18n>${h(guide.title)}</h1>
      <label class="guide-search">${ICON.search}<input type="search" id="guide-search" data-testid="guide-search" placeholder="Search the guide" aria-label="Search the guide" autocomplete="off" spellcheck="false" enterkeyhint="search"><kbd aria-hidden="true">/</kbd></label>
      <button type="button" class="btn quiet icon" data-guide-close data-testid="guide-close" aria-label="Close" title="Close (Esc)">${ICON.close}</button>
    </header>
    <div class="guide-body"><nav class="guide-nav" data-testid="guide-nav" aria-labelledby="guide-title"></nav><article class="guide-article" data-testid="guide-article"></article></div>`;
  const $ = (s) => d.querySelector(s), navEl = $(".guide-nav"), art = $(".guide-article"), input = $("#guide-search");
  // Scrolling moves only the list or the page, never the dialog around them.
  const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
  const bring = (box, el, smooth = false) => box.scrollTo({ top: box.scrollTop + el.getBoundingClientRect().top - box.getBoundingClientRect().top - 12, behavior: smooth && !calm() ? "smooth" : "auto" });
  const draw = (focus) => {
    const [path, anchor] = at.split("#"), searching = !!q.trim();
    d.dataset.route = path; d.dataset.view = searching || path !== "home" ? "page" : "home";
    d.dataset.back = stack.length ? "stack" : path === "home" ? "none" : "home";
    navEl.innerHTML = nav(guide, path === "home" ? "start" : path);
    art.innerHTML = searching ? results(guide, list, q) : page(guide, at, { keys: keys() }).html;
    art.scrollTop = 0;
    if (searching || !focus) return;
    const target = anchor && art.querySelector(`#g-${CSS.escape(anchor)}`);
    if (target) { bring(art, target); (target.querySelector("summary") ?? target).focus({ preventScroll: true }); }
    else if (path === "home" && getComputedStyle(art).display === "none") navEl.querySelector("button")?.focus({ preventScroll: true });
    else art.querySelector(".gh1")?.focus({ preventScroll: true });
    const cur = navEl.querySelector("[aria-current]");
    if (cur && (cur.getBoundingClientRect().top < navEl.getBoundingClientRect().top || cur.getBoundingClientRect().bottom > navEl.getBoundingClientRect().bottom)) bring(navEl, cur);
  };
  const go = (to) => { if (to !== at || q) { if (!q) stack.push(at); q = ""; input.value = ""; at = to; } draw(true); };
  const back = () => { if (q) { q = ""; input.value = ""; } else at = stack.pop() ?? "home"; draw(true); };
  d.onclick = (e) => {
    const g = e.target.closest("[data-go]"); if (g) { go(g.dataset.go); return; }
    const j = e.target.closest("[data-jump]"); if (j) { const s = art.querySelector("#" + j.dataset.jump); if (s) { bring(art, s, true); s.focus({ preventScroll: true }); } return; }
    if (e.target.closest("[data-guide-back]")) { back(); return; }
    if (e.target.closest("[data-guide-close]")) d.close();
  };
  input.oninput = () => { q = input.value; draw(false); };
  input.onkeydown = (e) => {
    // Escape in a search that holds words clears the search; the next Escape closes the guide.
    if (e.key === "Escape" && input.value) { e.preventDefault(); e.stopPropagation(); input.value = ""; q = ""; draw(false); return; }
    if (e.key === "ArrowDown" || e.key === "Enter") { const first = art.querySelector(".gresult"); if (first) { e.preventDefault(); first.focus(); } }
  };
  d.onkeydown = (e) => {
    if (e.key === "/" && !e.target.closest("input, textarea") && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); input.focus(); input.select(); }
    else if (e.altKey && e.key === "ArrowLeft" && d.dataset.back !== "none") { e.preventDefault(); back(); }
  };
  // "close" arrives a moment after the dialog closes: if the guide was opened again by then, leave it alone.
  d.onclose = () => { if (d.open) return; d.classList.remove("guide"); d.innerHTML = ""; delete d.dataset.route; delete d.dataset.view; delete d.dataset.back; d.removeAttribute("lang"); };
  draw(true);
}
