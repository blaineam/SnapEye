// The desktop app's side of the plan: when this page runs inside the SnapEye window (Windows,
// Linux), `window.snapeyePlan` is wired to the app's licensing commands. A phone or a browser that
// opens this page from the computer has no such door, so it can look and be refused but never buy
// or grant itself anything: plan.js tells it to use the computer.
//
// The prices and the trial come from the licensing service through the app, never from this file.
export function installPlanHost() {
  const inv = window.__TAURI__?.core?.invoke;
  if (typeof inv !== "function" || window.snapeyePlan) return;
  window.snapeyePlan = {
    restoreByKey: true,
    loadPlans: async () => (await inv("plan_plans")).plans,
    // `plan` is one of the service's plan ids; with none (the list did not load) the yearly plan.
    subscribe: async (plan) => {
      try { await inv("plan_subscribe", { plan: plan || "snapeye-studio-yearly" }); } catch { throw new Error("offline"); }
      return "checkout";
    },
    restore: async (input) => inv("plan_restore", { input: String(input || "") }),
    manage: async () => { await inv("plan_manage"); },
    // Something paid was refused outside this page (the tray's virtual camera): which feature, once.
    wanted: async () => inv("plan_paywall_wanted"),
  };
}
