// Video and sound files played on cue: a pool of clips (import, remove), a transport for the chosen
// clip (play, pause, stop, restart, seek, loop, volume, play when taken, what happens at the end),
// and a button that makes the clip a scene for the strip and the rundown.
import { esc, fmtTime, chooseFile, canChoose, icon } from "./ui-lib.js";

const END = [["hold", "Stay on the last picture"], ["black", "Go to black"], ["previous", "Go back to the scene before"], ["next_cue", "Go to the next step"]];
export const clipOfScene = (s, sceneId) => s.media?.clips.find((c) => c.sceneId === sceneId) ?? null;
const STATE = { idle: "Ready", playing: "Playing", paused: "Paused", ended: "Finished", error: "Problem" };
const pctOf = (c) => (c.durationMs ? Math.round((c.positionMs / c.durationMs) * 100) : 0);

function thumb(c) {
  return c.thumb ? `<img src="${esc(c.thumb)}" alt="" class="clipthumb">` : `<div class="clipthumb ph" aria-hidden="true">${c.hasVideo ? "▶" : "♪"}</div>`;
}

/** Add files one after the other. Reading a large video takes seconds: the panel says so until it is in, or refused in words. */
async function add(ctx, paths) {
  if (!paths.length) return;
  ctx.ui.importing = (ctx.ui.importing ?? 0) + 1; ctx.rerender();
  for (const path of paths) await ctx.send("media_import", { path });
  // (taken away in place: a redraw would lose what is being typed)
  if (!--ctx.ui.importing) document.querySelectorAll("[data-importing]").forEach((e) => e.remove());
}

export const mediaView = {
  render(s, ctx) {
    const M = s.media, sel = ctx.ui.selection;
    if (!M.clips.some((c) => c.id === sel.clip)) sel.clip = M.clips[0]?.id ?? null;
    const c = M.clips.find((x) => x.id === sel.clip);
    return `<div class="grid cols2"><div class="card" data-testid="media-pool"><h2>Media <span class="muted small">video and sound files to play from a step</span></h2><div class="stack">
      ${ctx.remote ? "" : `<div class="dropzone" data-dropzone data-testid="media-drop" tabindex="0" aria-label="Drop a video or sound file here">
        <div>Drop a file here, or type where it is</div>
        <div class="row"><input type="text" data-mpath placeholder="C:\\Videos\\intro.mp4" aria-label="Path of a video or sound file" style="flex:1">${canChoose() ? `<button class="btn" data-mchoose data-testid="media-choose">Choose…</button>` : ""}<button class="btn" data-mimport data-testid="media-import">Add</button></div></div>`}
      ${ctx.ui.importing ? `<p class="muted small" role="status" style="margin:0" data-importing data-testid="media-importing">Adding your video…</p>` : ""}
      ${M.clips.length ? `<div class="cliplist" role="listbox" aria-label="Clips">${M.clips.map((x) => `<div class="clip ${x.id === sel.clip ? "sel" : ""}" role="option" aria-selected="${x.id === sel.clip}" tabindex="0" data-clip="${x.id}" data-testid="clip-${x.id}">${thumb(x)}
        <div class="clipinfo"><b data-no-i18n>${esc(x.name)}</b><div class="muted small">${fmtTime(x.durationMs)}${x.width ? ` · ${x.width}×${x.height}` : ""}</div>
        <div class="row"><span class="pill small ${x.hasAudio ? "ok" : ""}" data-testid="audio-${x.id}"><i></i>${x.hasAudio ? "Sound" : "No sound"}</span>${x.sceneId ? `<span class="pill small info"><i></i>Scene</span>` : ""}${x.preparing ? `<span class="pill small info" data-testid="preparing-${x.id}"><i></i>Preparing…</span>` : ""}${x.state === "playing" ? `<span class="pill small onair"><i></i>Playing</span>` : ""}</div></div></div>`).join("")}</div>`
        : `<div class="empty" data-testid="media-empty">No clips yet. Add a video or a sound file.</div>`}
    </div></div>
    ${c ? `<div class="card" data-testid="media-transport"><h2><span data-no-i18n>${esc(c.name)}</span> <span class="pill ${c.state === "playing" ? "onair" : ""}" data-testid="clip-state"><i></i>${STATE[c.state] ?? esc(c.state)}</span></h2><div class="stack">
      ${c.error ? `<div class="banner" role="alert" style="margin:0" data-testid="clip-error"><span class="grow">${esc(c.error)}</span></div>` : ""}
      <div class="row"><button class="btn icon" data-mplay data-testid="clip-playpause" aria-pressed="${c.state === "playing"}" aria-label="${c.state === "playing" ? "Pause" : "Play"}" title="${c.state === "playing" ? "Pause" : "Play"}">${icon(c.state === "playing" ? "pause" : "play")}</button>${c.preparing ? `<span class="muted small" data-testid="clip-preparing">Getting it ready… it will start at once when it is.</span>` : ""}<button class="btn" data-mstop data-testid="clip-stop">Stop</button><button class="btn" data-mrestart data-testid="clip-restart">Restart</button></div>
      <div class="seek"><input type="range" min="0" max="${c.durationMs}" step="100" value="${c.positionMs}" data-mseek aria-label="Position in ${esc(c.name)}" data-testid="clip-seek" style="width:100%"><div class="row" style="justify-content:space-between"><span data-testid="clip-time" data-livepos>${fmtTime(c.positionMs)}</span><span class="muted">${fmtTime(c.durationMs)}</span></div></div>
      <label class="row"><input type="checkbox" data-mloop ${c.loop ? "checked" : ""}> Play it again and again</label>
      <label class="row"><input type="checkbox" data-mpot ${c.playOnTake ? "checked" : ""} ${c.sceneId ? "" : "disabled"}> Start it when its scene is taken</label>
      <label class="f ${c.hasAudio ? "" : "muted"}">Volume <span data-testid="clip-vol-val">${Math.round(c.volume * 100)}%</span><input type="range" min="0" max="1" step="0.05" value="${c.volume}" data-mvol ${c.hasAudio ? "" : "disabled"} aria-label="Volume of ${esc(c.name)}"></label>
      <label class="f">When it ends<select data-mend aria-label="What happens when ${esc(c.name)} ends">${[...END, ...s.scenes.filter((x) => x.id !== c.sceneId).map((x) => [`scene:${x.id}`, `Go to ${x.name}`])].map(([v, l]) => `<option value="${esc(v)}" ${c.onEnd === v ? "selected" : ""}>${esc(l)}</option>`).join("")}</select></label>
      <div class="row">${c.hasVideo ? (c.sceneId ? `<span class="muted small" data-testid="clip-has-scene">In the show as the scene <span data-no-i18n>${esc(s.scenes.find((x) => x.id === c.sceneId)?.name ?? "")}</span></span>` : `<button class="btn" data-mscene data-testid="clip-make-scene">Make it a scene</button>`) : `<span class="muted small">A sound file has no picture, so it has no scene.</span>`}
      <button class="btn destructive" data-mremove data-testid="clip-remove">Remove…</button></div>
    </div></div>` : ""}</div>`;
  },
  mount(main, s, ctx) {
    const send = ctx.send, sel = ctx.ui.selection, id = sel.clip;
    main.querySelectorAll("[data-clip]").forEach((e) => { const pick = () => { sel.clip = e.dataset.clip; ctx.rerender(); }; e.addEventListener("click", pick); e.addEventListener("keydown", (k) => (k.key === "Enter" || k.key === " ") && (k.preventDefault(), pick())); });
    const imp = () => { const el = main.querySelector("[data-mpath]"); const path = el?.value.trim(); if (path) { el.value = ""; add(ctx, [path]); } };
    main.querySelector("[data-mchoose]")?.addEventListener("click", async () => {
      try { await add(ctx, (await chooseFile("media", true)) ?? []); }
      catch (e) { ctx.fail(e); }
    });
    main.querySelector("[data-mimport]")?.addEventListener("click", imp);
    main.querySelector("[data-mpath]")?.addEventListener("keydown", (e) => e.key === "Enter" && imp());
    // files dropped on the window carry their paths in the desktop app
    const dz = main.querySelector("[data-dropzone]");
    dz?.addEventListener("dragover", (e) => { e.preventDefault(); dz.classList.add("over"); });
    dz?.addEventListener("dragleave", () => dz.classList.remove("over"));
    dz?.addEventListener("drop", (e) => { e.preventDefault(); dz.classList.remove("over"); add(ctx, [...(e.dataTransfer?.files ?? [])].map((f) => f.path || f.name)); });
    if (!id) return;
    const c = s.media.clips.find((x) => x.id === id);
    main.querySelector("[data-mplay]")?.addEventListener("click", () => send(c.state === "playing" ? "media_pause" : "media_play", id));
    main.querySelector("[data-mstop]")?.addEventListener("click", () => send("media_stop", id));
    main.querySelector("[data-mrestart]")?.addEventListener("click", () => send("media_restart", id));
    main.querySelector("[data-mseek]")?.addEventListener("change", (e) => send("media_seek", { id, ms: +e.target.value }));
    main.querySelector("[data-mloop]")?.addEventListener("change", (e) => send("media_set", { id, loop: e.target.checked }));
    main.querySelector("[data-mpot]")?.addEventListener("change", (e) => send("media_set", { id, playOnTake: e.target.checked }));
    main.querySelector("[data-mvol]")?.addEventListener("change", (e) => send("media_set", { id, volume: +e.target.value }));
    main.querySelector("[data-mend]")?.addEventListener("change", (e) => send("media_set", { id, onEnd: e.target.value }));
    main.querySelector("[data-mscene]")?.addEventListener("click", () => send("media_scene", id));
    main.querySelector("[data-mremove]")?.addEventListener("click", async () => { if (!(await ctx.ask('Remove "{1}"?', c.name, c.sceneId ? "Its scene is removed with it." : "", "Remove"))) return; send("media_remove", id); sel.clip = null; });
  },
};
