#!/usr/bin/env python3
"""Checks the Studio guide (design/help/studio-guide.<lang>.json) in all nine languages.

    python3 scripts/help_check.py            # every check, every language
    python3 scripts/help_check.py --words    # also prints the word count per file
    python3 scripts/help_check.py --names    # also lists every control name with where it is used
    python3 scripts/help_check.py --all      # prints every problem, not only the first 200

Exit code 0 when everything passes, 1 otherwise. Standard library only. The rules are in design/STUDIO-HELP.md.

What fails:
  * the English file breaks the shape (ids, links, tags, inserts, a device left with nothing to read);
  * a language file is missing, or differs from English in anything but its text: a topic, task, step, example,
    glossary or troubleshooting entry, an id, an `only`, a `paid`, an `insert`;
  * a text is empty, or a long sentence is still word for word the English one;
  * a forbidden word (design/forbidden-words.txt and its translations), another product's name, a colour the brand
    does not use, a price, a claim of native-speaker review, a platform name on the wrong side;
  * a control name, written [[like this]], is not a string of the app's own interface on a device the line is
    shown on, or has no translation there in that language, or a translation carries other control names than
    the English line.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HELP = ROOT / "design" / "help"
LANGS = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]
DEVICES = ["iphone", "ipad", "mac", "web"]
APPLE = {"iphone", "ipad", "mac"}
ALIASES = {"apple": ["iphone", "ipad", "mac"], "touch": ["iphone", "ipad"]}
INSERTS = {"keys", "supportNote"}
MARK = re.compile(r"\[\[(.+?)\]\]")
# Keys that are never text: everything else that is a string gets translated.
STRUCTURE = {"schema", "language", "id", "topic", "related", "uses", "panels", "only", "paid", "insert", "tags"}


def structure(key, value):
    """Whether `key` holds structure here. `labels.paid` and `labels.related` are headings the apps draw: text, although
    a node's own `paid` (true or false) and `related` (a list of links) are structure."""
    return key in STRUCTURE and not (key in ("paid", "related") and isinstance(value, str))


def word(*names):
    """A pattern for names in Latin letters that also works inside Chinese, Japanese and Korean sentences."""
    return [r"(?<![A-Za-z])" + re.escape(n) + r"(?![A-Za-z])" for n in names]


NOT_ON_APPLE = word("Windows", "Linux", "Android")
NOT_ON_WEB = word("iPhone", "iPad", "Mac", "macOS", "iOS", "Apple", "AirPlay", "App Store", "Windows", "Linux", "Android")
NOT_ON_WEB_EN = [r"\bFiles app\b", r"\bPhotos\b", r"\bCommand\b"]
NOT_ON_APPLE_EN = [r"\bweb Studio\b"]
# Never, in any language: other products and sites, prices. (The two subscriptions that include Studio are the app's
# own and are named in the Plans topic, as the app names them.)
NEVER = word("NDI", "OBS", "Zoom", "YouTube", "Twitch", "Facebook", "PowerPoint", "Keynote", "ProPresenter",
             "Kick", "Restream", "Teams", "Skype", "FaceTime", "Final Cut", "Premiere") + [
    r"[$€£¥₩]\s?\d", r"\d\s?(?:[$€£¥₩]|USD|EUR|GBP|JPY|KRW|CNY|BRL|円|원|元|euros?\b|dollars?\b|Euro\b|dólares\b|reais\b)", r"R\$\s?\d",
]
# Per language: the words of design/forbidden-words.txt, the colours the brand does not use, and the claim of
# a native-speaker review. Whole words for languages that write with spaces, plain substrings otherwise.
WORDS = {
    "en": ["yellow", "gold", "golden", "amber", "native speaker", "native-speaker"],
    "de": ["kanzel", "chor", "altarraum", "predigt", "pastor", "pfarrer", "prediger", "heilige schrift", "kirchenlied",
           "gemeinde", "kirche", "gottesdienst", "anbetung", "lobpreis", "bibel", "gelb", "gold", "golden", "goldene",
           "bernstein", "muttersprachler", "muttersprachlich"],
    "es": ["púlpito", "coro", "santuario", "sermón", "pastor", "predicador", "escritura", "escrituras", "himno",
           "congregación", "iglesia", "culto", "adoración", "alabanza", "biblia", "amarillo", "amarilla", "dorado",
           "dorada", "oro", "ámbar", "hablante nativo", "hablantes nativos"],
    "fr": ["chaire", "chœur", "choeur", "chorale", "sanctuaire", "sermon", "pasteur", "prédicateur", "écritures",
           "cantique", "assemblée de fidèles", "église", "culte", "louange", "bible", "jaune", "doré", "dorée", "or",
           "ambre", "locuteur natif", "locuteurs natifs"],
    "it": ["pulpito", "coro", "santuario", "sermone", "predica", "pastore", "predicatore", "scritture", "inno",
           "congregazione", "chiesa", "culto", "adorazione", "lode", "bibbia", "giallo", "gialla", "oro", "dorato",
           "dorata", "ambra", "madrelingua"],
    "pt-BR": ["púlpito", "coro", "coral", "santuário", "sermão", "pastor", "pregador", "escritura", "escrituras", "hino",
              "congregação", "igreja", "culto", "adoração", "louvor", "bíblia", "amarelo", "amarela", "dourado",
              "dourada", "ouro", "âmbar", "falante nativo", "falantes nativos"],
    "ja": ["説教壇", "聖歌隊", "礼拝堂", "説教", "牧師", "聖書", "賛美歌", "讃美歌", "会衆", "教会", "礼拝", "黄色", "金色",
           "琥珀", "ネイティブ"],
    "ko": ["강대상", "성가대", "예배당", "설교", "목사", "성경", "찬송", "회중", "교회", "예배", "노란", "노랑", "금색",
           "호박색", "원어민"],
    "zh-Hans": ["讲坛", "唱诗班", "圣所", "讲道", "牧师", "圣经", "赞美诗", "会众", "教会", "教堂", "礼拜", "敬拜", "黄色",
                "金色", "琥珀", "母语人士", "母语者"],
}
SPACED = {"en", "de", "es", "fr", "it", "pt-BR"}


def forbidden_words():
    path = ROOT / "design" / "forbidden-words.txt"
    return [w.strip().lower() for w in path.read_text(encoding="utf-8").splitlines() if w.strip() and not w.startswith("#")]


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


class Catalogues:
    """The app's own interface strings: what a control name must be, per platform and language."""

    def __init__(self):
        x = json.loads((ROOT / "apple/Localization/Localizable.xcstrings").read_text(encoding="utf-8"))["strings"]
        self.apple = {}
        for key, entry in x.items():
            loc = entry.get("localizations", {})
            row = {"en": loc.get("en", {}).get("stringUnit", {}).get("value", key)}
            for lang in LANGS[1:]:
                value = loc.get(lang, {}).get("stringUnit", {}).get("value")
                if value:
                    row[lang] = value
            self.apple[key] = row
        web = ROOT / "crates/snapeye-app/ui/studio/i18n"
        self.web = {lang: json.loads((web / f"{lang}.json").read_text(encoding="utf-8")) for lang in LANGS}

    def name(self, key, lang, side):
        """The control's name on `side` ("apple" or "web") in `lang`, or None when the app has no such string."""
        if side == "apple":
            return self.apple.get(key, {}).get(lang)
        return self.web[lang].get(key)


def texts(node, devices, path, out, errors):
    """Every translatable string under `node` as (path, text, devices it is shown on)."""
    if isinstance(node, str):
        out.append((path, node, devices))
    elif isinstance(node, list):
        for i, child in enumerate(node):
            texts(child, devices, f"{path}[{i}]", out, errors)
    elif isinstance(node, dict):
        if "only" in node:
            try:
                own = expand(node["only"])
            except ValueError as e:
                errors.append(f"{path}: {e}")
                own = devices
            if not own & devices:
                errors.append(f"{path}: `only` {node['only']} is never shown inside its parent")
            devices = own & devices
        for key, child in node.items():
            if not structure(key, child):
                texts(child, devices, f"{path}.{key}" if path else key, out, errors)


def skeleton(node):
    """The guide with every text blanked: two languages must have the same one."""
    if isinstance(node, str):
        return ""
    if isinstance(node, list):
        return [skeleton(n) for n in node]
    if isinstance(node, dict):
        return {k: (v if structure(k, v) and k != "language" else skeleton(v)) for k, v in node.items() if k != "language"}
    return node


def first_difference(a, b, path=""):
    if type(a) is not type(b):
        return f"{path or 'the file'}: a {type(b).__name__} where English has a {type(a).__name__}"
    if isinstance(a, dict):
        for k in a:
            if k not in b:
                return f"{path}.{k}: missing"
        for k in b:
            if k not in a:
                return f"{path}.{k}: English has no such field"
        for k in a:
            d = first_difference(a[k], b[k], f"{path}.{k}" if path else k)
            if d:
                return d
    elif isinstance(a, list):
        if len(a) != len(b):
            return f"{path}: {len(b)} entries where English has {len(a)}"
        for i, (x, y) in enumerate(zip(a, b)):
            d = first_difference(x, y, f"{path}[{i}]")
            if d:
                return d
    elif a != b:
        return f"{path}: {b!r} where English has {a!r}"
    return None


class Shape:
    """The rules of the content file itself, checked on English (the others must have the same skeleton)."""

    def __init__(self, g, errors):
        self.g, self.errors = g, errors

    def fail(self, where, message):
        self.errors.append(f"{where}: {message}")

    def scope(self, node, parent):
        if isinstance(node, dict) and "only" in node:
            try:
                return expand(node["only"]) & parent
            except ValueError:
                return parent
        return parent

    def items(self, nodes, parent, where, need=True):
        if not isinstance(nodes, list) or (need and not nodes):
            self.fail(where, "expected a non-empty list")
            return
        for i, n in enumerate(nodes):
            if isinstance(n, str):
                continue
            if not isinstance(n, dict):
                self.fail(f"{where}[{i}]", "an item is a string or an object")
            elif "insert" in n:
                if n["insert"] not in INSERTS:
                    self.fail(f"{where}[{i}]", f"unknown insert {n['insert']!r}")
            elif set(n) - {"text", "only", "paid"} or "text" not in n:
                self.fail(f"{where}[{i}]", f"an item has text and may have only and paid, not {sorted(n)}")
        if need and not any(isinstance(n, dict) and "insert" in n for n in nodes):
            for d in sorted(parent):
                if not any(d in self.scope(n, parent) for n in nodes):
                    self.fail(where, f"nothing is shown on {d}")

    def links(self, ids, known, where):
        for i in ids:
            if i not in known:
                self.fail(where, f"unknown topic id {i!r}")

    def run(self):
        g, everyone = self.g, set(DEVICES)
        if g.get("schema") != 1:
            self.fail("schema", "expected 1")
        topics = g.get("topics", [])
        ids = [t.get("id") for t in topics] + [g["start"]["id"]]
        if len(set(ids)) != len(ids):
            self.fail("topics", "duplicate ids")
        known = set(ids)
        for i, sec in enumerate(g["start"]["sections"]):
            for part in ("body", "steps"):
                if part in sec:
                    self.items(sec[part], everyone, f"start.sections[{i}].{part}")
        self.links(g["start"].get("related", []), known, "start.related")
        for t in topics:
            w = f"topic {t.get('id')}"
            if not re.fullmatch(r"[a-z][a-z0-9-]*", t.get("id", "")):
                self.fail(w, "id must be lower-case letters, digits and hyphens")
            devices = self.scope(t, everyone)
            if not t.get("panels"):
                self.fail(w, "needs at least one panel")
            self.items(t.get("why"), devices, f"{w}.why")
            covered = set()
            for i, task in enumerate(t.get("how", [])):
                td = self.scope(task, devices)
                covered |= td
                self.items(task.get("steps"), td, f"{w}.how[{i}].steps")
                if "insert" in task and task["insert"] not in INSERTS:
                    self.fail(f"{w}.how[{i}]", f"unknown insert {task['insert']!r}")
            if devices - covered:
                self.fail(w, f"no how-to task is shown on {sorted(devices - covered)}")
            self.items(t.get("goodToKnow"), devices, f"{w}.goodToKnow")
            self.items(t.get("tryThis"), devices, f"{w}.tryThis", need=False)
            self.links(t.get("related", []), known, f"{w}.related")
        examples = g.get("examples", [])
        for e in examples:
            w = f"example {e.get('id')}"
            devices = self.scope(e, everyone)
            self.items(e.get("setup"), devices, f"{w}.setup")
            self.items(e.get("show"), devices, f"{w}.show")
            self.links(e.get("uses", []), known, f"{w}.uses")
            for i, r in enumerate(e.get("why", [])):
                self.links([r.get("topic")], known, f"{w}.why[{i}]")
            for d in sorted(devices):
                if sum(1 for r in e.get("why", []) if d in self.scope(r, devices)) < 3:
                    self.fail(w, f"needs at least three reasons on {d}")
        if len(examples) < 8:
            self.fail("examples", "at least eight worked examples are required")
        for d in DEVICES:
            if sum(1 for e in examples if d in self.scope(e, everyone)) < 8:
                self.fail("examples", f"fewer than eight worked examples are shown on {d}")
        for entry in g.get("glossary", []):
            self.links([entry.get("topic")], known, f"glossary {entry.get('term')}")
        for q in g.get("troubleshooting", []):
            self.items(q.get("fix"), self.scope(q, everyone), f"troubleshooting {q.get('id')}.fix")
            self.links([q.get("topic")], known, f"troubleshooting {q.get('id')}")


def check_text(lang, path, value, devices, church, errors):
    plain = MARK.sub(" ", value)     # control names are the app's own strings: they are checked as names, not as prose
    low = plain.lower()
    hits = []
    for w in church:
        if w in low:
            hits.append(f"forbidden word {w!r}")
    for w in WORDS.get(lang, []) + (WORDS["en"] if lang != "en" else []):
        if (re.search(r"(?<!\w)" + re.escape(w) + r"(?!\w)", low) if lang in SPACED else w in low):
            hits.append(f"forbidden word {w!r}")
    for pat in NEVER:
        if re.search(pat, plain):
            hits.append(f"must never appear: {pat}")
    on_apple, on_web = bool(devices & APPLE), "web" in devices
    for pat in (NOT_ON_APPLE + (NOT_ON_APPLE_EN if lang == "en" else [])) if on_apple else []:
        if re.search(pat, plain):
            hits.append(f"shown on Apple devices but matches {pat}")
    for pat in (NOT_ON_WEB + (NOT_ON_WEB_EN if lang == "en" else [])) if on_web else []:
        if re.search(pat, plain):
            hits.append(f"shown on the web Studio but matches {pat}")
    if '"' in value:
        hits.append("a straight double quote")
    if lang == "en" and ("“" in value or "”" in value):
        hits.append("curly quotes: a control name is written [[like this]], and nothing else is quoted")
    if value.count("[[") != value.count("]]") or len(MARK.findall(value)) != value.count("[["):
        hits.append("unbalanced [[ ]]")
    errors.extend(f"{lang}: {path}: {h}" for h in hits)


def main():
    errors, cat, church = [], Catalogues(), forbidden_words()
    en_path = HELP / "studio-guide.en.json"
    en = json.loads(en_path.read_text(encoding="utf-8"))
    Shape(en, errors).run()
    en_texts = []
    texts({k: v for k, v in en.items()}, set(DEVICES), "", en_texts, errors)
    names = {}
    for path, value, devices in en_texts:
        if not value.strip():
            errors.append(f"en: {path}: empty text")
        check_text("en", path, value, devices, church, errors)
        for key in MARK.findall(value):
            names.setdefault(key, []).append(path)
            for side in (["apple"] if devices & APPLE else []) + (["web"] if "web" in devices else []):
                for lang in LANGS:
                    if not cat.name(key, lang, side):
                        errors.append(f"{lang}: {path}: [[{key}]] is not a string of the {side} interface"
                                      + ("" if lang == "en" else " in this language"))
    if "--words" in sys.argv:
        print(f"en: {sum(len(MARK.sub(' x ', v).split()) for _, v, _ in en_texts)} words, {len(en_texts)} texts, {len(names)} control names")
    base = skeleton(en)
    for lang in LANGS[1:]:
        path = HELP / f"studio-guide.{lang}.json"
        if not path.exists():
            errors.append(f"{lang}: {path.name} is missing")
            continue
        try:
            g = json.loads(path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as e:
            errors.append(f"{lang}: not JSON: {e}")
            continue
        if g.get("language") != lang:
            errors.append(f"{lang}: `language` is {g.get('language')!r}")
        diff = first_difference(base, skeleton(g))
        if diff:
            errors.append(f"{lang}: differs from English at {diff}")
            continue
        own = []
        texts(g, set(DEVICES), "", own, [])
        same = 0
        for (p, source, devices), (_, value, _) in zip(en_texts, own):
            if not value.strip():
                errors.append(f"{lang}: {p}: empty text")
                continue
            check_text(lang, p, value, devices, church, errors)
            if sorted(MARK.findall(value)) != sorted(MARK.findall(source)):
                errors.append(f"{lang}: {p}: control names {sorted(MARK.findall(value))} where English has {sorted(MARK.findall(source))}")
            if value == source and len(MARK.sub("", source).split()) >= 5:
                errors.append(f"{lang}: {p}: left in English")
                same += 1
        if "--words" in sys.argv:
            print(f"{lang}: {sum(len(v) for _, v, _ in own)} characters, {same} texts left in English")
    if "--names" in sys.argv:
        for key in sorted(names):
            print(f"[[{key}]]  ×{len(names[key])}  {names[key][0]}")
    limit = len(errors) if "--all" in sys.argv else 200
    for line in errors[:limit]:
        print(line)
    if len(errors) > limit:
        print(f"… and {len(errors) - limit} more (--all prints every one)")
    print("ok" if not errors else f"FAILED: {len(errors)} problems")
    return 0 if not errors else 1


if __name__ == "__main__":
    sys.exit(main())
