// The shared list of words that must not appear in anything a person sees (design/forbidden-words.txt).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const forbiddenWords = () => readFileSync(fileURLToPath(new URL("../design/forbidden-words.txt", import.meta.url)), "utf8")
  .split("\n").map((l) => l.trim().toLowerCase()).filter((l) => l && !l.startsWith("#"));
export const findForbidden = (text) => { const t = String(text).toLowerCase(); return forbiddenWords().filter((w) => t.includes(w)); };
