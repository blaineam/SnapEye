// Keyboard cue input: a map from key chords to control ids. The engine owns the map (the same
// studio-core KeyMap the app uses); the page only turns a key press into a chord, asks the engine
// to press whatever is bound to it, and offers a settings card to rebind.
import { esc } from "./ui-lib.js";

const MODS = ["Ctrl", "Alt", "Shift", "Meta"];

/** The same canonical spelling as studio-core's keys::normalise; null when not a chord. */
export function normalise(chord) {
  if (chord === " ") return "Space";
  const parts = String(chord).split("+").map((p) => p.trim());
  const key = parts.pop();
  if (!key) return null;
  const flags = new Set();
  for (const m of parts) {
    const l = m.toLowerCase();
    if (l === "ctrl" || l === "control") flags.add("Ctrl"); else if (l === "alt" || l === "option") flags.add("Alt");
    else if (l === "shift") flags.add("Shift"); else if (["meta", "cmd", "command", "win", "super"].includes(l)) flags.add("Meta"); else return null;
  }
  const k = [...key].length === 1 ? key.toUpperCase() : key[0].toUpperCase() + key.slice(1).toLowerCase();
  return [...MODS.filter((m) => flags.has(m)), k].join("+");
}

/** The chord a keyboard event is, or null for a bare modifier. */
export function chordOf(e) {
  if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return null;
  let key = e.key === " " ? "Space" : e.key;
  if (e.shiftKey && /^Digit\d$/.test(e.code || "")) key = e.code.slice(5); // Shift+1, not "!"
  return normalise([e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Meta", key].filter(Boolean).join("+"));
}

export function bound(keys, chord) { return keys?.bindings?.find((b) => b.chord === chord) ?? null; }

const NICE = { take: "Take", go: "Next step", back: "Previous step", hide_titles: "Hide titles", record: "Start or stop recording", cut: "Cut", auto: "Auto-director on/off", standby: "Standby card" };
export const what = (b) => (b.press.startsWith("preview:") ? `Preview ${b.press.slice(8)}` : NICE[b.press] ?? b.press);

export function keysCard(s) {
  const k = s.keys; if (!k) return "";
  return `<div class="card" data-testid="keys-card" style="max-width:900px;margin:16px auto"><h2>Keyboard</h2>
    <p class="muted small">Press a key to run its control. Click a key to choose another one.</p>
    <table class="keytable"><tbody>${k.bindings.map((b, i) => `<tr data-testid="key-row-${i}"><td><button class="btn small" data-rebind="${i}" aria-label="Change the key for ${esc(what(b))}"><kbd>${esc(b.chord)}</kbd></button></td><td>${esc(what(b))}${k.unknown?.includes(b.press) ? ` <span class="pill warn"><i></i>not available</span>` : ""}</td><td><button class="btn small" data-unbind="${i}" aria-label="Remove ${esc(b.chord)}">Remove</button></td></tr>`).join("")}</tbody></table>
    <div class="row"><select data-addpress aria-label="Control to bind">${(k.offered ?? []).map((p) => `<option value="${esc(p)}">${esc(what({ press: p }))}</option>`).join("")}</select>
    <button class="btn small" data-addkey data-testid="key-add">Add a key</button><button class="btn small" data-keysreset data-testid="keys-reset">Back to the usual keys</button></div>
    <p class="muted small" data-keyhint role="status">${esc(s.keysHint ?? "")}</p></div>`;
}

export function mountKeys(main, s, ctx) {
  const hint = (t) => { const el = main.querySelector("[data-keyhint]"); if (el) el.textContent = t; };
  const capture = (then) => {
    hint("Press the key you want, or Escape to cancel…");
    const on = (e) => { e.preventDefault(); e.stopPropagation(); const c = chordOf(e); if (!c) return; document.removeEventListener("keydown", on, true); ctx.ui.capturing = false; if (e.key === "Escape") { hint(""); return; } then(c); };
    ctx.ui.capturing = true; document.addEventListener("keydown", on, true);
  };
  const save = (bindings) => ctx.send("keys_set", { bindings: bindings.map(({ chord, press, arg }) => ({ chord, press, ...(arg != null ? { arg } : {}) })) });
  main.querySelectorAll("[data-rebind]").forEach((b) => b.addEventListener("click", () => capture((c) => { const list = s.keys.bindings.map((x) => ({ ...x })); list[+b.dataset.rebind].chord = c; save(list); })));
  main.querySelectorAll("[data-unbind]").forEach((b) => b.addEventListener("click", () => save(s.keys.bindings.filter((_, i) => i !== +b.dataset.unbind))));
  main.querySelector("[data-addkey]")?.addEventListener("click", () => { const press = main.querySelector("[data-addpress]").value; if (press) capture((c) => save([...s.keys.bindings, { chord: c, press }])); });
  main.querySelector("[data-keysreset]")?.addEventListener("click", () => ctx.send("keys_reset"));
}
