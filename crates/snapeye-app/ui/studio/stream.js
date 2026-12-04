// Streaming out: a list of destinations (a service, a server, an SRT or WHIP address), each started
// and stopped by itself with its own size and bitrate; the stream key goes to the computer's
// credential store and never comes back; a local backup and NDI out beside them.
import { esc, fmtTime } from "./ui-lib.js";

const KINDS = [["rtmp", "RTMP or RTMPS server (YouTube, Twitch, Facebook…)"], ["srt", "SRT"], ["whip", "WebRTC (WHIP)"]];
const STATE = { idle: "Off", connecting: "Connecting…", live: "On air", reconnecting: "Reconnecting…", error: "Problem" };
const kindName = (k) => (KINDS.find(([v]) => v === k)?.[1] ?? k).split(" (")[0];
const stat = (d) => (d.state === "live" || d.state === "reconnecting" ? `${d.kbps} kbps · ${d.dropped} dropped · ${fmtTime(d.uptimeSecs * 1000)}${d.reconnects ? ` · ${d.reconnects} reconnects` : ""}` : "");

export const liveStats = (s) => Object.fromEntries((s.streamOut?.destinations ?? []).map((d) => [d.id, stat(d)]));

function destRow(d) {
  const busy = d.state === "connecting" || d.state === "live" || d.state === "reconnecting";
  return `<div class="dest" data-testid="dest-${esc(d.id)}" data-dest="${esc(d.id)}"><div class="row"><b class="grow">${esc(d.name)}</b><span class="pill ${d.state === "live" ? "onair" : d.state === "error" ? "warn" : ""}" data-testid="dest-state-${esc(d.id)}"><i></i>${STATE[d.state] ?? esc(d.state)}</span></div>
    <div class="muted small">${esc(kindName(d.kind))} · ${esc(d.url)} · ${d.width}×${d.height} at ${d.fps} fps · ${d.video_kbps} kbps ${d.keySet ? "· key saved" : ""}</div>
    ${d.message ? `<div class="small" role="status" data-testid="dest-msg-${esc(d.id)}">${esc(d.message)}</div>` : ""}
    <div class="small" data-dest-stat="${esc(d.id)}">${esc(stat(d))}</div>
    <div class="row"><button class="btn small ${busy ? "danger" : "primary"}" data-deststart="${esc(d.id)}" data-busy="${busy}" data-testid="dest-toggle-${esc(d.id)}">${busy ? "Stop" : "Start"}</button><button class="btn small" data-destedit="${esc(d.id)}" data-testid="dest-edit-${esc(d.id)}">Change</button><button class="btn small quiet" data-destremove="${esc(d.id)}" data-testid="dest-remove-${esc(d.id)}">Remove</button></div></div>`;
}

export function streamCard(s, ctx) {
  const S = s.streamOut, sel = ctx.ui.selection;
  const base = sel.dest === "new" ? { id: "", name: "", kind: "rtmp", url: "", width: 1920, height: 1080, fps: 30, video_kbps: 6000, audio_kbps: 160, keySet: false } : S.destinations.find((d) => d.id === sel.dest);
  // What has been typed is kept while the form is open, so a refusal doesn't wipe it.
  const edit = base ? { ...base, ...(sel.destDraft ?? {}) } : null;
  const live = S.destinations.some((d) => d.state === "live" || d.state === "connecting" || d.state === "reconnecting");
  return `<div class="card" data-testid="stream-card"><h2>Stream <span class="pill ${S.live ? "onair" : ""}" data-testid="stream-pill"><i></i>${S.live ? "On air" : "Not streaming"}</span></h2><div class="stack">
    ${S.notice ? `<div class="banner" role="alert" style="margin:0" data-testid="stream-notice"><span class="grow">${esc(S.notice)}</span></div>` : ""}
    ${S.destinations.length ? S.destinations.map(destRow).join("") : `<div class="empty" data-testid="no-dests">No place to stream to yet. Add one below.</div>`}
    <div class="row">${S.destinations.length ? `<button class="btn big ${live ? "danger" : "primary"}" data-act="stream" data-testid="go-live">${live ? "End the stream" : "Go live"}</button>` : ""}<button class="btn" data-destnew data-testid="dest-new">Add a place to stream to</button></div>
    ${edit ? `<form class="stack" data-destform data-testid="dest-form" autocomplete="off" novalidate><h3 style="margin:0">${edit.id ? `Change ${esc(edit.name)}` : "A new place to stream to"}</h3>
      <label class="f">Name<input type="text" name="name" value="${esc(edit.name)}" placeholder="YouTube" required></label>
      <label class="f">Kind<select name="kind">${KINDS.map(([v, l]) => `<option value="${v}" ${edit.kind === v ? "selected" : ""}>${esc(l)}</option>`).join("")}</select></label>
      <label class="f">Address<input type="text" name="url" value="${esc(edit.url)}" placeholder="rtmps://a.rtmp.youtube.com/live2" required></label>
      <label class="f">Stream key <span class="muted small">${edit.keySet ? "saved on this computer; leave empty to keep it" : "kept in this computer's credential store, never shown again"}</span><input type="password" name="key" autocomplete="new-password" placeholder="${edit.keySet ? "••••••••" : "Paste the key"}" value="${esc(sel.destKey ?? "")}"></label>
      <details data-destadv ${sel.destAdv ? "open" : ""}><summary>Size and quality</summary><div class="row"><label class="f small">Width<input type="number" name="width" value="${edit.width}" min="160" step="2" style="width:90px"></label><label class="f small">Height<input type="number" name="height" value="${edit.height}" min="90" step="2" style="width:90px"></label><label class="f small">Frames/s<input type="number" name="fps" value="${edit.fps}" min="5" max="60" style="width:80px"></label><label class="f small">Video kbps<input type="number" name="video_kbps" value="${edit.video_kbps}" min="300" style="width:100px"></label><label class="f small">Audio kbps<input type="number" name="audio_kbps" value="${edit.audio_kbps}" min="64" style="width:100px"></label></div></details>
      <div class="row"><button class="btn primary" type="submit" data-testid="dest-save">Save</button><button class="btn" type="button" data-destcancel>Cancel</button></div></form>` : ""}
    <label class="row" data-testid="backup-row"><input type="checkbox" data-backup-on ${S.backup.on ? "checked" : ""}> Keep a copy on this computer while streaming <span class="muted small">${esc(S.backup.dir ?? "")}</span></label>
    <div class="row"><label class="row"><input type="checkbox" data-ndi-on ${S.ndi.on ? "checked" : ""}> Send the program out over NDI</label>${S.ndi.on ? `<span class="muted small">as “${esc(S.ndi.name)}”</span>` : ""}</div>
    ${S.ndi.note ? `<div class="muted small" role="status" data-testid="ndi-note">${esc(S.ndi.note)}</div>` : ""}
  </div></div>`;
}

export function mountStream(main, s, ctx) {
  const S = s.streamOut; if (!S) return;
  const send = ctx.send, sel = ctx.ui.selection;
  main.querySelectorAll("[data-deststart]").forEach((b) => b.addEventListener("click", () => send(b.dataset.busy === "true" ? "stream_stop" : "stream_start", { id: b.dataset.deststart })));
  main.querySelectorAll("[data-destedit]").forEach((b) => b.addEventListener("click", () => { sel.dest = b.dataset.destedit; sel.destDraft = null; sel.destKey = ""; ctx.rerender(); }));
  main.querySelectorAll("[data-destremove]").forEach((b) => b.addEventListener("click", () => send("stream_dest_remove", { id: b.dataset.destremove })));
  main.querySelector("[data-destadv]")?.addEventListener("toggle", (e) => { sel.destAdv = e.target.open; });
  main.querySelector("[data-destnew]")?.addEventListener("click", () => { sel.dest = "new"; sel.destDraft = null; sel.destKey = ""; ctx.rerender(); });
  main.querySelector("[data-destcancel]")?.addEventListener("click", () => { sel.dest = null; sel.destDraft = null; sel.destKey = ""; ctx.rerender(); });
  main.querySelector("[data-destform]")?.addEventListener("input", (e) => {
    const n = e.target.name; if (!n) return;
    if (n === "key") { sel.destKey = e.target.value; return; }
    sel.destDraft = { ...(sel.destDraft ?? {}), [n]: e.target.type === "number" ? +e.target.value : e.target.value };
  });
  main.querySelector("[data-destform]")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const f = new FormData(e.target), g = (k) => String(f.get(k) ?? "").trim();
    const arg = { name: g("name"), kind: g("kind"), url: g("url"), width: +g("width"), height: +g("height"), fps: +g("fps"), video_kbps: +g("video_kbps"), audio_kbps: +g("audio_kbps") };
    if (sel.dest && sel.dest !== "new") arg.id = sel.dest;
    if (g("key")) arg.key = g("key");
    ctx.ui.error = null;
    await send("stream_dest_save", arg);
    if (!ctx.ui.error) { sel.dest = null; sel.destDraft = null; sel.destKey = ""; }
    ctx.rerender();
  });
  main.querySelector("[data-backup-on]")?.addEventListener("change", (e) => send("stream_backup", { on: e.target.checked }));
  main.querySelector("[data-ndi-on]")?.addEventListener("change", (e) => send("stream_ndi", { on: e.target.checked }));
}
