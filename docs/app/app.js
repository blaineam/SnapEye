// The page. It draws whatever the engine's state says and sends presses back; it does not know
// whether the engine is this browser or SnapEye running on another computer.
import { createLocalEngine } from "./engine.js";
import "./i18n/boot.js";   // the person's language, loaded before anything is drawn
import { clock, setNote } from "./lib.js";

const engine = createLocalEngine(window);
const $ = (id) => document.getElementById(id);
const SVG = "http://www.w3.org/2000/svg";

/** h("div", {class: "x", onclick: fn}, child, "text") */
function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) el[k] = v;
    else if (k === "class") el.className = v;
    else if (k === "value") el.value = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  el.append(...kids.flat().filter((x) => x != null && x !== false));
  return el;
}
function icon(id) {
  const s = document.createElementNS(SVG, "svg");
  s.setAttribute("class", "ic"); s.setAttribute("aria-hidden", "true");
  const u = document.createElementNS(SVG, "use"); u.setAttribute("href", `#i-${id}`);
  s.append(u);
  return s;
}
const run = async (id, arg) => { try { await engine.press(id, arg); } catch (e) { flash(String(e.message || e), true); } };
const size = (n) => (n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`);

// ---- messages fade after a few seconds
let flashTimer = 0, lastMessage = "";
function flash(text, bad) {
  const n = $("note");
  setNote(n, text); n.classList.toggle("bad", !!bad);
  clearTimeout(flashTimer);
  if (text) flashTimer = setTimeout(() => (n.textContent = ""), 5000);
}

// ---- the top bar
const PILL = { idle: "Ready", review: "Review", recording: "Recording", unsupported: "Unavailable" };
function renderBar(s) {
  const pill = $("pill");
  pill.dataset.phase = s.phase;
  $("pill-text").textContent = s.phase === "recording" ? `Recording ${clock(s.elapsed)}` : PILL[s.phase];
  if (s.message !== lastMessage) {
    lastMessage = s.message;
    flash(s.message, /refused|failed|No |busy|can't|cannot|couldn't|damaged|doesn't/i.test(s.message));
  }
}

// ---- the stage: what you do right now
let stageSig = "";
function renderStage(s) {
  const sig = [s.phase, s.controls.map((c) => c.id + c.disabled).join(","), s.preview ? s.preview.url : "", s.unsupported].join("|");
  if (sig === stageSig) { const t = $("timer"); if (t) t.textContent = clock(s.elapsed); return; }
  stageSig = sig;
  const box = $("controls");
  const has = (id) => s.controls.find((c) => c.id === id);
  let kids;
  if (s.phase === "idle") kids = idle(s, has);
  else if (s.phase === "review") kids = review(s, has);
  else if (s.phase === "recording") kids = recording(s);
  else kids = unsupported(s);
  // If the keyboard was on a control that is about to be replaced, keep it in the stage.
  const hadFocus = box.contains(document.activeElement);
  box.replaceChildren(...kids);
  if (hadFocus) (box.querySelector("button.primary, button.danger, button.choice") || box.querySelector("button"))?.focus();
}

function idle(s, has) {
  const choices = [];
  if (has("screenshot")) choices.push(h("button", { class: "choice", type: "button", onclick: () => run("screenshot") },
    h("span", { class: "badge" }, icon("shot")),
    h("span", { class: "t" }, h("strong", {}, "Take a screenshot"),
      h("span", { class: "d" }, "Capture a screen, window or tab, then crop and save it.")),
    h("span", { class: "keys" }, "Press ", h("kbd", { "data-no-i18n": true }, "S"))));
  if (has("record")) choices.push(h("button", { class: "choice rec", type: "button", onclick: () => run("record") },
    h("span", { class: "badge" }, icon("rec")),
    h("span", { class: "t" }, h("strong", {}, "Start recording"),
      h("span", { class: "d" }, "Record the screen with sound, your microphone and a webcam overlay.")),
    h("span", { class: "keys" }, "Press ", h("kbd", { "data-no-i18n": true }, "R"))));
  return [h("div", { class: "choose" }, ...choices), h("p", { class: "hintline" }, "Your browser will ask which screen, window or tab to share.")];
}

function review(s, has) {
  const p = s.preview;
  const label = h("b", {});
  const box = h("div", { class: "crop", hidden: true }, label);
  const img = h("img", { id: "shot-img", src: p.url, alt: "The screenshot you just took. Drag on it to crop.", draggable: "false" });
  img.ondragstart = (e) => e.preventDefault();
  const shot = h("div", { class: "shot" }, img, box);
  wireCrop(shot, img, box, label, p);
  return [h("div", { class: "review" },
    shot,
    h("div", { class: "review-foot" },
      h("span", { class: "meta" }, `${p.width} × ${p.height} px · drag on the picture to crop`),
      h("div", { class: "actions" },
        h("button", { class: "btn2 quiet", type: "button", onclick: () => run("discard") }, icon("trash"), "Discard"),
        has("copy") && h("button", { class: "btn2", type: "button", onclick: () => run("copy") }, icon("copy"), "Copy"),
        h("button", { class: "btn2 primary", type: "button", onclick: () => run("save") }, icon("down"), "Save"))))];
}

function wireCrop(shot, img, box, label, p) {
  let start = null;
  const pos = (e) => { const r = img.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top, w: r.width, h: r.height }; };
  shot.onpointerdown = (e) => { e.preventDefault(); start = pos(e); shot.setPointerCapture(e.pointerId); box.hidden = true; };
  shot.onpointermove = (e) => {
    if (!start) return;
    const q = pos(e);
    const [x0, x1] = [Math.max(0, Math.min(start.x, q.x)), Math.min(q.w, Math.max(start.x, q.x))];
    const [y0, y1] = [Math.max(0, Math.min(start.y, q.y)), Math.min(q.h, Math.max(start.y, q.y))];
    Object.assign(box.style, { left: x0 + "px", top: y0 + "px", width: x1 - x0 + "px", height: y1 - y0 + "px" });
    label.textContent = `${Math.round(((x1 - x0) / q.w) * p.width)} × ${Math.round(((y1 - y0) / q.h) * p.height)}`;
    box.hidden = false;
  };
  shot.onpointercancel = () => { start = null; box.hidden = true; };
  shot.onpointerup = (e) => {
    if (!start) return;
    const q = pos(e), a = start; start = null; box.hidden = true;
    engine.cropFromDrag(a, q, { w: q.w, h: q.h });
  };
}

function recording(s) {
  const o = (id) => (s.options.find((x) => x.id === id) || {}).value;
  const phone = s.phone && s.phone.status === "connected" && o("phone_camera");
  const chips = [
    h("span", { class: "chip" }, icon("rec"), "Screen"),
    o("system_audio") && h("span", { class: "chip" }, icon("sound"), "Screen sound"),
    o("microphone") && h("span", { class: "chip" }, icon("mic"), phone && o("phone_mic") ? "Phone microphone" : "Microphone"),
    o("webcam") && h("span", { class: "chip" }, icon(phone ? "phone" : "cam"), phone ? "Phone camera" : "Webcam"),
    o("separate_file") && h("span", { class: "chip" }, icon("cam"), "Separate camera file"),
  ];
  return [h("div", { class: "live" },
    h("span", { class: "label" }, h("i"), "Recording"),
    h("div", { class: "timer", id: "timer", "aria-hidden": "true" }, clock(s.elapsed)),
    h("div", { class: "chips" }, ...chips),
    h("button", { class: "btn2 danger big", type: "button", onclick: () => run("record") }, icon("stop"), "Stop recording"),
    h("p", { class: "hintline", style: "margin:0" }, "You can also press ", h("kbd", { "data-no-i18n": true }, "R"), " or use the browser's own Stop sharing bar."))];
}

function unsupported(s) {
  return [h("div", { class: "empty-state" },
    h("div", { class: "badge" }, icon("info")),
    h("h2", {}, "Capture isn't available here"),
    h("p", {}, s.unsupported || "This browser can't capture the screen."),
    s.phone && h("p", { style: "margin-top:12px" }, "You can still use this device as a camera: open SnapEye on a computer and connect it with the Phone camera link."))];
}

// ---- the library
let libSig = "";
function renderLibrary(s) {
  const sig = s.items.map((i) => i.name).join("|");
  if (sig === libSig) return;
  libSig = sig;
  $("lib-count").textContent = s.items.length ? `${s.items.length} ${s.items.length === 1 ? "file" : "files"}` : "";
  $("lib-empty").hidden = s.items.length > 0;
  $("items").replaceChildren(...s.items.map((i) => h("li", { class: "card2" },
    i.kind === "image"
      ? h("img", { class: "thumb", src: i.url, alt: "" })
      : h("video", { class: "thumb", src: i.url + "#t=0.4", muted: true, preload: "metadata", playsinline: true, "aria-hidden": "true" }),
    h("div", { class: "body" },
      h("div", { class: "name", title: i.name }, i.name),
      h("div", { class: "row" },
        h("span", { class: "meta" }, i.kind === "image" ? "Picture" : "Recording", ` · ${size(i.size)}`),
        h("a", { class: "btn2 small", href: i.url, download: i.name, "aria-label": `Download ${i.name}` }, icon("down"), "Download"))))));
}

// ---- the settings
let inspSig = "", codeDraft = "";
const find = (s, id) => s.options.find((o) => o.id === id);

function renderInspector(s) {
  const o = (id) => (find(s, id) || {}).value;
  const sig = JSON.stringify([s.options.map((x) => x.id), !!o("webcam"), !!o("phone_camera"), !!o("microphone"), s.phone && [s.phone.status, s.phone.url], s.locked]);
  $("inspector").dataset.locked = String(s.locked);
  $("inspector").inert = !!s.locked;   // settings are fixed while recording: not focusable either
  if (sig !== inspSig) {
    inspSig = sig;
    $("inspector").replaceChildren(...inspector(s));
  } else syncValues(s);
}

function toggle(s, id, label, hint) {
  const opt = find(s, id);
  if (!opt) return null;
  const input = h("input", { type: "checkbox", id: "opt-" + id, role: "switch", checked: !!opt.value, onchange: () => engine.setOption(id, input.checked) });
  return h("div", { class: "setting" },
    h("div", {}, h("label", { for: "opt-" + id }, label), hint && h("small", {}, hint)),
    h("span", { class: "switch" }, input, h("i")));
}

function segmented(s, id, label, choices, onPick) {
  const opt = find(s, id);
  if (!opt && !onPick) return null;
  const cur = () => String(onPick ? onPick.get() : find(engine.state(), id).value);
  const seg = h("div", { class: "seg", role: "group", "aria-label": label, "data-seg": id },
    ...choices.map(([v, t]) => h("button", { type: "button", "data-v": v, "aria-pressed": String(cur() === v), onclick: () => (onPick ? onPick.set(v) : engine.setOption(id, v)) }, t)));
  return h("div", { class: "setting" }, h("span", { class: "lbl" }, label), seg);
}

function corner(s) {
  const opt = find(s, "corner");
  if (!opt) return null;
  const grid = h("div", { class: "corners", role: "group", "aria-label": "Webcam corner" },
    ...[["top_left", "Top left"], ["top_right", "Top right"], ["bottom_left", "Bottom left"], ["bottom_right", "Bottom right"]].map(([v, t]) =>
      h("button", { type: "button", "data-v": v, title: t, "aria-label": t, "aria-pressed": String(opt.value === v), onclick: () => engine.setOption("corner", v) })));
  return h("div", { class: "setting" }, h("span", { class: "lbl" }, "Position"), grid);
}

function slider(s, id, label, suffix) {
  const opt = find(s, id);
  if (!opt) return null;
  const out = h("output", { for: "opt-" + id }, opt.value + suffix);
  const input = h("input", { type: "range", id: "opt-" + id, min: opt.min, max: opt.max, value: opt.value, oninput: () => { out.textContent = input.value + suffix; engine.setOption(id, input.value); } });
  return h("div", { class: "setting" }, h("label", { for: "opt-" + id }, label), h("div", { class: "range" }, input, out));
}

function group(title, ico, ...kids) {
  const k = kids.flat().filter(Boolean);
  return k.length ? h("section", { class: "group" }, h("h3", {}, icon(ico), title), ...k) : null;
}

function inspector(s) {
  const o = (id) => (find(s, id) || {}).value;
  const phoneOn = s.phone && s.phone.status === "connected";
  const sound = group("Sound", "sound",
    toggle(s, "system_audio", "Sound from the screen", "Where the browser offers it, for a tab or the whole screen"),
    toggle(s, "microphone", "Microphone"),
    o("microphone") && toggle(s, "mic_cleanup", "Clean up the microphone", "Noise, echo and level, by the browser"),
    o("microphone") && phoneOn && h("div", { class: "nested" }, toggle(s, "phone_mic", "Use the phone's microphone")));

  const source = s.phone && find(s, "webcam") && o("webcam")
    ? segmented(s, "phone_camera", "Camera", [["false", "This computer"], ["true", "Phone"]], { get: () => String(!!o("phone_camera")), set: (v) => engine.setOption("phone_camera", v === "true") })
    : null;
  const camera = group("Camera", "cam",
    toggle(s, "webcam", "Show a webcam in recordings"),
    o("webcam") && h("div", { class: "nested" },
      source,
      s.phone && o("phone_camera") && phoneCard(s),
      corner(s), slider(s, "size", "Size", "%"), toggle(s, "mirror", "Mirror the picture")),
    toggle(s, "separate_file", "Also save the camera on its own", "Full resolution, in a separate file"));

  const output = group("Output", "down",
    segmented(s, "format", "Picture format", [["png", "PNG"], ["jpeg", "JPEG"], ["webp", "WebP"]]),
    segmented(s, "fps", "Frame rate", [["24", "24"], ["30", "30"], ["60", "60"]]),
    s.options.find((x) => x.id === "_note") && h("p", { class: "muted", style: "font-size:13px;margin:4px 0 0" }, "This browser saves recordings as WebM."));

  return [h("h2", { class: "sr-only" }, "Settings"), sound, camera, output].filter(Boolean);
}

function phoneCard(s) {
  const ph = s.phone;
  const st = ph.status;
  const advanced = h("details", {}, h("summary", {}, "Phone on another network?"),
    toggle(s, "phone_stun", "Allow other networks", "Asks a public server (Google's) for your address. Leave off to keep everything on your own network."));
  if (st === "connected") {
    const v = h("video", { id: "phone-video", autoplay: true, muted: true, playsinline: true, "aria-label": "The phone's camera" });
    v.srcObject = ph.stream;
    return h("div", { class: "phone" },
      h("div", { class: "ok" }, icon("check"), "Phone connected"),
      v,
      h("button", { class: "btn2 small quiet", type: "button", onclick: () => run("phone-disconnect") }, "Disconnect"));
  }
  if (st === "waiting" || st === "connecting") {
    const url = h("input", { type: "text", id: "phone-url", readonly: true, value: ph.url, "aria-label": "Link to open on the phone" });
    const code = h("textarea", { id: "phone-code", rows: 3, placeholder: "Paste the code here", "aria-label": "Code from the phone", oninput: () => (codeDraft = code.value) });
    code.value = codeDraft;
    return h("div", { class: "phone" },
      h("ol", { class: "steps" },
        h("li", { class: "now" }, h("span", { class: "n" }, "1"), h("div", {},
          h("strong", {}, "Open this link on the phone"), url,
          h("div", { class: "actions" },
            h("button", { class: "btn2 small", type: "button", onclick: async () => { try { await navigator.clipboard.writeText(ph.url); flash("Link copied."); } catch { url.select(); } } }, icon("copy"), "Copy link"),
            navigator.share && h("button", { class: "btn2 small", type: "button", onclick: () => navigator.share({ url: ph.url }).catch(() => {}) }, "Share")))),
        h("li", { class: st === "connecting" ? "now" : "" }, h("span", { class: "n" }, "2"), h("div", {},
          h("strong", {}, "Paste the code it shows"), code,
          h("button", { class: "btn2 small primary", type: "button", onclick: () => run("phone-answer", code.value) }, "Connect")))),
      h("button", { class: "btn2 small quiet", type: "button", onclick: () => run("phone-disconnect") }, "Cancel"),
      advanced);
  }
  return h("div", { class: "phone" },
    h("p", {}, st === "failed" ? "Couldn't connect. Both devices need to be on the same network." : "Use your phone's camera and microphone. It connects straight to this computer."),
    h("button", { class: "btn2 small primary", id: "phone-connect", type: "button", onclick: () => { codeDraft = ""; run("phone-connect"); } }, icon("phone"), "Connect a phone"),
    h("p", {}, "Until a phone is connected, recordings use this computer's camera."),
    advanced);
}

/** Keep the controls in step with the engine without rebuilding them (so a slider can be dragged). */
function syncValues(s) {
  for (const o of s.options) {
    const el = document.getElementById("opt-" + o.id);
    if (el && el.type === "checkbox" && el.checked !== !!o.value) el.checked = !!o.value;
    if (el && el.type === "range" && document.activeElement !== el) el.value = o.value;
  }
  for (const b of document.querySelectorAll("#inspector .seg button[data-v], #inspector .corners button[data-v]")) {
    const id = b.closest(".corners") ? "corner" : null;
    if (id) b.setAttribute("aria-pressed", String(s.options.find((x) => x.id === "corner").value === b.dataset.v));
  }
  const seg = (id, cur) => document.querySelectorAll(`#inspector .seg[data-seg="${id}"] button`).forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === String(cur))));
  const get = (id) => (find(s, id) || {}).value;
  seg("format", get("format")); seg("fps", get("fps")); seg("phone_camera", !!get("phone_camera"));
}

// ---- keys, while the page is in front
addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || /^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) return;
  const ids = engine.state().controls.map((c) => c.id);
  const k = e.key.toLowerCase();
  if (k === "s" && ids.includes("screenshot")) run("screenshot");
  else if (k === "r" && ids.includes("record")) run("record");
  else if (k === "enter" && ids.includes("save")) run("save");
  else if (k === "escape" && ids.includes("discard")) run("discard");
});

// The footer lists what this browser can and cannot do. Each phrase is its own element, so each is
// translated by itself; the words, read in order, are the same English sentence as before.
let capsSig = "";
function renderCaps(s) {
  const cap = s.capabilities;
  const can = [cap.screen && "capture the screen", cap.camera && "use the camera and microphone", cap.record && (cap.mp4 ? "record MP4" : "record WebM"), cap.clipboardImage && "copy pictures"].filter(Boolean);
  const missing = [
    !cap.screen && "screen capture (this browser has no way to share a screen)",
    !cap.record && "recording (this browser has no video recorder)",
    !cap.camera && "camera and microphone (not offered here)",
    !cap.clipboardImage && "copying pictures",
  ].filter(Boolean);
  const sig = can.join("|") + "#" + missing.join("|");
  if (sig === capsSig) return;
  capsSig = sig;
  const list = (items, sep) => items.flatMap((t, i) => [i ? sep : "", h("span", {}, t)]).filter((x) => x !== "");
  $("caps").replaceChildren(...(can.length ? [h("span", {}, "This browser can"), " ", ...list(can, ", ")] : [h("span", {}, "This browser can't capture anything here")]),
    ...(missing.length ? [". ", h("span", {}, "Not available here:"), " ", ...list(missing, "; ")] : []));
}

function render() {
  const s = engine.state();
  renderCaps(s);
  renderBar(s); renderStage(s); renderLibrary(s); renderInspector(s);
}
engine.subscribe(render);
render();
setInterval(() => { const s = engine.state(); if (s.live) { renderBar(s); const t = $("timer"); if (t) t.textContent = clock(s.elapsed); } }, 250);
window.snapeye = engine;   // for tests and curious people

// ---- app chrome: sections on small screens, the About sheet, and installing for offline use
for (const b of document.querySelectorAll(".tabbar button")) b.onclick = () => {
  document.body.dataset.view = b.dataset.go;
  document.querySelectorAll(".tabbar button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
};
$("about-open").onclick = () => $("about").showModal();
$("about").addEventListener("click", (e) => { if (e.target === $("about")) $("about").close(); });
if ("serviceWorker" in navigator && location.protocol.startsWith("http")) navigator.serviceWorker.register("sw.js").catch(() => {});
