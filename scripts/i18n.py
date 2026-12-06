#!/usr/bin/env python3
"""String tables of the desktop app, the Studio page and the browser client.

Tables: crates/snapeye-app/ui/studio/i18n/<lang>.json, one per language of en de es fr it ja ko pt-BR zh-Hans,
keyed by the English text; {1} {2} ... are placeholders that match any text and may be reordered.
Source of the translations: crates/snapeye-app/ui/studio/i18n/fragments/*.json,
    {"English text": {"de": "...", "es": "...", "fr": "...", "it": "...", "ja": "...", "ko": "...", "pt-BR": "...", "zh-Hans": "..."}}

  i18n.py merge     rebuild the nine tables from the fragments (en.json maps every key to itself); refuses to
                    remove a key unless --drop is passed
  i18n.py check     exit 1 when a fragment lacks a language, is empty or changes a placeholder, or when a
                    committed table differs from a fresh merge (a hand-edited table)
  i18n.py report    keys per fragment, duplicates that disagree
  (add --dir docs/app/i18n for the browser client's own tables; its i18n.js is a copy of the Studio one, `i18n.py sync-js` refreshes it)
The fragments are the only source: never edit a table by hand.
Every new string needs all nine languages (the web test `npm run i18n` also renders every panel and fails on
English text without an entry).
"""
import glob, json, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIR = os.path.join(ROOT, "crates/snapeye-app/ui/studio/i18n")
if "--dir" in sys.argv:  # another table set, e.g. docs/app/i18n (the browser client has its own)
    DIR = os.path.abspath(sys.argv[sys.argv.index("--dir") + 1])
LANGS = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]


def fragments():
    out = {}
    for fp in sorted(glob.glob(os.path.join(DIR, "fragments", "*.json"))):
        for k, v in json.load(open(fp, encoding="utf-8")).items():
            out.setdefault(k, []).append((os.path.basename(fp), v))
    return out


ph = lambda s: sorted(re.findall(r"\{\d+\}", s))


def problems(frags):
    bad = []
    for k, entries in frags.items():
        for name, v in entries:
            for l in LANGS[1:]:
                t = v.get(l)
                if not isinstance(t, str) or not t.strip(): bad.append(f"{name}: {k!r} lacks {l}")
                elif ph(t) != ph(k): bad.append(f"{name}: {k!r} changes placeholders in {l}")
    return bad


def build(frags):
    """The nine tables as the fragments say they are, as file text."""
    tables = {l: {} for l in LANGS}
    for k, entries in sorted(frags.items()):
        v = entries[-1][1]  # last fragment (alphabetical) wins a duplicate
        tables["en"][k] = k
        for l in LANGS[1:]:
            if isinstance(v.get(l), str): tables[l][k] = v[l]
    return {l: json.dumps(t, ensure_ascii=False, indent=1, sort_keys=True) + "\n" for l, t in tables.items()}


def stale(frags):
    bad = []
    for l, want in build(frags).items():
        path = os.path.join(DIR, f"{l}.json")
        have = open(path, encoding="utf-8").read() if os.path.exists(path) else ""
        if have == want: continue
        a, b = json.loads(have or "{}"), json.loads(want)
        names = [k for k in sorted(a.keys() | b.keys()) if a.get(k) != b.get(k)]
        bad.append(f"{l}.json is not what the fragments make ({len(names)} entries differ: {', '.join(map(repr, names[:5]))}); "
                   "put the change in fragments/ and run i18n.py merge")
    if os.path.abspath(DIR) == os.path.join(ROOT, "docs/app/i18n"):
        src = os.path.join(ROOT, "crates/snapeye-app/ui/studio/i18n/i18n.js")
        if open(src, "rb").read() != open(os.path.join(DIR, "i18n.js"), "rb").read():
            bad.append("docs/app/i18n/i18n.js differs from the Studio one: run i18n.py sync-js")
    return bad


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "report"
    if cmd == "sync-js":
        import shutil
        dst = os.path.join(ROOT, "docs/app/i18n"); os.makedirs(dst, exist_ok=True)
        shutil.copyfile(os.path.join(ROOT, "crates/snapeye-app/ui/studio/i18n/i18n.js"), os.path.join(dst, "i18n.js")); return
    frags = fragments()
    if cmd == "merge":
        # an entry added straight to the tables has no fragment: rebuilding would silently lose it
        try: have = json.load(open(os.path.join(DIR, "en.json"), encoding="utf-8"))
        except FileNotFoundError: have = {}
        lost = sorted(k for k in have if k not in frags)
        if lost and "--drop" not in sys.argv:
            print("only in the tables (add them to a fragment, or pass --drop):", *map(repr, lost), sep="\n  ")
            sys.exit(1)
        for l, text in build(frags).items():
            with open(os.path.join(DIR, f"{l}.json"), "w", encoding="utf-8") as f: f.write(text)
        print(f"{len(frags)} strings, {len(problems(frags))} problems")
    elif cmd == "check":
        bad = problems(frags) + stale(frags)
        for b in bad: print(b)
        sys.exit(1 if bad else 0)
    else:
        for fp in sorted(glob.glob(os.path.join(DIR, "fragments", "*.json"))):
            print(os.path.basename(fp), len(json.load(open(fp, encoding="utf-8"))))
        for k, entries in frags.items():
            if len(entries) > 1 and len({json.dumps(v, sort_keys=True) for _, v in entries}) > 1: print("differs:", repr(k), [n for n, _ in entries])
        print(len(frags), "strings;", len(problems(frags)), "problems")


if __name__ == "__main__":
    main()
