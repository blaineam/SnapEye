// Loads the person's language (?lang=, else the browser's) and translates the page as it is drawn.
// Imported first by each page's script, so the page's own script runs after the language is in
// place and nothing flashes in English. A language that fails to load leaves the page in English.
import { start } from "./i18n.js";
try { await start(); } catch (e) { console.warn("i18n:", e); }
document.documentElement.style.visibility = "";   // unhidden here (the page hides itself first for a non-English language)
