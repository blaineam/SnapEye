// Overlays other than designed titles: a banner, a news ticker, a countdown, a picture. Each one added
// has its own settings, goes on and off air, and can be deleted (design/STUDIO-PROTOCOL.md "Overlays").
import { esc, sel, chooseFile } from "./ui-lib.js";
import { ANCHORS } from "./designer.js";

const KIND_LABEL = { banner: "Banner", ticker: "News ticker", countdown: "Countdown", image: "Image or animation", comment: "Viewer comment", lower_third: "Lower third", social: "Social handle" };

const clockText = (c) => { const t = Math.max(0, Math.ceil((c?.left_ms ?? 0) / 1000)); return `${String(Math.floor(t / 60)).padStart(2, "0")}:${String(t % 60).padStart(2, "0")}`; };
function settings(o) {
  const f = o.fields ?? {};
  const words = (key, label) => `<label class="f">${label}<input type="text" data-ofield="${key}" value="${esc(f[key] ?? "")}" data-no-i18n-value></label>`;
  let more = "";
  if (o.kind === "banner") more = words("text", "Text");
  else if (o.kind === "ticker") more = `<label class="f">Items, one per line<textarea rows="4" data-oticker="items" data-no-i18n-value>${esc((o.ticker?.items ?? []).join("\n"))}</textarea></label>
    <label class="f">Speed <input type="range" min="2" max="40" step="1" value="${o.ticker?.speed_pct ?? 12}" data-oticker="speed_pct"></label>
    <label class="f">Direction ${sel("Direction", [["left", "Right to left"], ["right", "Left to right"]], o.ticker?.direction ?? "left", 'data-oticker="direction"')}</label>`;
  else if (o.kind === "countdown") {
    const ms = o.countdown?.duration_ms ?? 300000, time = `${Math.floor(ms / 60000)}:${String(Math.round((ms % 60000) / 1000)).padStart(2, "0")}`;
    more = `${words("label", "Label")}<label class="f">Time (minutes:seconds) <input type="text" inputmode="numeric" value="${time}" data-ocount style="width:90px" data-no-i18n-value></label>
      <label class="row small"><input type="checkbox" data-ohide0 ${o.countdown?.hide_at_zero ? "checked" : ""}> Take it down at zero</label>
      <label class="f">Words at zero <input type="text" data-ozero value="${esc(o.countdown?.zero_text ?? "")}" placeholder="We are live" data-no-i18n-value></label>
      <label class="row small"><input type="checkbox" data-omanual ${o.countdown?.manual_start ? "checked" : ""}> Wait for Start when it goes up</label>
      <div class="row wrap" data-testid="countdown-clock"><b data-no-i18n data-testid="countdown-left">${clockText(o.clock)}</b><span class="muted small">${o.clock?.paused ? "Paused" : o.clock?.at_zero ? "At zero" : o.clock?.running ? "Running" : "Stopped"}</span>
        <button class="btn small" data-oclock="countdown_start">Start</button><button class="btn small" data-oclock="countdown_pause">Pause</button><button class="btn small" data-oclock="countdown_reset">Reset</button><button class="btn small" data-oclock="countdown_restart">Restart</button></div>
      <p class="muted small" style="margin:0">Starts counting when you show it, unless it waits for Start. Hide it to reset.</p>`;
  } else if (o.kind === "image") more = `<div class="row"><button class="btn small" data-opick>Choose a picture</button><span class="small muted" data-no-i18n>${esc((o.image ?? "").split(/[\\/]/).pop())}</span></div>`;
  else more = Object.keys(f).map((k) => words(k, esc(k))).join("");
  const styled = ["banner", "ticker", "countdown", "lower_third", "social", "comment"].includes(o.kind);
  const style = styled ? `<div class="row wrap" data-testid="overlay-style"><label class="f">Text colour <input type="color" value="${o.text_color ?? "#ffffff"}" data-ocolor="text_color"></label>
    <label class="f">Background colour <input type="color" value="${o.bg_color ?? "#14182e"}" data-ocolor="bg_color"></label>
    <label class="f">Text size <input type="range" min="0.5" max="2" step="0.05" value="${o.text_scale ?? 1}" data-oscale></label>
    <button class="btn small quiet" data-ostylereset ${o.text_color || o.bg_color || (o.text_scale ?? 1) !== 1 ? "" : "disabled"}>Original look</button></div>` : "";
  const MOVES = [["none", "No movement"], ["fade", "Fade"], ["slide_left", "Slide from the left"], ["slide_right", "Slide from the right"], ["slide_up", "Slide up"], ["slide_down", "Slide down"], ["zoom", "Zoom"]];
  const timing = `<div class="row wrap" data-testid="overlay-timing"><label class="f">Entrance ${sel("Entrance", MOVES, o.anim_in ?? "fade", 'data-oanim="anim_in"')}</label><label class="f">Exit ${sel("Exit", MOVES, o.anim_out ?? "fade", 'data-oanim="anim_out"')}</label>
    <label class="f">Take it down by itself after (seconds, 0 for never) <input type="number" min="0" max="3600" step="1" value="${Math.round((o.hold_ms ?? 0) / 1000)}" data-ohold style="width:80px"></label>
    <label class="f">Opacity <input type="range" min="0.1" max="1" step="0.05" value="${o.opacity ?? 1}" data-oopacity></label></div>`;
  return `${more}${style}${timing}<div class="row wrap"><label class="f">Position ${sel("Position", ANCHORS, o.anchor ?? "bottom_left", "data-oanchor")}</label>
    <label class="f">Size <input type="range" min="5" max="100" step="1" value="${o.size_pct ?? 40}" data-osize></label></div>`;
}

export const overlaysView = {
  render(s) {
    const O = s.overlays;
    if (!O) return `<div class="card"><div class="empty">This engine has no overlays.</div></div>`;
    return `<div class="grid"><div class="card" data-testid="overlay-list"><h2>Overlays</h2>${O.items.length ? "" : `<p class="muted" data-testid="overlay-none">No overlays yet. Add a news ticker, a countdown or a banner below.</p>`}
      <div class="stack">${O.items.map((o) => `<div class="card inner" data-overlay="${esc(o.id)}" data-testid="overlay-${esc(o.id)}"><div class="row between"><b data-no-i18n>${esc(o.name)}</b>
        <span class="row"><span class="muted small">${KIND_LABEL[o.kind] ?? o.kind}</span><span class="pill ${o.on ? "onair" : ""}"><i></i>${o.on ? "On air" : "Off"}</span></span></div>
        <label class="f">Name <input type="text" data-oname value="${esc(o.name)}" data-no-i18n-value></label>${settings(o)}
        <div class="row"><button class="btn primary" data-otoggle data-testid="overlay-toggle">${o.on ? "Take off air" : "Show on air"}</button><button class="btn quiet" data-odelete data-testid="overlay-delete">Delete overlay</button></div></div>`).join("")}</div></div>
      <div class="card"><h2>Add an overlay</h2><div class="row">${sel("Add an overlay", O.presets.map((p) => [p.id, p.name]), O.presets[0]?.id ?? "", "data-oadd-kind")}<button class="btn primary" data-oadd data-testid="overlay-add">Add</button></div></div></div>`;
  },
  mount(main, s, ctx) {
    const O = s.overlays; if (!O) return;
    const send = ctx.send;
    main.querySelector("[data-oadd]")?.addEventListener("click", () => {
      const preset = main.querySelector("[data-oadd-kind]").value; if (!preset) return;
      let n = 1; while (O.items.some((o) => o.id === `${preset}-${n}`)) n++;
      send("overlay_add", { preset, id: `${preset}-${n}` });
    });
    main.querySelectorAll("[data-overlay]").forEach((card) => {
      const id = card.dataset.overlay, o = O.items.find((x) => x.id === id), q = (x) => card.querySelector(x), edit = (a) => send("overlay_edit", { id, ...a });
      q("[data-otoggle]").onclick = () => send(o.on ? "overlay_hide" : "overlay_show", { id });
      q("[data-odelete]").onclick = () => send("overlay_delete", { id });
      q("[data-oname]").onchange = (e) => e.target.value.trim() && edit({ name: e.target.value });
      card.querySelectorAll("[data-ofield]").forEach((i) => (i.onchange = () => edit({ fields: { [i.dataset.ofield]: i.value } })));
      const ticker = () => ({ items: q('[data-oticker="items"]').value.split("\n").map((x) => x.trim()).filter(Boolean), speed_pct: +q('[data-oticker="speed_pct"]').value, direction: q('[data-oticker="direction"]').value });
      card.querySelectorAll("[data-oticker]").forEach((i) => (i.onchange = () => edit({ ticker: ticker() })));
      // "2:30", "90" (seconds) or "1:02:03" are all understood
      const seconds = (t) => String(t).trim().split(":").reduce((a, p) => a * 60 + (+p || 0), 0);
      const count = () => ({ duration_ms: seconds(q("[data-ocount]").value) * 1000, hide_at_zero: q("[data-ohide0]").checked });
      q("[data-ocount]")?.addEventListener("change", () => edit({ countdown: count() }));
      q("[data-ohide0]")?.addEventListener("change", () => edit({ countdown: count() }));
      q("[data-ozero]")?.addEventListener("change", (e) => edit({ countdown: { zero_text: e.target.value.trim() || null } }));
      q("[data-omanual]")?.addEventListener("change", (e) => edit({ countdown: { manual_start: e.target.checked } }));
      card.querySelectorAll("[data-oclock]").forEach((b) => (b.onclick = () => send(b.dataset.oclock, { id })));
      card.querySelectorAll("[data-ocolor]").forEach((i) => (i.onchange = () => edit({ [i.dataset.ocolor]: i.value })));
      q("[data-oscale]")?.addEventListener("change", (e) => edit({ text_scale: +e.target.value }));
      q("[data-ostylereset]")?.addEventListener("click", () => edit({ text_color: null, bg_color: null, text_scale: null }));
      card.querySelectorAll("[data-oanim]").forEach((i) => (i.onchange = () => edit({ [i.dataset.oanim]: { kind: i.value, duration_ms: 400 } })));
      q("[data-ohold]")?.addEventListener("change", (e) => edit({ hold_ms: Math.max(0, +e.target.value || 0) * 1000 }));
      q("[data-oopacity]")?.addEventListener("change", (e) => edit({ opacity: +e.target.value }));
      q("[data-oanchor]").onchange = (e) => edit({ anchor: e.target.value });
      q("[data-osize]").onchange = (e) => edit({ size_pct: +e.target.value });
      q("[data-opick]")?.addEventListener("click", async () => { try { const [p] = (await chooseFile("image")) ?? []; if (p) edit({ image: p }); } catch (e) { ctx.fail(e); } });
    });
  },
};
