// Projects: save the whole set-up (scenes, sources, titles, overlays, cues, audio channels, outputs)
// under a name, open one again, and choose which one opens when Studio starts.
import { esc, sel } from "./ui-lib.js";

export const projectsView = {
  render(s) {
    const P = s.projects;
    if (!P) return `<div class="card"><div class="empty">Projects can't be saved on this computer.</div></div>`;
    const when = (t) => (t ? new Date(t * (t < 1e12 ? 1000 : 1)).toLocaleString() : "");
    const launch = [["last", "The one I had open last"], ["blank", "A blank studio"], ...P.list.map((p) => [p.id, p.name])];
    return `<div class="grid"><div class="card" data-testid="project-current"><h2>This project</h2>
      <p class="muted">${P.current ? `<span>Open project:</span> <b data-no-i18n>${esc(P.current.name)}</b>` : "This studio has not been saved as a project yet."}</p>
      <p class="muted small">Saving keeps the scenes, sources, titles, audio and outputs.</p>
      <div class="row"><input type="text" data-pname value="${esc(P.current?.name ?? "")}" placeholder="Name of the project" aria-label="Project name" data-no-i18n-value><button class="btn" data-psave data-testid="project-save">Save project</button></div></div>
      <div class="card" data-testid="project-list"><h2>Saved projects</h2>${P.list.length ? "" : `<p class="muted" data-testid="project-none">Nothing saved yet.</p>`}
      <div class="stack">${P.list.map((p) => `<div class="row between" data-project="${esc(p.id)}"><span class="row"><input type="text" maxlength="60" value="${esc(p.name)}" data-prename aria-label="Project name" data-no-i18n-value> <span class="muted small" data-no-i18n>${esc(when(p.saved_at))}</span></span>
        <span class="row"><button class="btn small" data-popen>Open</button><button class="btn small destructive" data-pdelete>Delete…</button></span></div>`).join("")}</div>
      <div class="row" style="margin-top:12px"><button class="btn" data-pnew data-testid="project-new">New blank project</button></div></div>
      <div class="card"><h2>When Studio starts</h2><label class="f">Open ${sel("Project that opens when Studio starts", launch, P.launch, "data-plaunch")}</label></div></div>`;
  },
  mount(main, s, ctx) {
    const P = s.projects; if (!P) return;
    const send = ctx.send;
    main.querySelector("[data-psave]").onclick = () => { const n = main.querySelector("[data-pname]").value.trim(); send("project_save", n ? { name: n } : {}); };
    main.querySelector("[data-pnew]").onclick = () => send("project_new");
    main.querySelector("[data-plaunch]").onchange = (e) => send("project_launch", { id: e.target.value });
    main.querySelectorAll("[data-project]").forEach((row) => {
      const id = row.dataset.project;
      row.querySelector("[data-popen]").onclick = () => send("project_open", { id });
      row.querySelector("[data-prename]").onchange = (e) => { const n = e.target.value.trim(); if (n && n !== P.list.find((p) => p.id === id)?.name) send("project_rename", { id, name: n }); };
      row.querySelector("[data-pdelete]").onclick = async () => { if (await ctx.ask('Delete "{1}"?', P.list.find((p) => p.id === id)?.name ?? id, "", "Delete")) send("project_delete", { id }); };
    });
  },
};
