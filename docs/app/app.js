// The page: draws whatever the engine's state says, and sends presses back. It does not know
// whether the engine is this browser or SnapEye running on another computer.
import { createLocalEngine } from "./engine.js";

const $ = (id) => document.getElementById(id);
const engine = createLocalEngine(window);
let lastSig = "";

function fmtSize(n) { return n > 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`; }

function render() {
  const s = engine.state();
  $("title").textContent = s.title;
  const st = $("status");
  st.textContent = s.status;
  st.classList.toggle("live", !!s.live);

  const c = $("controls");
  const sig = JSON.stringify(s.controls) + s.options.map((o) => o.id + o.label + o.type).join("|") + (s.preview ? s.preview.url : "") + s.items.map((i) => i.name).join("|");
  if (sig !== lastSig) {
    lastSig = sig;
    c.replaceChildren(...s.controls.map((x) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "btn " + (x.primary ? "btn-primary" : "btn-ghost") + (x.active ? " active" : "");
      b.textContent = x.label;
      b.disabled = !!x.disabled;
      b.onclick = () => run(x.id);
      return b;
    }));

    $("stage").hidden = !s.preview;
    if (s.preview) $("shot-img").src = s.preview.url;

    const opts = $("options");
    opts.replaceChildren(...s.options.map(optionRow));
    if (!s.options.length) opts.textContent = s.live ? "Options are locked while recording." : "";

    $("items-h").hidden = !s.items.length;
    $("items").replaceChildren(...s.items.map((i) => {
      const li = document.createElement("li");
      const a = document.createElement("a");
      a.href = i.url; a.download = i.name; a.textContent = i.name;
      const small = document.createElement("small");
      small.textContent = fmtSize(i.size);
      li.append(a, small);
      return li;
    }));
  }
  renderPhone(s.phone);
  const cap = s.capabilities;
  if (cap) {
    const can = [cap.screen && "capture the screen", cap.camera && "use the camera and microphone", cap.record && (cap.mp4 ? "record MP4" : "record WebM"), cap.clipboardImage && "copy pictures"].filter(Boolean);
    $("caps").textContent = can.length ? `This browser can: ${can.join(", ")}.` : "This browser can't capture anything here.";
  }
}

let phoneFor = "";
function renderPhone(ph) {
  $("phone").hidden = !ph;
  if (!ph) return;
  const words = { idle: "Use a phone as a camera and microphone. It connects straight to this computer.", waiting: "Waiting for the phone's code.", connecting: "Connecting...", connected: "Connected. The phone is your webcam and microphone for recordings.", failed: "Couldn't connect. Both devices need to be on the same network." };
  $("phone-status").textContent = words[ph.status];
  $("phone-start").hidden = ph.status !== "idle" && ph.status !== "failed";
  $("phone-link").hidden = !(ph.status === "waiting" || ph.status === "connecting");
  if (ph.url && ph.url !== phoneFor) { phoneFor = ph.url; $("phone-url").value = ph.url; $("phone-code").value = ""; }
  const v = $("phone-video");
  v.hidden = !ph.stream;
  if (ph.stream && v.srcObject !== ph.stream) v.srcObject = ph.stream;
  $("phone-off").hidden = ph.status === "idle";
}
$("phone-connect").onclick = () => run("phone-connect");
$("phone-answer").onclick = () => run("phone-answer", $("phone-code").value);
$("phone-off").onclick = () => run("phone-disconnect");
$("phone-copy").onclick = async () => { try { await navigator.clipboard.writeText($("phone-url").value); $("status").textContent = "Link copied."; } catch { $("phone-url").select(); } };

function optionRow(o) {
  const row = document.createElement("div");
  row.className = "opt";
  if (o.type === "note") { row.textContent = o.label; row.className = "hint"; return row; }
  const label = document.createElement("label");
  label.textContent = o.label;
  if (o.hint) { const h = document.createElement("small"); h.textContent = o.hint; label.append(h); }
  let input;
  if (o.type === "toggle") {
    input = document.createElement("input"); input.type = "checkbox"; input.checked = !!o.value;
    input.onchange = () => engine.setOption(o.id, input.checked);
  } else if (o.type === "range") {
    input = document.createElement("input"); input.type = "range"; input.min = o.min; input.max = o.max; input.value = o.value;
    input.oninput = () => engine.setOption(o.id, input.value);
  } else {
    input = document.createElement("select");
    o.choices.forEach(([v, t]) => { const op = document.createElement("option"); op.value = v; op.textContent = t; input.append(op); });
    input.value = String(o.value);
    input.onchange = () => engine.setOption(o.id, input.value);
  }
  input.id = "opt-" + o.id;
  label.htmlFor = input.id;
  row.append(label, input);
  return row;
}

async function run(id, arg) {
  try { await engine.press(id, arg); } catch (e) { $("status").textContent = String(e.message || e); }
}

// ---- drag on the picture to crop it
(() => {
  const shot = $("shot"), img = $("shot-img"), box = $("crop-box");
  let start = null;
  const pos = (e) => { const r = img.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  shot.addEventListener("pointerdown", (e) => { start = pos(e); shot.setPointerCapture(e.pointerId); box.hidden = true; });
  shot.addEventListener("pointermove", (e) => {
    if (!start) return;
    const p = pos(e);
    Object.assign(box.style, { left: Math.min(start.x, p.x) + "px", top: Math.min(start.y, p.y) + "px", width: Math.abs(p.x - start.x) + "px", height: Math.abs(p.y - start.y) + "px" });
    box.hidden = false;
  });
  shot.addEventListener("pointerup", (e) => {
    if (!start) return;
    const p = pos(e), r = img.getBoundingClientRect();
    const a = start; start = null; box.hidden = true;
    engine.cropFromDrag(a, p, { w: r.width, h: r.height });
  });
})();

// ---- keys, while the page is in front
addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || /^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) return;
  const ids = engine.state().controls.map((c) => c.id);
  const key = e.key.toLowerCase();
  if (key === "s" && ids.includes("screenshot")) run("screenshot");
  else if (key === "r" && ids.includes("record")) run("record");
  else if (key === "enter" && ids.includes("save")) run("save");
  else if (key === "escape" && ids.includes("discard")) run("discard");
});

engine.subscribe(render);
render();
setInterval(() => { if (engine.state().live) render(); }, 500);
window.snapeye = engine;   // for tests and curious people
