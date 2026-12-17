// Streaming out: a list of destinations (a service, a server, an SRT or WHIP address), each with its
// own size and bitrate and a switch that says whether Go Live includes it; the stream key goes to the
// computer's credential store and never comes back; a local backup and NDI out beside them.
// Go Live itself is under the picture, once: nothing here starts a stream.
import { esc, fmtTime, icon, switchRow, openMenu } from "./ui-lib.js";
import { lockMark } from "./plan.js";
import { offeredPresets } from "./neutral.js";

const KINDS = [["rtmp", "RTMP or RTMPS server"], ["srt", "SRT"], ["whip", "WebRTC (WHIP)"]];
const STATE = { idle: "Ready", connecting: "Starting…", live: "On air", reconnecting: "Reconnecting…", error: "Problem" };
// The text for the person's language from a preset sentence ({en, de, es, fr, it, ja, ko, "pt-BR", "zh-Hans"}).
export const loc = (l, lang = (typeof window !== "undefined" && window.__i18n?.lang) || (typeof navigator !== "undefined" && navigator.language) || "en") => {
  if (!l || typeof l === "string") return l ?? "";
  const t = String(lang).replace("_", "-").toLowerCase();
  return (t.startsWith("pt") ? l["pt-BR"] : t.startsWith("zh") ? l["zh-Hans"] : l[t.split("-")[0]]) ?? l.en ?? "";
};
const kindName = (k) => (KINDS.find(([v]) => v === k)?.[1] ?? k).split(" (")[0];
const stat = (d) => (d.state === "live" || d.state === "reconnecting" ? `${d.kbps} kbps · ${d.dropped} dropped · ${fmtTime(d.uptimeSecs * 1000)}${d.reconnects ? ` · ${d.reconnects} reconnects` : ""}` : "");

export const liveStats = (s) => Object.fromEntries((s.streamOut?.destinations ?? []).map((d) => [d.id, stat(d)]));

function destRow(d) {
  const busy = d.state === "connecting" || d.state === "live" || d.state === "reconnecting";
  return `<div class="dest" data-testid="dest-${esc(d.id)}" data-dest="${esc(d.id)}"><div class="row"><b class="grow" data-no-i18n>${esc(d.name)}</b><span class="pill ${d.state === "live" ? "onair" : d.state === "error" ? "warn" : ""}" data-testid="dest-state-${esc(d.id)}"><i></i>${STATE[d.state] ?? esc(d.state)}</span>
      <button class="btn quiet icon" data-destmore="${esc(d.id)}" data-testid="dest-more-${esc(d.id)}" aria-label="More" aria-haspopup="menu">${icon("more")}</button></div>
    <div class="muted small"><span>${esc(kindName(d.kind))}</span> · <span data-no-i18n>${esc(d.url)}</span> · ${d.width}×${d.height} at ${d.fps} fps · ${d.video_kbps} kbps${d.keySet ? ` · <span>key saved</span>` : ""}</div>
    ${d.message ? `<div class="small" role="status" data-testid="dest-msg-${esc(d.id)}">${esc(d.message)}</div>` : ""}
    <div class="small" data-dest-stat="${esc(d.id)}">${esc(stat(d))}</div>
    ${switchRow("Include in Go Live", d.selected !== false, `data-destinclude="${esc(d.id)}" data-testid="dest-include-${esc(d.id)}"`)}
    ${busy ? `<div><button class="btn small" data-deststop="${esc(d.id)}" data-testid="dest-stop-${esc(d.id)}">Stop this one</button></div>` : ""}</div>`;
}

export function streamCard(s, ctx) {
  const S = s.streamOut, sel = ctx.ui.selection;
  const presets = offeredPresets(S.presets), chosen = sel.dest === "new" ? presets.find((p) => p.id === sel.preset) : null;
  const picking = sel.dest === "new" && !sel.preset && presets.length > 0;
  const base = sel.dest === "new" ? { id: "", name: "", kind: "rtmp", url: "", width: 1920, height: 1080, fps: 30, video_kbps: 6000, audio_kbps: 160, keySet: false } : S.destinations.find((d) => d.id === sel.dest);
  // What has been typed is kept while the form is open, so a refusal doesn't wipe it.
  const edit = base ? { ...base, ...(sel.destDraft ?? {}) } : null;
  const form = picking ? `<div class="stack" data-testid="preset-picker"><h3 style="margin:0">Where do you want to stream?</h3><div class="row" style="flex-wrap:wrap">${presets.filter((p) => p.sources?.length).map((p) => `<button class="btn" data-preset-pick="${esc(p.id)}" data-testid="preset-${esc(p.id)}">${esc(p.name)}</button>`).join("")}${presets.filter((p) => !p.sources?.length).map((p) => `<button class="btn" data-preset-pick="${esc(p.id)}" data-testid="preset-${esc(p.id)}">${esc(p.name)}</button>`).join("")}</div><div class="row"><button class="btn quiet" type="button" data-destcancel>Cancel</button></div></div>` : edit ? `<form class="stack" data-destform data-testid="dest-form" autocomplete="off" novalidate><h3 style="margin:0">${edit.id ? `Change <span data-no-i18n>${esc(edit.name)}</span>` : chosen && chosen.sources?.length ? esc(chosen.name) : "A new destination"}</h3>
      ${chosen ? `<div class="muted small" data-testid="preset-where">${esc(loc(chosen.where_to_find))}${chosen.url ? "" : chosen.sources?.length && S.pasteAddress ? ` ${esc(loc(S.pasteAddress))}` : ""}</div>${chosen.regions?.length ? `<label class="f">Server<select name="region" data-testid="preset-region">${chosen.regions.map((r) => `<option value="${esc(r.id)}" ${sel.region === r.id || (!sel.region && r === chosen.regions[0]) ? "selected" : ""}>${esc(loc(r.name))}</option>`).join("")}</select></label>` : ""}` : ""}
      <label class="f">Name<input type="text" name="name" value="${esc(edit.name)}" placeholder="My channel" required></label>
      <label class="f">Kind<select name="kind">${KINDS.map(([v, l]) => `<option value="${v}" ${edit.kind === v ? "selected" : ""}>${esc(l)}</option>`).join("")}</select></label>
      <label class="f">Address${edit.addressSecret ? ` <span class="muted small" data-testid="address-secret">contains a secret, so it is kept like a key (${S.keyStorage === "session" ? "only until SnapEye closes" : "in this computer's credential store"}) and shown without it; paste a new address to replace it</span>` : ""}<input type="text" name="url" value="${esc(edit.url)}" placeholder="rtmps://…" data-no-i18n-value required></label>
      <label class="f">Stream key <span class="muted small">${edit.keySet ? (S.keyStorage === "session" ? "kept until SnapEye closes; leave empty to keep it" : "saved on this computer; leave empty to keep it") : (S.keyStorage === "session" ? "kept only until SnapEye closes (this computer has no credential store SnapEye can use), never shown again" : "kept in this computer's credential store, never shown again")}</span><input type="password" name="key" autocomplete="new-password" placeholder="${edit.keySet ? "••••••••" : "Paste the key"}" value="${esc(sel.destKey ?? "")}"></label>
      <details data-destadv ${sel.destAdv ? "open" : ""}><summary>Size and quality</summary><div class="row"><label class="f small">Width<input type="number" name="width" value="${edit.width}" min="160" step="2" style="width:90px"></label><label class="f small">Height<input type="number" name="height" value="${edit.height}" min="90" step="2" style="width:90px"></label><label class="f small">Frames/s<input type="number" name="fps" value="${edit.fps}" min="5" max="60" style="width:80px"></label><label class="f small">Video kbps<input type="number" name="video_kbps" value="${edit.video_kbps}" min="300" style="width:100px"></label><label class="f small">Audio kbps<input type="number" name="audio_kbps" value="${edit.audio_kbps}" min="64" style="width:100px"></label></div></details>
      <div class="row end"><button class="btn quiet" type="button" data-destcancel>Cancel</button><button class="btn primary" type="submit" data-testid="dest-save">Save</button></div></form>` : "";
  return `<div class="card" data-testid="stream-card"><h2>Streaming destinations <span class="pill ${S.live ? "onair" : ""}" data-testid="stream-pill"><i></i>${S.live ? "On air" : "Not streaming"}</span></h2><div class="stack">
    ${S.notice ? `<div class="banner" role="alert" style="margin:0" data-testid="stream-notice"><span class="grow">${esc(S.notice)}</span></div>` : ""}
    ${S.destinations.length ? S.destinations.map((d) => destRow(d)).join("") : `<div class="empty" data-testid="no-dests">No destinations yet. Add one below.</div>`}
    ${S.selection?.pending ? `<div class="muted small" role="status" data-testid="selection-note">Your new choice applies from the next Go Live.</div>` : S.selection?.limited ? `<div class="row"><span class="muted small grow" role="status" data-testid="selection-note">Go Live sends to the chosen places only.</span><button class="btn small" data-selectall data-testid="select-all">Use all of them</button></div>` : ""}
    <p class="helpline" data-testid="stream-where">${icon("info")}<span>Record and Go Live are under the picture.</span></p></div></div>
  <div class="card" data-testid="dest-add-card"><h2>${edit?.id ? "Change a destination" : "Add a destination"}</h2><div class="stack">${form || `<div><button class="btn" data-destnew data-testid="dest-new">${icon("plus")}Add a destination</button></div>`}</div></div>
  <div class="card" data-testid="backup-card"><h2>Backup and network</h2><div class="stack">
    <div data-testid="backup-row">${switchRow("Keep a copy on this device while streaming", !!S.backup.on, "data-backup-on")}<div class="muted small" data-no-i18n>${esc(S.backup.dir ?? "")}</div></div>
    ${S.ndi.available === false ? "" : `<div>${switchRow(`Send the program out over NDI${lockMark(s, "live")}`, !!S.ndi.on, "data-ndi-on")}${S.ndi.on ? `<div class="muted small">as “<span data-no-i18n>${esc(S.ndi.name)}</span>”</div>` : ""}</div>
    ${S.ndi.note ? `<div class="muted small" role="status" data-testid="ndi-note">${esc(S.ndi.note)}</div>` : ""}`}
  </div></div>`;
}

export function mountStream(main, s, ctx) {
  const S = s.streamOut; if (!S) return;
  const send = ctx.send, sel = ctx.ui.selection;
  // The switch says whether Go Live includes this destination; while it is live, "Stop this one" ends it alone.
  main.querySelectorAll("[data-destinclude]").forEach((b) => b.addEventListener("change", () => Promise.resolve(send("stream_select", { ids: [...main.querySelectorAll("[data-destinclude]")].filter((x) => x.checked).map((x) => x.dataset.destinclude) })).finally(() => ctx.rerender())));
  main.querySelectorAll("[data-deststop]").forEach((b) => b.addEventListener("click", () => send("stream_stop", { id: b.dataset.deststop })));
  main.querySelectorAll("[data-destmore]").forEach((b) => b.addEventListener("click", () => {
    const d = S.destinations.find((x) => x.id === b.dataset.destmore); if (!d) return;
    const busy = d.state === "connecting" || d.state === "live" || d.state === "reconnecting";
    openMenu(b, [
      { id: "change", label: "Change", run: () => { sel.dest = d.id; sel.destDraft = null; sel.destKey = ""; ctx.rerender(); } },
      { id: "remove", label: "Remove…", destructive: true, disabled: busy, run: async () => { if (await ctx.ask('Remove "{1}"? Its stream key is deleted.', d.name, "", "Remove")) send("stream_dest_remove", { id: d.id }); } },
    ]);
  }));
  main.querySelector("[data-selectall]")?.addEventListener("click", () => send("stream_select", {}));
  main.querySelector("[data-destadv]")?.addEventListener("toggle", (e) => { sel.destAdv = e.target.open; });
  main.querySelector("[data-destnew]")?.addEventListener("click", () => { sel.dest = "new"; sel.preset = null; sel.region = null; sel.destDraft = null; sel.destKey = ""; ctx.rerender(); });
  main.querySelectorAll("[data-preset-pick]").forEach((b) => b.addEventListener("click", () => {
    const p = (S.presets ?? []).find((x) => x.id === b.dataset.presetPick); if (!p) return;
    sel.preset = p.id; sel.region = p.regions?.[0]?.id ?? null; sel.destKey = "";
    sel.destDraft = { name: p.sources?.length ? p.name : "", kind: p.kind, url: p.url, width: p.width, height: p.height, fps: p.fps, video_kbps: p.video_kbps, audio_kbps: p.audio_kbps };
    ctx.rerender();
  }));
  main.querySelector("[data-destcancel]")?.addEventListener("click", () => { sel.dest = null; sel.preset = null; sel.region = null; sel.destDraft = null; sel.destKey = ""; ctx.rerender(); });
  main.querySelector("[data-destform]")?.addEventListener("input", (e) => {
    const n = e.target.name; if (!n) return;
    if (n === "region") { const p = (S.presets ?? []).find((x) => x.id === sel.preset), r = p?.regions?.find((x) => x.id === e.target.value); if (r) { sel.region = r.id; sel.destDraft = { ...(sel.destDraft ?? {}), url: r.url }; ctx.rerender(); } return; }
    if (n === "key") { sel.destKey = e.target.value; return; }
    sel.destDraft = { ...(sel.destDraft ?? {}), [n]: e.target.type === "number" ? +e.target.value : e.target.value };
  });
  main.querySelector("[data-destform]")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const f = new FormData(e.target), g = (k) => String(f.get(k) ?? "").trim();
    const arg = { name: g("name"), kind: g("kind"), url: g("url"), ...(sel.dest === "new" && sel.preset ? { preset: sel.preset } : {}), width: +g("width"), height: +g("height"), fps: +g("fps"), video_kbps: +g("video_kbps"), audio_kbps: +g("audio_kbps") };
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
