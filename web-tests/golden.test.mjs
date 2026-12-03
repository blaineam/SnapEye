// Golden connection codes shared with the native Android app (android/.../SnapCodeTest.kt).
// Codes made by this page's encoder must decode in Kotlin; codes made by Kotlin must decode here.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { decodeCode } from "../docs/app/phone.js";

const golden = JSON.parse(readFileSync(new URL("./fixtures/codes.json", import.meta.url), "utf8"));

for (const c of golden.cases) {
  test(`golden code decodes: ${c.name}`, async () => {
    assert.deepEqual(await decodeCode(c.code), c.description);
  });
}

// The Android unit test writes the codes its encoder makes; CI points this at that file.
const kotlin = process.env.SNAPEYE_KOTLIN_CODES;
test("codes made by the Android encoder decode in the browser client", { skip: !kotlin && "SNAPEYE_KOTLIN_CODES not set" }, async () => {
  const made = JSON.parse(readFileSync(kotlin, "utf8"));
  assert.ok(made.cases.length >= 3, "the Android test wrote its codes");
  for (const c of made.cases) assert.deepEqual(await decodeCode(c.code), c.description, c.name);
});

// The Swift (iOS and macOS) test writes the codes its encoder makes; CI points this at that file.
const swift = process.env.SNAPEYE_SWIFT_CODES;
test("codes made by the Swift encoder decode in the browser client", { skip: !swift && "SNAPEYE_SWIFT_CODES not set" }, async () => {
  const made = JSON.parse(readFileSync(swift, "utf8"));
  assert.ok(made.cases.length >= 3, "the Swift test wrote its codes");
  for (const c of made.cases) assert.deepEqual(await decodeCode(c.code), c.description, c.name);
});
