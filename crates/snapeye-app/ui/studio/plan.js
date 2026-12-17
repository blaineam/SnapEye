// The plan: what needs SnapEye Studio (recording and going live), how a lock is drawn, the paywall
// and the plan item in settings. The engine decides (it refuses a gated press with code
// "paid_feature"); this page only draws what the engine's `entitlement` item says and opens the
// paywall when a press is refused. Nothing here ever hides, blocks or deletes what was already made.
import { esc } from "./ui-lib.js";

export const REASON = "Recording and going live need SnapEye Studio. You can try everything else.";
const LOCK = '<svg class="lockic" viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/></svg>';

/** What the engine says about the plan (the page's own copy of the `entitlement` item). */
export const planOf = (s) => s?.plan ?? null;
/** Is this feature (`recording` or `live`) off for this plan? Never true before the app speaks. */
export const locked = (s, feature) => { const p = planOf(s); return !!(p && p.enforced && p.locked.includes(feature)); };
/** The small lock drawn beside a gated control: shown, never hidden, with the reason on hover. */
export const lockMark = (s, feature) => (locked(s, feature) ? `<span class="lock" data-lock="${feature}" title="Needs SnapEye Studio" role="img" aria-label="Needs SnapEye Studio">${LOCK}</span>` : "");

/** The same lock as an element, for controls built with DOM calls. */
export const lockEl = (s, feature) => { if (!locked(s, feature)) return null; const t = document.createElement("template"); t.innerHTML = lockMark(s, feature); return t.content.firstElementChild; };

export const PLAN_NAMES = { free: "Free preview", trial: "Trial", active: "SnapEye Studio", grace: "Grace period", expired: "Expired" };
const SOURCES = { storekit: "App Store", licence: "Licence", suite: "Miller Suite" };

/** The platform's purchase hook. A build that can sell the plan sets `window.snapeyePlan` with
 *  `subscribe()`, `restore()`, `manage()` and an optional `price` (the store's own string). */
const platform = () => (typeof window !== "undefined" && window.snapeyePlan) || null;

export const optionalSupport = "Paid features are completely optional. Paying funds new features and the fixes each new device or operating system update requires. SnapEye is made and kept up by one person, in spare time, alongside more than twenty-four other apps, and it does not earn enough to live on. If you find it useful, your support is appreciated. The free app stays free either way.";

// What a platform's restore or purchase answers, in words (the host sends a code, never a sentence).
const NOTES = {
  checkout: "Finish the purchase in your browser. Studio unlocks here when it is done.",
  active: "Your plan is active.",
  pending: "The payment is still going through. Try again in a moment.",
  nothing: "Nothing to restore yet. Enter your licence key or sign-in code.",
  invalid: "That key or code was not accepted.",
  offline: "Could not reach the licensing service. Check your connection and try again.",
};
const say = (r, fallback = "") => (typeof r === "string" && NOTES[r] ? NOTES[r] : fallback);

const buy = (name) => async (note, arg) => {
  const hook = platform();
  if (!hook || typeof hook[name] !== "function") { note("Purchases are handled by the app you installed. This page can't open the store itself."); return; }
  try { const r = await hook[name](arg); note(say(r, name === "subscribe" && hook.loadPlans ? NOTES.checkout : "")); } catch (e) { const m = e?.message ?? String(e); note(say(m, m)); }
};
const subscribe = buy("subscribe"), restore = buy("restore"), manage = buy("manage");

const periodLabel = (p) => `${p.period === "year" ? "Yearly" : p.period === "month" ? "Monthly" : "Lifetime"} {1}`;
/** One button per plan the service lists: its own price, and the trial only where the service says there is one. */
function planButtons(plans) {
  return plans.map((p) => `<button class="btn ${p.period === "year" ? "primary" : ""}" data-pwplan="${esc(p.id)}" data-testid="paywall-plan-${esc(p.period)}"><span>${esc(periodLabel(p)).replace("{1}", `<span data-no-i18n>${esc(p.price ?? "")}</span>`)}</span>${p.trial_days ? ` <span class="small">7-day free trial</span>` : ""}</button>`).join("");
}

/** Open the paywall (a refused press, or the Subscribe button in settings). */
export function openPaywall(s, feature) {
  const d = document.getElementById("paywall"); if (!d) return;
  const p = planOf(s), renew = p?.plan === "expired", hook = platform();
  d.innerHTML = `<h2>SnapEye Studio</h2>
    <p data-testid="paywall-reason">${esc(REASON)}</p>
    ${hook?.price ? `<p><b data-no-i18n data-testid="paywall-price">${esc(hook.price)}</b></p>` : ""}
    <p class="muted small" data-testid="paywall-support">${esc(optionalSupport)}</p>
    <div class="row" data-pwplans data-testid="paywall-plans"></div>
    <p class="small" data-pwnote role="status" data-testid="paywall-note"></p>
    <div class="row"><button class="btn primary" data-pw="subscribe" data-testid="paywall-subscribe">${renew ? "Renew" : "Subscribe"}</button><button class="btn" data-pw="restore" data-testid="paywall-restore">Restore purchases</button><button class="btn quiet" data-pw="close" data-testid="paywall-close">Keep trying everything else</button></div>
    ${hook?.restoreByKey ? `<div class="row"><input data-pwkey data-testid="paywall-key" type="text" autocomplete="off" spellcheck="false" placeholder="Licence key or sign-in code" aria-label="Licence key or sign-in code"></div>` : ""}`;
  d.dataset.feature = feature || "";
  const note = (t) => { d.querySelector("[data-pwnote]").textContent = t; };
  d.querySelector('[data-pw="subscribe"]').onclick = () => subscribe(note);
  d.querySelector('[data-pw="restore"]').onclick = () => restore(note, d.querySelector("[data-pwkey]")?.value ?? "");
  d.querySelector('[data-pw="close"]').onclick = () => d.close();
  // The platform lists its plans (with the service's prices); until it answers, Subscribe stands.
  if (typeof hook?.loadPlans === "function") {
    Promise.resolve(hook.loadPlans()).then((plans) => {
      const box = d.querySelector("[data-pwplans]"); if (!box || !Array.isArray(plans) || !plans.length) return;
      box.innerHTML = planButtons(plans);
      d.querySelector('[data-pw="subscribe"]').hidden = true;
      box.querySelectorAll("[data-pwplan]").forEach((b) => (b.onclick = () => subscribe(note, b.dataset.pwplan)));
    }).catch(() => {});
  }
  if (!d.open) d.showModal();
}

const when = (t) => (t ? new Date(t * (t < 1e12 ? 1000 : 1)).toLocaleDateString() : null);

/** Settings: the plan, where it comes from, when it ends, Manage and Restore. */
export const planView = {
  render(s) {
    const p = planOf(s);
    if (!p || !p.enforced) return `<div class="card"><div class="empty" data-testid="plan-none">Every part of Studio is open in this build.</div></div>`;
    const paid = !!p.paid, ends = paid ? (p.expires_at ? when(p.expires_at) : "never") : null;
    return `<div class="grid"><div class="card" data-testid="plan-card"><h2>Your plan</h2>
      <p><b data-testid="plan-name">${esc(PLAN_NAMES[p.plan] ?? p.plan)}</b></p>
      ${paid ? `<p class="muted"><span>Source:</span> <b data-testid="plan-source">${esc(SOURCES[p.source] ?? p.source ?? "")}</b></p><p class="muted"><span>Ends:</span> <b data-testid="plan-ends" ${p.expires_at ? "data-no-i18n" : ""}>${esc(ends)}</b></p>` : `<p class="muted" data-testid="plan-reason">${esc(p.reason || REASON)}</p>`}
      <div class="row">${paid ? `<button class="btn" data-plan="manage" data-testid="plan-manage">Manage</button>` : `<button class="btn primary" data-plan="subscribe" data-testid="plan-subscribe">${p.plan === "expired" ? "Renew" : "Subscribe"}</button>`}<button class="btn" data-plan="restore" data-testid="plan-restore">Restore purchases</button></div>
      ${platform()?.restoreByKey ? `<div class="row"><input data-plankey data-testid="plan-key" type="text" autocomplete="off" spellcheck="false" placeholder="Licence key or sign-in code" aria-label="Licence key or sign-in code"></div>` : ""}
      <p class="small" data-plannote role="status" data-testid="plan-note"></p></div>
      <div class="card"><h2>What the plan covers</h2>
      <p class="muted small">Recording and going live (streaming, network video, the virtual camera and microphone, and slides sent to another screen) need the plan. Everything else works without it.</p>
      <p class="muted small">Nothing you made is ever removed: recordings, projects, edits and exports stay open and editable whatever the plan.</p>
      <p class="muted small" data-testid="plan-support">${esc(optionalSupport)}</p></div></div>`;
  },
  mount(main, s) {
    const note = (t) => { const n = main.querySelector("[data-plannote]"); if (n) n.textContent = t; };
    // A platform that sells several plans shows them in the paywall; one that does not buys straight away.
    main.querySelectorAll("[data-plan]").forEach((b) => (b.onclick = () => {
      if (b.dataset.plan === "subscribe" && typeof platform()?.loadPlans === "function") return openPaywall(s);
      return ({ subscribe, restore, manage })[b.dataset.plan](note, b.dataset.plan === "restore" ? main.querySelector("[data-plankey]")?.value ?? "" : undefined);
    }));
  },
};
