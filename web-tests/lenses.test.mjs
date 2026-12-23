// The browser camera page's lens list (docs/app/camera/lenses.js), from the labels a phone's browser gives its cameras.
import test from "node:test";
import assert from "node:assert/strict";
import { lensOf, lensChoices, offersChoice, nextLens } from "../docs/app/camera/lenses.js";

const dev = (id, label) => ({ kind: "videoinput", deviceId: id, label });

test("labels name the lens", () => {
  assert.equal(lensOf("Front Camera"), "Front");
  assert.equal(lensOf("Back Camera"), "Back");
  assert.equal(lensOf("Back Ultra Wide Camera"), "Ultra Wide");
  assert.equal(lensOf("Back Telephoto Camera"), "Telephoto");
  assert.equal(lensOf("camera2 1, facing front"), "Front");
  assert.equal(lensOf("camera2 0, facing back"), "Back");
});

test("combined, external and unlabelled cameras are not offered", () => {
  for (const l of ["Back Triple Camera", "Back Dual Wide Camera", "USB Webcam", "", undefined, "Desk View Camera"]) assert.equal(lensOf(l), null, String(l));
});

test("a phone with four lenses offers them in order, whatever order the browser lists them", () => {
  const list = lensChoices([dev("t", "Back Telephoto Camera"), dev("b", "Back Camera"), dev("f", "Front Camera"), dev("u", "Back Ultra Wide Camera"), { kind: "audioinput", deviceId: "m", label: "Microphone" }]);
  assert.deepEqual(list.map((x) => x.lens), ["Front", "Back", "Ultra Wide", "Telephoto"]);
  assert.deepEqual(list.map((x) => x.id), ["f", "b", "u", "t"]);
  assert.ok(offersChoice(list));
});

test("front and back only: the flip button is enough", () => {
  const list = lensChoices([dev("b", "Back Camera"), dev("f", "Front Camera")]);
  assert.equal(offersChoice(list), false);
  assert.deepEqual(lensChoices([]), []);
});

test("the next lens goes round and starts at the first when the current one is unknown", () => {
  const list = lensChoices([dev("f", "Front Camera"), dev("b", "Back Camera"), dev("u", "Back Ultra Wide Camera")]);
  assert.equal(nextLens(list, "f").id, "b");
  assert.equal(nextLens(list, "u").id, "f");
  assert.equal(nextLens(list, "gone").id, "f");
});
