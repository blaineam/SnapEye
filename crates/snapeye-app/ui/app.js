// Small helpers shared by the app's windows. `withGlobalTauri` provides window.__TAURI__.
const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const me = () => T.window.getCurrentWindow();
const closeSelf = () => me().close();
// Escape closes the window it is pressed in, like a dialog.
if (document.body && document.body.dataset.escCloses !== "no") {
  addEventListener("keydown", (e) => { if (e.key === "Escape") closeSelf(); });
}
