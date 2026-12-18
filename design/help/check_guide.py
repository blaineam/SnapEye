#!/usr/bin/env python3
"""Checks design/help/studio-guide.<lang>.json against the rules in design/STUDIO-HELP.md.

    python3 design/help/check_guide.py            # checks every studio-guide.*.json beside this file
    python3 design/help/check_guide.py --words    # also prints the word count per file

Exit code 0 when every file passes, 1 otherwise. Standard library only.
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
DEVICES = ["iphone", "ipad", "mac", "web"]
ALIASES = {"apple": ["iphone", "ipad", "mac"], "touch": ["iphone", "ipad"]}
INSERTS = {"keys", "supportNote"}

# Words a reader on the named devices must never see (whole words, case-sensitive where it matters).
NOT_ON_APPLE = [r"\bWindows\b", r"\bLinux\b", r"\bAndroid\b", r"\bweb Studio\b"]
NOT_ON_WEB = [r"\biPhone\b", r"\biPad\b", r"\bMac\b", r"\bmacOS\b", r"\biOS\b", r"\bApple\b", r"\bAirPlay\b",
              r"\bFiles app\b", r"\bPhotos\b", r"\bApp Store\b", r"\bCommand\b", r"\bWindows\b", r"\bLinux\b",
              r"\bAndroid\b"]
# Never, anywhere: colours the brand does not use, claims the app does not make, prices.
NEVER = [r"\byellow\b", r"\bgold\b", r"\bamber\b", r"native[- ]speaker", r"[$€£]\s?\d", r"\bNDI\b", r"\bOBS\b",
         r"\bZoom\b", r"\bYouTube\b", r"\bTwitch\b", r"\bFacebook\b", r"\bPowerPoint\b", r"\bKeynote\b",
         r"\bProPresenter\b", r"\bMiller Suite\b"]


def forbidden_words():
    path = ROOT / "design" / "forbidden-words.txt"
    return [w.strip().lower() for w in path.read_text().splitlines() if w.strip() and not w.startswith("#")]


def expand(only):
    out = set()
    for tag in only:
        if tag in ALIASES:
            out.update(ALIASES[tag])
        elif tag in DEVICES:
            out.add(tag)
        else:
            raise ValueError(f"unknown tag {tag!r}")
    return out


class Checker:
    def __init__(self, path):
        self.path = path
        self.errors = []
        self.words = 0
        self.forbidden = forbidden_words()

    def fail(self, where, message):
        self.errors.append(f"{self.path.name}: {where}: {message}")

    def scope(self, node, parent, where):
        """The devices a node is shown on: its own `only`, narrowed by its parent's."""
        if not isinstance(node, dict) or "only" not in node:
            return parent
        try:
            own = expand(node["only"])
        except ValueError as e:
            self.fail(where, str(e))
            return parent
        both = own & parent
        if not both:
            self.fail(where, f"`only` {node['only']} is never shown inside its parent")
        return both

    def text(self, value, devices, where):
        if not isinstance(value, str) or not value.strip():
            self.fail(where, "empty or missing text")
            return
        self.words += len(value.split())
        low = value.lower()
        for w in self.forbidden:
            if w in low:
                self.fail(where, f"forbidden word {w!r}")
        for pat in NEVER:
            if re.search(pat, value, re.I if pat.islower() else 0):
                self.fail(where, f"must never appear: {pat}")
        if devices & {"iphone", "ipad", "mac"}:
            for pat in NOT_ON_APPLE:
                if re.search(pat, value):
                    self.fail(where, f"shown on Apple devices but matches {pat}")
        if "web" in devices:
            for pat in NOT_ON_WEB:
                if re.search(pat, value):
                    self.fail(where, f"shown on the web Studio but matches {pat}")
        if '"' in value:
            self.fail(where, "use curly quotes “ ” around control names, never straight ones")
        if value.count("“") != value.count("”"):
            self.fail(where, "unbalanced curly quotes")

    def item(self, node, parent, where):
        """A line of text: a plain string, or {text, only?, paid?}, or {insert}."""
        if isinstance(node, str):
            self.text(node, parent, where)
            return
        if not isinstance(node, dict):
            self.fail(where, "an item is a string or an object")
            return
        devices = self.scope(node, parent, where)
        if "insert" in node:
            if node["insert"] not in INSERTS:
                self.fail(where, f"unknown insert {node['insert']!r}")
            return
        extra = set(node) - {"text", "only", "paid"}
        if extra:
            self.fail(where, f"unknown keys {sorted(extra)}")
        self.text(node.get("text"), devices, where)

    def items(self, nodes, parent, where, need=True):
        if not isinstance(nodes, list) or (need and not nodes):
            self.fail(where, "expected a non-empty list")
            return
        for i, n in enumerate(nodes):
            self.item(n, parent, f"{where}[{i}]")
        # Every device the parent is shown on must be left with at least one line.
        for d in sorted(parent):
            if need and not any(d in self.scope(n, parent, where) for n in nodes if not (isinstance(n, dict) and "insert" in n)):
                if not any(isinstance(n, dict) and "insert" in n for n in nodes):
                    self.fail(where, f"nothing is shown on {d}")

    def run(self):
        g = json.loads(self.path.read_text())
        everyone = set(DEVICES)
        if g.get("schema") != 1:
            self.fail("schema", "expected 1")
        for key, label in g.get("labels", {}).items():
            self.text(label, everyone, f"labels.{key}")
        self.text(g.get("title"), everyone, "title")

        topics = g.get("topics", [])
        ids = [t.get("id") for t in topics] + [g["start"]["id"]]
        if len(set(ids)) != len(ids):
            self.fail("topics", "duplicate ids")
        known = set(ids)

        s = g["start"]
        self.text(s["title"], everyone, "start.title")
        self.text(s["summary"], everyone, "start.summary")
        for i, sec in enumerate(s["sections"]):
            self.text(sec["title"], everyone, f"start.sections[{i}].title")
            for part in ("body", "steps"):
                if part in sec:
                    self.items(sec[part], everyone, f"start.sections[{i}].{part}")
        self.links(s.get("related", []), known, "start.related")

        for t in topics:
            w = f"topic {t.get('id')}"
            if not re.fullmatch(r"[a-z][a-z0-9-]*", t.get("id", "")):
                self.fail(w, "id must be lower-case letters, digits and hyphens")
            devices = self.scope(t, everyone, w)
            self.text(t.get("title"), devices, f"{w}.title")
            self.text(t.get("summary"), devices, f"{w}.summary")
            if not t.get("panels"):
                self.fail(w, "needs at least one panel")
            self.items(t.get("why"), devices, f"{w}.why")
            covered = set()
            for i, task in enumerate(t.get("how", [])):
                tw = f"{w}.how[{i}]"
                td = self.scope(task, devices, tw)
                covered |= td
                self.text(task.get("title"), td, f"{tw}.title")
                self.items(task.get("steps"), td, f"{tw}.steps")
                if "insert" in task and task["insert"] not in INSERTS:
                    self.fail(tw, f"unknown insert {task['insert']!r}")
            if devices - covered:
                self.fail(w, f"no “how” task is shown on {sorted(devices - covered)}")
            self.items(t.get("goodToKnow"), devices, f"{w}.goodToKnow")
            self.items(t.get("tryThis"), devices, f"{w}.tryThis", need=False)
            self.links(t.get("related", []), known, f"{w}.related")

        ex_ids = set()
        for e in g.get("examples", []):
            w = f"example {e.get('id')}"
            ex_ids.add(e.get("id"))
            devices = self.scope(e, everyone, w)
            self.text(e.get("title"), devices, f"{w}.title")
            self.text(e.get("situation"), devices, f"{w}.situation")
            self.items(e.get("setup"), devices, f"{w}.setup")
            self.items(e.get("show"), devices, f"{w}.show")
            self.links(e.get("uses", []), known, f"{w}.uses")
            for i, r in enumerate(e.get("why", [])):
                self.text(r.get("feature"), devices, f"{w}.why[{i}].feature")
                self.text(r.get("text"), devices, f"{w}.why[{i}].text")
                self.links([r.get("topic")], known, f"{w}.why[{i}].topic")
            if len(e.get("why", [])) < 3:
                self.fail(w, "needs at least three reasons")
        if len(ex_ids) < 8:
            self.fail("examples", "at least eight worked examples are required")

        for entry in g.get("glossary", []):
            w = f"glossary {entry.get('term')}"
            self.text(entry.get("term"), everyone, w)
            self.text(entry.get("text"), everyone, w)
            self.links([entry.get("topic")], known, w)

        for q in g.get("troubleshooting", []):
            w = f"troubleshooting {q.get('id')}"
            devices = self.scope(q, everyone, w)
            self.text(q.get("question"), devices, f"{w}.question")
            self.text(q.get("cause"), devices, f"{w}.cause")
            self.items(q.get("fix"), devices, f"{w}.fix")
            self.links([q.get("topic")], known, w)
        return not self.errors

    def links(self, ids, known, where):
        for i in ids:
            if i not in known:
                self.fail(where, f"unknown topic id {i!r}")


def main():
    ok = True
    for path in sorted(HERE.glob("studio-guide.*.json")):
        c = Checker(path)
        try:
            good = c.run()
        except (KeyError, TypeError, json.JSONDecodeError) as e:
            good = False
            c.errors.append(f"{path.name}: malformed: {e!r}")
        for line in c.errors:
            print(line)
        if "--words" in sys.argv:
            print(f"{path.name}: {c.words} words")
        ok = ok and good
    print("ok" if ok else "FAILED")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
