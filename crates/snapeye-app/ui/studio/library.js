// Saved set-ups: rundowns, shows and looks (presets) you saved. Each can be saved from what is
// running now, opened or applied, and deleted.
import { esc } from "./ui-lib.js";

const count = (n, w) => (n === 1 ? `1 ${w}` : `${n} ${w}s`);

const SECTIONS = [
  { key: "rundowns", title: "Saved rundowns", none: "No rundowns saved yet.", save: "rundown_save", saveLabel: "Save the rundown as", use: ["rundown_load", "Load", "name"], del: ["rundown_delete", "name"], label: (x) => x.name, info: (x) => [count(x.cues, "step")] },
  { key: "shows", title: "Shows", none: "No shows yet.", save: "show_add", saveLabel: "New show called", saveKey: "title", use: ["show_open", "Open", "id"], del: ["show_delete", "id"], label: (x) => x.title, info: () => [] },
  { key: "presets", title: "Looks", none: "No looks saved yet.", save: "preset_save", saveLabel: "Save the scenes and rundown as", use: ["preset_apply", "Apply", "id"], del: ["preset_delete", "id"], label: (x) => x.name, info: (x) => [count(x.scenes, "scene"), count(x.cues, "step")] },
];

export const libraryView = {
  render(s) {
    const L = s.library;
    return `<div class="grid">${SECTIONS.map((c) => `<div class="card" data-testid="lib-${c.key}"><h2>${c.title}</h2>
      ${L[c.key].length ? "" : `<p class="muted" data-testid="lib-${c.key}-none">${c.none}</p>`}
      <div class="stack">${L[c.key].map((x) => `<div class="row between" data-lib="${c.key}" data-key="${esc(x[c.use[2]])}"><span><b data-no-i18n>${esc(c.label(x))}</b> ${x.active || x.open ? `<span class="pill onair"><i></i><span>In use</span></span>` : ""} ${c.info(x).map((t) => `<span class="muted small">${esc(t)}</span>`).join(" ")}</span>
        <span class="row"><button class="btn small" data-libuse>${c.use[1]}</button><button class="btn small destructive" data-libdel>Delete…</button></span></div>`).join("")}</div>
      <div class="row" style="margin-top:10px"><input type="text" maxlength="60" placeholder="${c.saveLabel}" aria-label="${c.saveLabel}" data-libname="${c.key}" data-no-i18n-value><button class="btn small" data-libsave="${c.key}">Save</button></div></div>`).join("")}</div>`;
  },
  mount(main, s, ctx) {
    for (const c of SECTIONS) {
      main.querySelector(`[data-libsave="${c.key}"]`).onclick = () => {
        const i = main.querySelector(`[data-libname="${c.key}"]`), n = i.value.trim(); if (!n) return;
        ctx.send(c.save, { [c.saveKey ?? "name"]: n });
      };
    }
    main.querySelectorAll("[data-lib]").forEach((row) => {
      const c = SECTIONS.find((x) => x.key === row.dataset.lib), k = row.dataset.key;
      row.querySelector("[data-libuse]").onclick = () => ctx.send(c.use[0], { [c.use[2]]: k });
      row.querySelector("[data-libdel]").onclick = async () => { const x = s.library[c.key].find((y) => String(y[c.use[2]]) === k); if (await ctx.ask('Delete "{1}"?', x ? c.label(x) : k, "", "Delete")) ctx.send(c.del[0], { [c.del[1]]: k }); };
    });
  },
};
