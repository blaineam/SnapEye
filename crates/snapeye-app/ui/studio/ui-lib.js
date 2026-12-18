import { bugOverlay } from "./bug.js";
import { neutral } from "./neutral.js";
// Every piece of engine or user text goes through here on its way to the page; known engine sentences that
// name other companies' products are said neutrally first (neutral.js).
export const esc = (v) => neutral(v).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
export const user = (v) => `<span data-no-i18n>${esc(v)}</span>`;
export const COLORS = { cam1: "#3b6fd6", cam2: "#2b9a8a", cam3: "#8a4fd6", slides: "#d65a8a", bed: "#4a5568" };
export const colorOf = (id) => COLORS[id] || "#5a6a8a";
export const srcName = (s, id) => s.sources.find((x) => x.id === id)?.name ?? id;
export const sceneName = (s, id) => s.scenes.find((x) => x.id === id)?.name ?? id;
export const fmtTime = (ms) => { const t = Math.max(0, Math.floor(ms / 1000)); return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`; };
export const fmtSec = (ms) => `${Math.ceil(ms / 1000)} s`;
export const fmtBytes = (n) => (n > 1e9 ? (n / 1e9).toFixed(1) + " GB" : (n / 1e6).toFixed(1) + " MB");
export const sel = (name, options, value, attrs = "") => `<select ${attrs} aria-label="${esc(name)}">${options.map(([v, l, u]) => `<option value="${esc(v)}" ${v === value ? "selected" : ""}${u ? " data-no-i18n" : ""}>${esc(l)}</option>`).join("")}</select>`;

/** A monitor: the scene's layers drawn as placeholder pictures. The real engine replaces this with
 *  compositor frames; the layout (and the luma-key look) is what the page needs to show. */
export function layoutTiles(s, layoutId, sceneId) {
  const L = s.layouts?.find((l) => l.id === layoutId); if (!L) return "";
  const slots = s.sceneLayouts?.[sceneId]?.slots ?? {};
  return L.tiles.map((tl) => { const st = tl.style || {}, src = slots[tl.slot];
    return `<div data-kind="${esc(s.sources.find((x) => x.id === src)?.kind ?? "")}" class="lyr tile" data-slot="${esc(tl.slot)}" style="left:${tl.rect.x * 100}%;top:${tl.rect.y * 100}%;width:${tl.rect.w * 100}%;height:${tl.rect.h * 100}%;z-index:${tl.z};background-color:${src ? colorOf(src) : "#2a2f42"};border-radius:${(st.corner_radius || 0) * 100}cqw;${st.border ? `border:${Math.max(1, st.border.width * 300)}px solid ${st.border.color || "#fff"};` : ""}${st.shadow ? "box-shadow:0 .6cqw 1.6cqw rgba(0,0,0,.6);" : ""}${st.mirror ? "transform:scaleX(-1);" : ""}"><span class="${st.mirror ? "mirrored" : ""}">${st.label ? esc(src ? srcName(s, src) : tl.slot) : ""}</span></div>`; }).join("");
}
export function monitor(s, sceneId, kind, titles = true, extra = "") {
  const sc = s.scenes.find((x) => x.id === sceneId);
  const tiled = kind === "pgm" && s.layout?.active ? layoutTiles(s, s.layout.active, sceneId) : "";
  const layers = tiled ? "" : (sc?.layers ?? []).filter((l) => l.visible).map((l) => lyr(s, l)).join("");
  const t = titles && kind === "pgm" ? s.titlesOn.map((o) => lowerThird(s, o)).join("") : "";
  const c = s.captions;
  const cap = kind === "pgm" && c.enabled && c.burn && !c.hidden ? `<div class="caption ${c.position} ${c.size}" data-testid="caption-on-air">${esc(c.onAir)}</div>` : "";
  const tr = kind === "pgm" && s.transition.active ? `<span class="trans">${esc(s.transition.kind)}</span>` : "";
  const live = kind === "pgm" && sceneId === s.program ? "program" : kind !== "pgm" && sceneId === s.preview ? "preview" : "";
  return `<div class="mon ${kind}" data-scene="${esc(sceneId)}">${live ? `<img class="live" data-live="${live}" alt="">` : ""}${tiled}${layers}${t}${cap}${kind === "pgm" ? bugOverlay(s) : ""}${tr}<span class="tag"${sc ? " data-no-i18n" : ""}>${esc(sc?.name ?? "No scene")}</span>${extra}</div>`;
}
export const lyr = (s, l, extra = "") => `<div data-kind="${esc(s.sources.find((x) => x.id === l.source)?.kind ?? "")}" class="lyr ${l.luma || l.chroma?.on ? "keyed" : ""}" style="left:${l.rect.x * 100}%;top:${l.rect.y * 100}%;width:${l.rect.w * 100}%;height:${l.rect.h * 100}%;background-color:${colorOf(l.source)};opacity:${l.opacity}" ${extra} data-no-i18n>${esc(srcName(s, l.source))}</div>`;
export function lowerThird(s, o) {
  const tpl = s.titleTemplates.find((t) => t.id === o.template); const v = o.values || {};
  return `<div class="lowerthird" data-testid="title-on-air">${(v.name ?? v.text) != null ? user(v.name ?? v.text) : esc(tpl?.name)}${v.role ? `<small data-no-i18n>${esc(v.role)}</small>` : ""}</div>`;
}
export const originLine = (s) => {
  const e = s.log.at(-1); if (!e || e.origin === "engine") return "";
  const how = { auto: `<span class="auto">Auto-director</span>${s.director.lastReason && s.director.lastReason !== "Off" ? ": " + esc(s.director.lastReason) : ""}`, manual: "<b>You</b> (manual)", cue: "<b>Rundown</b>", standby: "<b>Standby</b> phrase" }[e.origin] || esc(e.origin);
  return `<span class="origin" data-testid="origin">Last change: ${how} → ${user(sceneName(s, e.scene))}</span>`;
};

/** Ask the system for a file: "image", "media", "deck" or "plugin". Resolves to the chosen paths
 *  (none when cancelled), or null when this page has no file window (a phone, a plain browser). */
export async function chooseFile(kind, multiple = false) {
  if (typeof window.studioPickFile === "function") return window.studioPickFile(kind, multiple);
  const inv = window.__TAURI__?.core?.invoke;
  if (!inv) return null;
  return inv("studio_pick_file", { kind, multiple });
}
export const canChoose = () => typeof window.studioPickFile === "function" || !!window.__TAURI__?.core?.invoke;

/* ---- shared pieces of the one design language (design/STUDIO-POLISH.md) ---- */
export const ICON = {
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  more: '<circle cx="5" cy="12" r="1.3"/><circle cx="12" cy="12" r="1.3"/><circle cx="19" cy="12" r="1.3"/>',
  edit: '<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  play: '<path d="M8 5l11 7-11 7z"/>',
  pause: '<path d="M8 5v14M16 5v14"/>',
  stop: '<rect x="6" y="6" width="12" height="12" rx="1.5"/>',
  tostart: '<path d="M6 5v14M19 5l-10 7 10 7z"/>',
  back: '<path d="M15 5l-7 7 7 7"/>',
  up: '<path d="M12 19V5M6 11l6-6 6 6"/>',
  down: '<path d="M12 5v14M6 13l6 6 6-6"/>',
  trash: '<path d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13"/>',
  eye: '<path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
  eyeoff: '<path d="M3 3l18 18M10.6 5.2A9.6 9.6 0 0 1 12 5c6 0 10 7 10 7a17 17 0 0 1-3.2 3.9M6.3 6.4A17 17 0 0 0 2 12s4 7 10 7a9.7 9.7 0 0 0 4-.9"/>',
  help: '<circle cx="12" cy="12" r="9"/><path d="M9.6 9.4a2.5 2.5 0 1 1 3.6 2.3c-.8.4-1.2 1-1.2 1.8M12 17h.01"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5h.01"/>',
  stack: '<rect x="3" y="4" width="13" height="9" rx="2"/><rect x="8" y="11" width="13" height="9" rx="2"/>',
  lock: '<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>',
};
export const icon = (name) => `<svg class="ic" viewBox="0 0 24 24" aria-hidden="true">${ICON[name] ?? ""}</svg>`;

/** One on/off setting: a fixed noun label on the left and the switch on the right. The label never
 *  changes with the state. `label` is HTML (use user() for a person's own words). */
export const switchRow = (label, on, attrs = "", { hint = "", disabled = false } = {}) =>
  `<label class="switch"><span class="switch-label">${label}${hint ? ` <span class="muted small">${hint}</span>` : ""}</span><input type="checkbox" role="switch" ${on ? "checked" : ""} ${disabled ? "disabled" : ""} ${attrs}></label>`;

/** The raw ids the engine uses, as words: layout slots, sizes, health. An unknown one is itself with a capital. */
const WORDS = { content: "Main content", bottom: "Bottom", top: "Top", small: "Small", medium: "Medium", large: "Large", good: "Good", ok: "Fair", poor: "Poor", offline: "Offline", matched: "Matched", drifted: "Drifted", reference: "Reference", unmatched: "Not matched" };
export const wordOf = (id) => { const k = String(id ?? ""), cam = /^cam(\d+)$/.exec(k); return cam ? `Camera ${cam[1]}` : WORDS[k] ?? (k ? k[0].toUpperCase() + k.slice(1).replace(/_/g, " ") : ""); };

/** A small menu under a button: [{id, label, run, destructive?, disabled?, user?}]. One at a time;
 *  it closes on a choice, a click elsewhere or Escape (which goes back to the button). */
let menuOff = null;
export function closeMenu() { menuOff?.(); }
export function openMenu(anchor, items, label = "More") {
  closeMenu();
  const m = document.createElement("div");
  m.className = "menu"; m.setAttribute("role", "menu"); m.setAttribute("aria-label", label); m.dataset.testid = "menu";
  for (const it of items) {
    const b = document.createElement("button");
    b.type = "button"; b.className = "menuitem" + (it.destructive ? " destructive" : ""); b.setAttribute("role", "menuitem"); b.dataset.testid = "menu-" + it.id; b.disabled = !!it.disabled;
    if (it.user) b.setAttribute("data-no-i18n", "");
    b.textContent = it.label;
    b.addEventListener("click", () => { closeMenu(); it.run(); });
    m.append(b);
  }
  document.body.append(m);
  const r = anchor.getBoundingClientRect();
  m.style.top = Math.max(8, Math.min(r.bottom + 4, innerHeight - m.offsetHeight - 8)) + "px";
  m.style.left = Math.max(8, Math.min(r.right - m.offsetWidth, innerWidth - m.offsetWidth - 8)) + "px";
  const own = () => [...m.querySelectorAll("button:not(:disabled)")];
  const away = (e) => { if (!m.contains(e.target)) closeMenu(); };
  const key = (e) => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMenu(); anchor.isConnected && anchor.focus(); return; }
    const d = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (!d) return;
    e.preventDefault(); e.stopPropagation();
    const l = own(), i = l.indexOf(document.activeElement); l[(i + d + l.length) % l.length]?.focus();
  };
  document.addEventListener("pointerdown", away, true); document.addEventListener("keydown", key, true);
  anchor.setAttribute("aria-expanded", "true");
  menuOff = () => { menuOff = null; document.removeEventListener("pointerdown", away, true); document.removeEventListener("keydown", key, true); m.remove(); anchor.removeAttribute("aria-expanded"); };
  own()[0]?.focus();
  return m;
}
