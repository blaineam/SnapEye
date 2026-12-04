// A words lint over the site and browser client: nothing a person sees may use a word from the
// shared list. Third-party code in docs/app/vendor and the test baselines are not ours to edit.
import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { findForbidden, forbiddenWords } from "./words.mjs";

const root = fileURLToPath(new URL("../docs", import.meta.url));
const TEXT = new Set([".html", ".js", ".mjs", ".css", ".json", ".webmanifest", ".md", ".txt", ".svg", ".xml"]);
function* walk(dir) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (n === "vendor" || n === "node_modules") continue;
    if (statSync(p).isDirectory()) yield* walk(p);
    else if (TEXT.has(extname(p))) yield p;
  }
}

test("the shared word list loads and has the expected words", () => {
  const w = forbiddenWords();
  assert.ok(w.length >= 10 && w.includes("pulpit") && w.includes("choir"));
});

test("nothing under docs/ uses a forbidden word", () => {
  const hits = [];
  for (const f of walk(root)) {
    const found = findForbidden(readFileSync(f, "utf8"));
    if (found.length) hits.push(`${f.slice(root.length + 1)}: ${found.join(", ")}`);
  }
  assert.deepEqual(hits, [], `forbidden words in:\n${hits.join("\n")}`);
});
