// Adapter between the page's snapshot and the real engine's wire format (design/STUDIO-PROTOCOL.md:
// a StateView of controls, options and items; presses by control id). The page is written against
// the richer snapshot; whatever the engine does not provide yet is empty here, and pressing a
// control it doesn't have says so in plain words instead of failing silently.

const FULL = { x: 0, y: 0, w: 1, h: 1 };
const NOT_YET = "The Studio engine doesn't have this yet";

// Animations are in microseconds in state and milliseconds in presses: the page keeps milliseconds.
const wireAnim = (a = {}) => ({ kind: a.kind ?? "fade", easing: a.easing ?? "ease_in_out", duration_ms: a.duration_ms ?? Math.round((a.duration_us ?? 0) / 1000), stagger_ms: a.stagger_ms ?? Math.round((a.stagger_us ?? 0) / 1000) });

// The preview takes the overlay "as in the state item", but reads its fade times in microseconds.
const previewDraft = (o) => ({ ...o, kind: o.overlay_kind, anim_in: { ...o.anim_in, duration_us: (o.anim_in?.duration_ms ?? 0) * 1000 }, anim_out: { ...o.anim_out, duration_us: (o.anim_out?.duration_ms ?? 0) * 1000 } });

export function toSnapshot(sv, ctx = {}) {
  const items = sv.items || [], controls = sv.controls || [], opts = Object.fromEntries((sv.options || []).map((o) => [o.id, o]));
  const pv = sv.preview || {};
  const scenes = items.filter((i) => i.kind === "scene").map((i) => ({ id: i.id, name: i.name, hidden: !!i.hidden, layers: [{ source: i.id, rect: FULL, opacity: 1, visible: true, luma: null }] }));
  // Chroma key: the engine adds {kind:"layer", scene, index, chroma} items and one {kind:"keyers", ...}.
  for (const it of items) if (it.kind === "layer" && it.chroma) { const L = scenes.find((s) => s.id === it.scene)?.layers[it.index ?? 0]; if (L) L.chroma = it.chroma; }
  const kk = items.find((i) => i.kind === "keyers");
  const keyers = { builtin: { available: true }, neural: { available: false, why: "Not available in this engine yet" }, external: { available: false, command: "" }, ...(kk ? kk.keyers ?? kk : {}) };
  delete keyers.kind;
  const ci = items.find((i) => i.kind === "captions");
  const captions = ci ? { hearingFinal: true, fixes: {}, ...ci, model: { name: "", why: "", ...ci.model } } : { enabled: false, burn: true, position: "bottom", size: "medium", sidecar: true, stream: false, hidden: false, delayMs: 0, model: { present: false, name: "", why: "This engine has no captions yet" }, hearing: "", hearingFinal: true, onAir: "", cues: [], fixes: {} };
  const cleanup = Object.fromEntries(items.filter((i) => i.kind === "cleanup").map((i) => [i.channel, { learn: "idle", frozen: false, bypass: false, source: "unknown", features: {}, ...i }]));
  // Two surfaces describe cameras: the controls (uvc, ip, ndi: "type") and the network side ("source",
  // health and the device's own details). Items with the same id are one camera.
  const byId = new Map();
  for (const i of items.filter((x) => x.kind === "camera")) byId.set(i.id, { ...(byId.get(i.id) ?? {}), ...Object.fromEntries(Object.entries(i).filter(([, v]) => v !== undefined && v !== null)) });
  const cameras = [...byId.values()].map((i) => ({ online: true, health: { latencyMs: null, fps: 0, level: "good" }, controls: {}, presets: [], ptz: null, shown: { luma: 0.5, warm: 0, sat: 0.5 }, scope: { luma: Array(16).fill(0), rgb: [0, 0, 0] }, matchState: "unmatched", delta: 0, ...i, kind: i.type ?? i.source ?? "uvc" }));
  const mi = items.find((i) => i.kind === "match");
  const cues = items.filter((i) => i.kind === "cue").map((i) => ({ id: i.id, name: i.name, scene: i.actions?.find((a) => a.type === "scene")?.scene ?? "", actions: i.actions ?? [], timerUs: i.timer_us ?? null, note: "", media: i.media ?? null, bug: i.bug ?? null, layout: i.actions?.find((a) => a.type === "layout")?.layout ?? null }));
  // Where the show is going (the engine's `rundown_run` item): `arm` and `add_many` say this engine takes
  // `cue_arm` and `cue_add_many`; an older engine has no such item, and the page then offers neither.
  const rr = items.find((i) => i.kind === "rundown_run"), canDo = (id) => { const c = controls.find((x) => x.id === id); return !!c && !c.disabled; };
  const rundown = { canArm: !!rr?.arm, canAddMany: !!rr?.add_many, canUndo: canDo("rundown_undo"), canRedo: canDo("rundown_redo"), nextInS: rr?.next_in_us == null ? null : Math.max(0, Math.ceil(rr.next_in_us / 1e6)) };
  const standby = controls.find((c) => c.id === "standby");
  const lvl = (db) => Math.max(-90, Math.round(db ?? -90));
  const channels = items.filter((i) => i.kind === "channel").map((i) => ({ id: i.id, name: i.name, gain: opts["gain:" + i.id]?.value ?? 0, mute: !!i.mute, level: lvl(i.peak_db),
    // "Inputs and channels" (design/STUDIO-PROTOCOL.md): absent on an engine without it
    ...(i.device_state ? { solo: !!controls.find((c) => c.id === "solo:" + i.id)?.active, pan: opts["pan:" + i.id]?.value ?? 0, monitor: opts["monitor:" + i.id] ? !!i.monitor : null,
      input: i.input ?? null, inputName: i.input_name ?? "", source: i.source ?? null, soloOff: !!controls.find((c) => c.id === "solo:" + i.id)?.disabled, deviceState: i.device_state, removable: !!i.removable } : {}),
    chain: (i.slots ?? []).filter((x) => !x.builtin).map((x) => ({ id: String(x.slot), name: x.name, bypass: !!x.bypass })) }));
  const devices = items.filter((i) => i.kind === "input_device"), catalog = items.find((i) => i.kind === "plugin_catalog")?.plugins;
  const bus = items.find((i) => i.kind === "bus" && i.id !== "monitor");
  const master = bus ? { id: "master", bus: bus.id, name: bus.name, gain: opts["busgain:" + bus.id]?.value ?? 0, mute: !!bus.mute, level: lvl(bus.peak_db), chain: [] } : { id: "master", name: "Master", gain: 0, mute: false, level: -90, chain: [] };
  const presets = items.filter((i) => i.kind === "design_preset");
  const designer = presets.length ? {
    presets, designs: items.filter((i) => i.kind === "overlay" && i.overlay_kind === "design" && i.design).map((o) => ({ ...o, raw: previewDraft(o), design: { ...o.design, anim_in: wireAnim(o.design.anim_in), anim_out: wireAnim(o.design.anim_out) } })),
    fonts: items.filter((i) => i.kind === "design_font"), anims: items.find((i) => i.kind === "design_anim")?.anims ?? [], easings: items.find((i) => i.kind === "design_anim")?.easings ?? [],
    layerKinds: items.filter((i) => i.kind === "design_layer_kind").map((i) => ({ id: i.id, label: i.label, layer: i.add?.layer })),
    safe: items.find((i) => i.kind === "design_safe_area") ?? { current: "off", options: [] },
  } : null;
  // Overlays that are not designed titles (a banner, a news ticker, a countdown, a picture), and the kinds to add.
  const gallery = items.find((i) => i.kind === "titles")?.gallery ?? [];
  const overlays = gallery.some((g) => g.source === "overlay_preset") ? {
    items: items.filter((i) => i.kind === "overlay" && i.overlay_kind !== "design").map((o) => ({ raw: previewDraft(o), global: o.global ?? true, scene: o.scene ?? null, x: o.x ?? null, y: o.y ?? null, outputs: o.outputs ?? {}, anim_in_ms: o.anim_in?.duration_ms ?? Math.round((o.anim_in?.duration_us ?? 0) / 1000), anim_out_ms: o.anim_out?.duration_ms ?? Math.round((o.anim_out?.duration_us ?? 0) / 1000), id: o.id, name: o.name, kind: o.overlay_kind, on: !!o.on, fields: o.fields ?? {}, anchor: o.anchor, size_pct: o.size_pct, image: o.image ?? null,
      ticker: o.ticker ? { items: o.ticker.items ?? [], speed_pct: o.ticker.speed_pct, direction: o.ticker.direction ?? "left" } : null,
      countdown: o.countdown ? { duration_ms: (o.countdown.duration_us ?? 0) / 1000, hide_at_zero: !!o.countdown.hide_at_zero, zero_text: o.countdown.zero_text ?? "", manual_start: !!o.countdown.manual_start, state: o.countdown.state?.state ?? "auto" } : null,
      opacity: o.opacity ?? 1, hold_ms: o.hold_ms ?? 0, margin_pct: o.margin_pct ?? 3, anim_in: o.anim_in?.kind ?? "fade", anim_out: o.anim_out?.kind ?? "fade",
      text_color: o.text_color ?? null, bg_color: o.bg_color ?? null, text_scale: o.text_scale ?? 1,
      clock: o.countdown_clock ? { running: !!o.countdown_clock.running, paused: !!o.countdown_clock.paused, left_ms: Math.round((o.countdown_clock.left_us ?? 0) / 1000), at_zero: !!o.countdown_clock.at_zero } : null })),
    presets: gallery.filter((g) => g.source === "overlay_preset").map((g) => ({ id: g.id, name: g.name, kind: g.type })),
  } : null;
  const now = ctx.now ?? 0;
  return {
    clock: now,
    designer, overlays,
    library: { rundowns: items.filter((i) => i.kind === "rundown"), shows: items.filter((i) => i.kind === "show"), presets: items.filter((i) => i.kind === "preset") },
    // `adjustable` is left out by an older engine: picture-maths.js then decides (design/STUDIO-EFFECTS.md 2.1).
    pictures: items.filter((i) => i.kind === "source_orient").map((i) => ({ id: i.id, name: i.name ?? i.id, turn: i.turn_deg ?? 0, mirror: !!i.mirror, crop: { left: i.crop?.left ?? 0, top: i.crop?.top ?? 0, right: i.crop?.right ?? 0, bottom: i.crop?.bottom ?? 0 },
      kind: i.source_kind ?? null, scenes: (i.scenes ?? []).map((x) => ({ id: x.id, name: x.name ?? x.id })), onAir: !!i.on_air, next: !!i.next, ...(typeof i.adjustable === "boolean" ? { adjustable: i.adjustable } : {}) })),
    plan: (() => { const e = items.find((i) => i.kind === "entitlement"); return e ? { plan: e.plan, paid: !!e.paid, source: e.source ?? null, expires_at: e.expires_at ?? null, locked: e.locked ?? [], enforced: e.enforced !== false, reason: e.reason ?? "" } : null; })(),
    projects: (() => { const p = items.find((i) => i.kind === "projects"); return p?.available ? { list: p.list ?? [], current: p.current ? { id: p.current[0], name: p.current[1] } : null, launch: p.launch ?? "last", firstRun: !!p.first_run, hasLast: !!p.has_last } : null; })(),
    media: (() => {
      const pool = items.filter((i) => i.kind === "media_item");
      // the simple fake engine reports clips directly; the real one a pool of files and a clip over each
      const direct = items.filter((i) => i.kind === "clip");
      if (direct.length) return { clips: direct };
      if (!pool.length && !items.some((i) => i.kind === "media") && !controls.some((c) => c.id.startsWith("media_"))) return null;
      const have = new Set(controls.map((c) => c.id));
      return { clips: pool.map((p) => {
        const c = items.find((i) => i.kind === "media" && i.id === "c-" + p.id) ?? {};
        return { id: p.id, name: p.name, path: p.path, durationMs: Math.round((p.duration_us ?? 0) / 1000), hasAudio: !!p.has_audio, hasVideo: (p.width ?? 0) > 0, width: p.width, height: p.height, thumb: p.thumbnail ?? "",
          sceneId: have.has("preview:c-" + p.id) ? "c-" + p.id : null, state: c.state ?? "idle", positionMs: Math.round((c.position_us ?? 0) / 1000), loop: !!c.loop, volume: c.volume ?? 1,
          playOnTake: c.play_on_take ?? true, onEnd: c.on_end ?? "hold", error: c.error || c.reason || "", preparing: !!c.preparing, failed: !!c.failed };
      }) };
    })(),
    bug: (() => {
      const marks = items.filter((i) => i.kind === "bug"), set = items.find((i) => i.kind === "bug_settings");
      if (!marks.length && !set && !controls.some((c) => c.id === "bug_enable")) return null;
      return { marks: marks.map((m) => ({ outputs: {}, alpha: 0, visible: false, enabled: false, ...m })), safeArea: set?.safe_area ?? "off", live: !!set?.live };
    })(),
    streamOut: (() => {
      const st = items.find((i) => i.kind === "stream"); if (!st) return null;
      return { live: !!st.live, destinations: st.destinations ?? [], backup: st.backup ?? { on: false, dir: "" }, ndi: st.ndi ?? { available: true, on: false, name: "", note: "" }, keyStorage: st.keyStorage ?? "system", presets: st.presets ?? [], pasteAddress: st.pasteAddress ?? null, selection: st.selection ?? { limited: false, pending: false }, notice: st.notice ?? "" };
    })(),
    phone: items.find((i) => i.kind === "phone") ?? null,
    follow: items.find((i) => i.kind === "follow") ?? null,
    pause: items.find((i) => i.kind === "pause") ?? { paused: false, scene: null, recording: null, recording_paused: false },
    pauseCard: items.find((i) => i.kind === "pause_card") ?? null,
    keys: items.find((i) => i.kind === "keys") ?? null,
    keyers,
    cleanup,
    cameras,
    vcam: items.find((i) => i.kind === "vcam") ?? { available: false, enabled: false, state: "off", source: "program", formats: [], format: "", mirror: false, flip: false, capabilityText: "This engine has no virtual camera yet.", mic: { mode: "cable", on: false, cable: { found: false }, guidance: "" } },
    layouts: items.filter((i) => i.kind === "layout").map((i) => ({ tiles: [], custom: false, ...i })),
    layout: { active: items.find((i) => i.kind === "layout" && i.active)?.id ?? null, scene: pv.layout?.scene ?? "", progress: pv.layout?.progress ?? null, ms: opts.layout_ms?.value ?? 500, easing: opts.layout_easing?.value ?? "ease_in_out" },
    sceneLayouts: Object.fromEntries(items.filter((i) => i.kind === "scene_layout").map((i) => [i.scene, i])),
    autoLayout: { armed: !!pv.auto_layout?.armed, overridden: !!pv.auto_layout?.overridden },
    busy: items.find((i) => i.kind === "busy")?.what ?? null,
    presentation: items.find((i) => i.kind === "presentation") ?? { available: false, enabled: false },
    discovered: items.filter((i) => i.kind === "discovered").map((i) => i),
    ipTest: (items.find((i) => i.kind === "iptest") ?? null),
    match: mi ? { reference: "", locked: false, corr: {}, ...mi } : { reference: cameras[0]?.id ?? "", locked: false, corr: {} },
    sources: scenes.map((s) => ({ id: s.id, name: s.name, kind: "scene" })),
    scenes, program: pv.program ?? scenes[0]?.id ?? "", preview: pv.preview ?? "",
    transition: { kind: opts.transition?.value ?? "cut", ms: opts.duration_ms?.value ?? 0, active: null },
    cues, cueIndex: items.findIndex((i) => i.kind === "cue" && i.current) < 0 ? -1 : cues.findIndex((c) => c.id === items.find((i) => i.kind === "cue" && i.current).id),
    cueNext: cues.findIndex((c) => items.some((i) => i.kind === "cue" && i.next && i.id === c.id)), rundown,
    titleTemplates: controls.filter((c) => c.id.startsWith("title:") && c.id !== "title_off").map((c) => ({ id: c.id.slice(6), name: c.label, fields: [{ id: "name", label: "Name", default: "" }, { id: "role", label: "Role", default: "" }, { id: "text", label: "Text", default: "" }] })),
    titlesOn: ctx.titlesOn ?? [],
    mixer: { channels, master, monitorOutput: (() => { const o = opts.monitor_output; return o ? { value: o.value ?? "", choices: (o.choices ?? []).map((c) => Array.isArray(c) ? [c[0], c[1]] : [c.value ?? c.id ?? "", c.label ?? c.name ?? c.value ?? c.id ?? ""]) } : null; })(), listenProgram: opts.monitor_program ? !!opts.monitor_program.value : null, ...(channels.some((c) => c.deviceState) || catalog ? { editable: true, devices, plugins: catalog ?? [] } : {}) },   // an engine with inputs and channels always lists its plugins, so a mixer with no channel yet can still be added to
    director: { on: !!pv.auto?.on, pace: opts.pace?.value ?? 50, speaking: {}, holdMs: 0, holdTotal: 15000, lastShot: 0, lastReason: pv.auto?.on ? "Auto-director is on" : "Off", test: null },
    standby: { enabled: true, attention: "Studio", phrases: { standby: "cut the feed", resume: "we're back" }, pending: pv.voice?.pending ? { kind: "standby", phrase: "(spoken phrase)", confidence: 1, until: now + 3000, total: 3000 } : null, active: !!standby?.active || !!pv.voice?.standby, undoUntil: 0, confirmMs: 3000, undoMs: 5000 },
    recording: { on: !!sv.live, phase: items.find((i) => i.kind === "recording")?.phase ?? (sv.live ? "recording" : "idle"), startedAt: ctx.recStart ?? now, isos: [] },
    backup: { on: false, bytes: 0, path: "" },
    stream: (() => { const st = items.find((i) => i.kind === "stream"); return { service: "", keySet: !!st?.destinations?.some((d) => d.keySet), live: !!st?.live, startedAt: 0 }; })(),
    edit: (() => { const e = items.find((i) => i.kind === "edit"); return { duration: 1000, events: [], titles: [], rendered: false, version: 1, exported: null, ...(e ?? {}) }; })(),
    captions,
    log: ctx.log ?? [], wizard: { done: true, picked: [], layout: "single" },
    notices: sv.status && /standby|cancel|resuming/i.test(sv.status) ? [{ id: ctx.noticeId ?? 1, text: sv.status, at: now }] : [],
    status: sv.status,
  };
}

const wireCue = (c, snap) => ({ name: c.name, actions: c.actions ?? [], ...(c.timerUs != null ? { timer_us: c.timerUs } : {}), ...(c.after != null ? { after: snap.cues[+c.after]?.id } : {}) });

/** Our press ids to the engine's: returns [request-op, id, arg] or throws. */
export function toRequest(id, arg, snap) {
  const press = (i, a) => ({ op: "press", id: i, arg: a ?? null });
  if (id.startsWith("layout:")) return press(id);
  switch (id) {
    case "set_preview": return press("preview:" + arg);
    case "scene_delete": return press("source_remove", { id: arg });
    case "take": case "cut": case "record": return press(id);
    case "media_import": case "media_remove": case "media_scene": case "media_play": case "media_pause": case "media_stop": case "media_restart": case "media_seek": case "media_set": return press(id, arg);   // the app host reads a file before the engine imports it
    case "cue_media": return press(id, arg);
    // The same rule as the button's label (studio.js): a stream that is starting or reconnecting is ended by the press too.
    case "stream": { const S = snap?.streamOut, busy = !!S?.live || !!S?.destinations?.some((d) => ["connecting", "live", "reconnecting"].includes(d.state)); return busy ? press("stream_stop") : press("stream_start"); }
    case "stream_dest_save": case "stream_dest_remove": case "stream_key": case "stream_start": case "stream_stop": case "stream_select": case "stream_backup": case "stream_ndi": return press(id, arg);
    case "live": case "bug_set": case "bug_enable": case "bug_clear": case "cue_bug": return press(id, arg);
    case "phone_offer": case "phone_answer": case "phone_reconnect": case "phone_close": return press(id, arg);
    case "follow_install": case "follow_load": case "follow_arm": case "follow_undo": case "follow_sensitivity": case "slides_next": case "slides_prev": case "slides_action": return press(id, arg);
    case "key": return press("key", { chord: arg });
    case "keys_set": case "keys_reset": return press(id, arg);
    case "cue_go": return press("go"); case "cue_back": return press("back");
    case "cue_goto": return press("cue:" + snap.cues[+arg]?.id);
    // The rundown's edits, by step id (design/STUDIO-RUNDOWN.md). `cue_arm` chooses what Next runs and puts nothing on air.
    case "cue_arm": if (!snap.rundown?.canArm) throw new Error(NOT_YET); return press("cue_arm", arg === null || arg === undefined ? null : { id: snap.cues[+arg]?.id });
    case "cue_add": return press("cue_add", wireCue(arg, snap));
    case "cue_add_many": return press("cue_add_many", { cues: arg.cues.map((c) => wireCue(c, snap)) });
    case "cue_remove": return press("cue_remove", { id: snap.cues[+arg]?.id });
    case "cue_move": return press("cue_move", { id: snap.cues[+arg.from]?.id, to: +arg.to });
    case "cue_rename": return press("cue_rename", { id: snap.cues[+arg.index]?.id, name: arg.name });
    case "cue_set": return press("cue_set_actions", { id: snap.cues[+arg.index]?.id, actions: arg.actions, ...(arg.timerUs !== undefined ? { timer_us: arg.timerUs } : {}) });
    case "rundown_undo": case "rundown_redo": return press(id);
    case "set_transition": return { op: "set_option", id: "transition", value: arg };
    case "set_duration": case "opt:transition_ms": return { op: "set_option", id: "duration_ms", value: +arg };
    case "title_show": return press("title:" + arg.template, arg.values);
    case "title_hide": return press("title_off");
    case "auto_arm": case "auto_undo": case "auto_sensitivity": case "auto_hold": case "auto_continue": case "auto_test": case "pres_resource_add": case "pres_resource_remove": case "pres_cast_scan": case "pres_project_save": case "pres_project_open": return press(id, arg);
    case "pres_clock_offset": return press("pres_clock_offset", arg);
    case "pause": return press("pause", arg);
    case "pause_card_set": return press("pause_card_set", arg);
    case "director_on": return snap.director.on === !!(arg ?? !snap.director.on) ? null : press("auto");
    case "director_resume": return press("auto_resume");
    case "director_pace": return { op: "set_option", id: "pace", value: +arg };
    case "standby_now": return snap.standby.active ? null : press("standby");
    case "standby_resume": return snap.standby.active ? press("standby") : null;
    case "standby_cancel": return press("voice_cancel");
    case "mixer_mute": return arg.id === "master" ? press("mutebus:" + (snap.mixer.master.bus ?? "master")) : press("mute:" + arg.id);
    case "mixer_gain": return { op: "set_option", id: (arg.id === "master" ? "busgain:" + (snap.mixer.master.bus ?? "master") : "gain:" + arg.id), value: arg.db };
    case "mixer_solo": return press("solo:" + arg.id);
    case "mixer_pan": return { op: "set_option", id: "pan:" + arg.id, value: +arg.pan };
    case "mixer_monitor_output": return { op: "set_option", id: "monitor_output", value: arg.id };
    case "mixer_listen_program": return { op: "set_option", id: "monitor_program", value: !!arg.on };
    case "mixer_monitor": return { op: "set_option", id: "monitor:" + arg.id, value: !!arg.on };
    case "channel_add": case "channel_remove": case "channel_rename": case "channel_input": return press(id, arg);
    case "plugin_add": return press(id, { channel: arg.id, plugin: arg.name });
    case "plugin_bypass": case "plugin_remove": return press(id, { channel: arg.id, slot: +arg.plugin });
    case "source_orient": return press(id, arg);
    case "rundown_save": case "rundown_load": case "rundown_delete": case "show_add": case "show_open": case "show_delete": case "preset_save": case "preset_apply": case "preset_delete": return press(id, arg);
    case "project_rename": case "project_save": case "project_open": case "project_new": case "project_delete": case "project_launch": case "project_first_run": case "project_samples": return press(id, arg);
    case "countdown_start": case "countdown_pause": case "countdown_reset": case "countdown_restart": return press(id, arg);
    case "overlay_add": case "overlay_edit": case "overlay_delete": case "overlay_show": case "overlay_hide": return press(id, arg);
    case "design_add": case "design_edit": case "design_layer_add": case "design_layer_edit": case "design_layer_delete": case "design_layer_move": case "design_save_preset": case "design_delete_preset": case "design_delete": case "design_show": case "design_hide": return press(id, arg);
    case "dismiss_notice": return null;
    case "vcam_on": case "vcam_source": case "vcam_format": case "vcam_mirror": case "vcam_flip": case "vmic_on": return press(id, arg);
    case "layout_clear": case "layout_save": case "layout_delete": case "layout_assign": case "auto_layout": case "auto_layout_resume": case "cue_layout": return press(id, arg);
    case "layout_ms": case "opt:layout_ms": return { op: "set_option", id: "layout_ms", value: +arg };
    case "layout_easing": case "opt:layout_easing": return { op: "set_option", id: "layout_easing", value: arg };
    case "pres_import_dismiss": case "pres_enable": case "pres_goto": case "pres_step": case "pres_clear": case "pres_slide_edit": case "pres_item_remove": case "pres_item_move": case "pres_announce_add": case "pres_import": case "pres_song_save": case "pres_song_add": case "pres_scripture_add": case "pres_look_apply": case "pres_look_save": case "pres_output": case "pres_identify": case "pres_identify_stop": case "pres_stage_set": case "pres_program": case "pres_trigger": case "pres_countdown": return press(id, arg);
    case "cam_add": case "cam_remove": case "cam_set": case "cam_ptz": case "cam_ptz_stop": case "cam_preset": case "ip_discover": case "ip_test": case "ip_add": case "ip_remove": case "ip_trust": case "match_reference": case "match_run": case "match_lock": case "match_clear": return press(id, arg);
    case "standby_heard": { // the real grammar wants the attention word first
      const att = (snap.standby.attention || "studio").toLowerCase(), said = String(arg.phrase);
      return press(id, { ...arg, phrase: said.toLowerCase().startsWith(att) ? said : `${att} ${said}` });
    }
    case "edit_move_cut": return press("edit:move_cut", { index: arg.index, at: arg.at * 1000 });
    case "edit_trim_out": return press("edit:trim_out", { segment: arg.segment, at: arg.at * 1000 });
    case "edit_add_cut": return press("edit:add_cut", { at: arg.at * 1000, scene: arg.scene });
    case "edit_set_shot": return press("edit:set_shot", { index: arg.index, scene: arg.scene });
    case "edit_remove_cut": return press("edit:delete_cut", { index: +arg });
    case "edit_delete_range": return press("edit:delete_range", { from_us: arg.from * 1000, to_us: arg.to * 1000 });
    case "edit_undo": return press("edit:undo"); case "edit_redo": return press("edit:redo");
    case "edit_title_add": return press("edit:add_title", { template: arg.template, values: arg.values, start: arg.start * 1000, end: arg.end * 1000 });
    case "edit_title_move": return press("edit:move_title", { index: arg.index, start: arg.start * 1000, end: arg.end * 1000 });
    case "edit_title_delete": return press("edit:delete_title", { index: +arg });
    case "edit_render": return press("rerender");
    case "edit_render_cancel": return press("rerender_cancel");
    case "edit_export": return press("edit_export", arg);
    case "cleanup_feature": case "cleanup_strength": case "cleanup_bypass": case "cleanup_learn": case "cleanup_freeze": case "cleanup_loudness": return press(id, arg);
    case "captions_on": case "captions_burn": case "captions_hide": case "captions_sidecar": case "captions_stream": case "caption_position": case "caption_size": case "captions_delay": case "captions_model": case "caption_say": case "caption_correct": return press(id, arg);
    case "chroma_on": case "chroma_set": case "chroma_preset": case "chroma_pick": case "chroma_keyer": return press(id, arg);
    case "chroma_external": return press(id, { program: arg });
    default: throw new Error(NOT_YET);
  }
}
