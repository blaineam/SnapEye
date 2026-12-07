import { bugOverlay } from "./bug.js";
export const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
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
export function monitor(s, sceneId, kind, titles = true) {
  const sc = s.scenes.find((x) => x.id === sceneId);
  const tiled = kind === "pgm" && s.layout?.active ? layoutTiles(s, s.layout.active, sceneId) : "";
  const layers = tiled ? "" : (sc?.layers ?? []).filter((l) => l.visible).map((l) => lyr(s, l)).join("");
  const t = titles && kind === "pgm" ? s.titlesOn.map((o) => lowerThird(s, o)).join("") : "";
  const c = s.captions;
  const cap = kind === "pgm" && c.enabled && c.burn && !c.hidden ? `<div class="caption ${c.position} ${c.size}" data-testid="caption-on-air">${esc(c.onAir)}</div>` : "";
  const tr = kind === "pgm" && s.transition.active ? `<span class="trans">${esc(s.transition.kind)}</span>` : "";
  const live = kind === "pgm" && sceneId === s.program ? "program" : kind !== "pgm" && sceneId === s.preview ? "preview" : "";
  return `<div class="mon ${kind}" data-scene="${esc(sceneId)}">${live ? `<img class="live" data-live="${live}" alt="">` : ""}${tiled}${layers}${t}${cap}${kind === "pgm" ? bugOverlay(s) : ""}${tr}<span class="tag"${sc ? " data-no-i18n" : ""}>${esc(sc?.name ?? "No scene")}</span></div>`;
}
export const lyr = (s, l, extra = "") => `<div data-kind="${esc(s.sources.find((x) => x.id === l.source)?.kind ?? "")}" class="lyr ${l.luma || l.chroma?.on ? "keyed" : ""}" style="left:${l.rect.x * 100}%;top:${l.rect.y * 100}%;width:${l.rect.w * 100}%;height:${l.rect.h * 100}%;background-color:${colorOf(l.source)};opacity:${l.opacity}" ${extra} data-no-i18n>${esc(srcName(s, l.source))}</div>`;
export function lowerThird(s, o) {
  const tpl = s.titleTemplates.find((t) => t.id === o.template); const v = o.values || {};
  return `<div class="lowerthird" data-testid="title-on-air">${(v.name ?? v.text) != null ? user(v.name ?? v.text) : esc(tpl?.name)}${v.role ? `<small data-no-i18n>${esc(v.role)}</small>` : ""}</div>`;
}
export const originLine = (s) => {
  const e = s.log.at(-1); if (!e || e.origin === "engine") return "";
  const how = { auto: `<span class="auto">Auto-director</span>${s.director.lastReason && s.director.lastReason !== "Off" ? ": " + esc(s.director.lastReason) : ""}`, manual: "<b>You</b> (manual)", cue: "<b>Cue</b>", standby: "<b>Standby</b> phrase" }[e.origin] || esc(e.origin);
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
