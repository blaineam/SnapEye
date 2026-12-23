// The lenses a phone offers to the browser camera page: judged from the labels the browser gives its cameras (a label is only
// there once the camera has been allowed). Pure, so a test drives it. Mirrors CameraLenses (Swift) and Lenses.kt (Android).
export const LENSES = ["Front", "Back", "Ultra Wide", "Telephoto"];

/** Which lens a camera is, or null for one not offered (a combined camera that switches lenses by itself, an external camera). */
export function lensOf(label) {
  const l = String(label || "").toLowerCase();
  if (!l || /triple|dual|virtual|desk view|external|usb/.test(l)) return null;
  if (/ultra/.test(l)) return /front|user|selfie/.test(l) ? null : "Ultra Wide";
  if (/tele/.test(l)) return "Telephoto";
  if (/front|user|selfie|facetime/.test(l)) return "Front";
  if (/back|rear|environment|wide/.test(l)) return "Back";
  return null;
}

/** The lenses to offer from `enumerateDevices()`'s list: Front, Back, Ultra Wide, Telephoto, each once (the first camera found). */
export function lensChoices(devices) {
  const by = {};
  for (const d of devices || []) {
    if (d.kind !== "videoinput") continue;
    const lens = lensOf(d.label);
    if (lens && !by[lens]) by[lens] = { id: d.deviceId, lens };
  }
  return LENSES.filter((l) => by[l]).map((l) => by[l]);
}

/** More than front and back: there is something to choose from. With two, the flip button says it all. */
export const offersChoice = (list) => list.length >= 3;

/** The lens after this one, going round (Front, Back, Ultra Wide, Telephoto, Front ...); the first when the current is unknown. */
export function nextLens(list, currentId) {
  const i = list.findIndex((x) => x.id === currentId);
  return list[(i + 1) % list.length];
}
