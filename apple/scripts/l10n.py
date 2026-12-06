#!/usr/bin/env python3
"""Localisation tooling for the Apple apps (SnapEyeKit, iOS, macOS).

One shared catalog, apple/Localization/Localizable.xcstrings, is shipped by both apps (SnapEyeKit's SwiftUI
literals resolve against the main bundle, so the kit's strings live there too). Permission strings are in
apple/{iOS,macOS}/.../InfoPlist.xcstrings.

  l10n.py check     exit 1 when a key lacks one of the nine languages or is empty, when a catalog differs
                    from what the fragments make (a hand-edited catalog), or when the source has a string
                    the catalog lacks
  l10n.py report    list untranslated keys, keys the source no longer uses (stale) and source strings
                    missing from the catalog (new)
  l10n.py merge     fold Localization/fragments/*.json ({"English key": {"de": "...", ..., "manual": true}}) into the catalog
  l10n.py sync      add missing keys (English only, state "new") and mark stale ones
The fragments are the only source: never edit a catalog by hand. `merge` never removes a key.
Every key needs all nine: en de es fr it ja ko pt-BR zh-Hans.
"""
import json, os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
APPLE = os.path.dirname(HERE)
LANGS = ["en", "de", "es", "fr", "it", "ja", "ko", "pt-BR", "zh-Hans"]
CATALOG = os.path.join(APPLE, "Localization", "Localizable.xcstrings")
INFOPLIST = [os.path.join(APPLE, "iOS/Resources/InfoPlist.xcstrings"),
             os.path.join(APPLE, "macOS/App/Resources/InfoPlist.xcstrings")]
SOURCE_DIRS = ["SnapEyeKit/Sources", "iOS/App", "iOS/Broadcast", "macOS/App", "macOS/Sources"]

# Calls whose first string-literal argument is user-visible text.
CALLS = r"(?:Text|Button|Label|Toggle|Picker|Section|TextField|SecureField|Menu|Link|DisclosureGroup|" \
        r"ProgressView|Stepper|Slider|LabeledContent|GroupBox|Gauge|ContentUnavailableView|Tab|" \
        r"navigationTitle|navigationSubtitle|help|accessibilityLabel|accessibilityHint|accessibilityValue|" \
        r"confirmationDialog|alert|Window|WindowGroup|CommandMenu|Commands|ShareLink|PhotosPicker|" \
        r"String\(localized:|tr|trf|LocalizedStringKey|LocalizedStringResource|fileExporter|badge|prompt)"
LIT = r'"((?:[^"\\\n]|\\.|\\\((?:[^()]|\([^()]*\))*\))*)"'
CALL_RE = re.compile(r"\b" + CALLS + r"\s*(?:\(\s*)?" + LIT)
# Extra keyword arguments that carry text: title:, prompt:, message:, subtitle:, placeholder:
KW_RE = re.compile(r"\b(?:title|message|subtitle|prompt|placeholder|hint|detail|caption)\s*:\s*" + LIT)
CALLNAME = re.compile(r"\b" + CALLS + r"\s*\(")
TERN_RE = re.compile(r"\?\s*" + LIT + r"\s*:\s*" + LIT)
NOT_TEXT = re.compile(r"^(?:[a-z]+(?:\.[a-z0-9]+)+|[A-Za-z0-9_.\-/]+\.[a-z]{2,4}|[a-z][A-Za-z0-9]*|[^A-Za-z]*)$")


def interp(s):
    """Swift interpolation \\(expr) -> the catalog's format specifier."""
    def spec(m):
        e = m.group(1)
        return "%lld" if re.search(r"count|index|\bn\b|number|total|kbps|dropped|Int\(|\.rounded|seconds|%|slide|page|idx", e, re.I) else "%@"
    out, i = "", 0
    while i < len(s):
        if s.startswith("\\(", i):
            depth, j = 1, i + 2
            while j < len(s) and depth:
                depth += (s[j] == "(") - (s[j] == ")"); j += 1
            out += spec(re.match(r"\\\((.*)\)\Z", s[i:j], re.S) or re.match(r"(.*)", "x")); i = j
        else:
            out += s[i]; i += 1
    return out.replace("\\\"", '"').replace("\\n", "\n").replace("\\u{2026}", "…")


# Strings the scan sees that are not UI text: declarations, developer-only test-clip diagnostics.
IGNORE = {"SnapEye Studio", "SnapEye ",  # the product's name, drawn into store art
          ", layers = ", "The test clip's sound stopped at block %@: %@", "The test clip's pictures stopped at picture %@: %@"}


def source_keys():
    keys = {}
    for d in SOURCE_DIRS:
        for root, _, files in os.walk(os.path.join(APPLE, d)):
            for f in files:
                if not f.endswith(".swift"): continue
                p = os.path.join(root, f)
                txt = open(p, encoding="utf-8").read()
                for rx in (CALL_RE, KW_RE, TERN_RE):
                    for m in rx.finditer(txt):
                      if rx is TERN_RE and not CALLNAME.search(txt[max(0, txt.rfind("\n", 0, m.start())):m.start()]): continue
                      for g in (m.groups() if rx is TERN_RE else m.groups()[:1]):
                        k = interp(g)
                        if not k.strip() or NOT_TEXT.match(k) and " " not in k and not k[:1].isupper(): continue
                        if k == "%@" or k in IGNORE: continue
                        keys.setdefault(k, os.path.relpath(p, APPLE))
    return keys


def load(p):
    return json.load(open(p, encoding="utf-8")) if os.path.exists(p) else {"sourceLanguage": "en", "strings": {}, "version": "1.0"}


def missing(cat):
    bad = []
    for k, v in cat["strings"].items():
        loc = v.get("localizations", {})
        for l in LANGS:
            u = loc.get(l, {}).get("stringUnit", {}).get("value")
            if l == "en" and u is None and not loc: u = k  # key is its own English text
            if not u or not u.strip(): bad.append((k, l)); continue
            # placeholders must match the key's
            if l != "en" and sorted(re.sub(r"\d\$", "", x) for x in re.findall(r"%(?:\d\$)?(?:lld|@|lf|d)", u)) != sorted(re.findall(r"%(?:lld|@|lf|d)", k)):
                bad.append((k, l + " (placeholders differ)"))
    return bad


def fragment_entries():
    """{catalog path: {key: (values by language, manual)}} as the fragments say it."""
    import glob
    out = {p: {} for p in [CATALOG] + INFOPLIST}
    plist = {"infoplist-ios.json": INFOPLIST[0], "infoplist-mac.json": INFOPLIST[1]}
    for fp in sorted(glob.glob(os.path.join(APPLE, "Localization/fragments/*.json"))):
        target = plist.get(os.path.basename(fp), CATALOG)
        for k, v in json.load(open(fp, encoding="utf-8")).items():
            values = {l: v[l] for l in LANGS if l in v}
            if target == CATALOG: values["en"] = k
            out[target][k] = (values, bool(v.get("manual")))
    return out


def drift():
    bad = []
    for path, want in fragment_entries().items():
        name = os.path.basename(path)
        have = {k: ({l: u.get("stringUnit", {}).get("value") for l, u in v.get("localizations", {}).items()},
                    v.get("extractionState") == "manual") for k, v in load(path)["strings"].items()}
        for k in sorted(have.keys() | want.keys()):
            if k not in want: bad.append(f"{name}: {k!r} is in no fragment (add it to one)")
            elif k not in have: bad.append(f"{name}: {k!r} is in a fragment but not the catalog (run l10n.py merge)")
            elif have[k] != want[k]: bad.append(f"{name}: {k!r} differs from its fragment")
    return bad


def main():
    cmd = sys.argv[1] if len(sys.argv) > 1 else "report"
    cats = [CATALOG] + INFOPLIST
    if cmd == "check":
        rc = 0
        for p in cats:
            if not os.path.exists(p): print("MISSING", p); rc = 1; continue
            for k, l in missing(load(p)): print(f"{os.path.basename(p)}: {k!r} lacks {l}"); rc = 1
        for line in drift(): print(line); rc = 1
        have = load(CATALOG)["strings"]
        for k, where in source_keys().items():
            if k not in have: print(f"new string with no translations: {k!r} ({where})"); rc = 1
        sys.exit(rc)
    cat = load(CATALOG); src = source_keys()
    new = [k for k in src if k not in cat["strings"]]
    stale = [k for k, v in cat["strings"].items() if k not in src and v.get("extractionState") != "manual"]
    if cmd == "report":
        for k, l in missing(cat): print("untranslated:", repr(k), l)
        for k in new: print("new (not in catalog):", repr(k), src[k])
        for k in stale: print("stale (not in source):", repr(k))
        print(f"{len(cat['strings'])} keys, {len(new)} new, {len(stale)} stale, {len(missing(cat))} gaps")
    elif cmd == "merge":
        import glob
        for name, target in (("infoplist-ios", INFOPLIST[0]), ("infoplist-mac", INFOPLIST[1])):
            fp = os.path.join(APPLE, f"Localization/fragments/{name}.json")
            if not os.path.exists(fp): continue
            ic = load(target)  # {"PLIST_KEY": {"en": "...", "de": "...", ...}}
            for k, tr_ in json.load(open(fp, encoding="utf-8")).items():
                ic["strings"][k] = {"localizations": {l: {"stringUnit": {"state": "translated", "value": tr_[l]}} for l in LANGS if l in tr_}}
            json.dump(ic, open(target, "w", encoding="utf-8"), ensure_ascii=False, indent=2, sort_keys=True)
        for fp in sorted([f for f in glob.glob(os.path.join(APPLE, "Localization/fragments/*.json")) if not os.path.basename(f).startswith("infoplist-")]):
            for k, tr_ in json.load(open(fp, encoding="utf-8")).items():
                loc = {"en": {"stringUnit": {"state": "translated", "value": k}}}
                for l in LANGS[1:]:
                    if l in tr_: loc[l] = {"stringUnit": {"state": "translated", "value": tr_[l]}}
                ent = {"localizations": loc}
                if tr_.get("manual"): ent["extractionState"] = "manual"
                cat["strings"][k] = ent
        os.makedirs(os.path.dirname(CATALOG), exist_ok=True)
        json.dump(cat, open(CATALOG, "w", encoding="utf-8"), ensure_ascii=False, indent=2, sort_keys=True)
        print(f"{len(cat['strings'])} keys; gaps: {len(missing(cat))}")
    elif cmd == "sync":
        for k in new: cat["strings"][k] = {"extractionState": "extracted_with_value", "localizations": {"en": {"stringUnit": {"state": "new", "value": k}}}}
        for k in stale: cat["strings"][k]["extractionState"] = "stale"
        os.makedirs(os.path.dirname(CATALOG), exist_ok=True)
        json.dump(cat, open(CATALOG, "w", encoding="utf-8"), ensure_ascii=False, indent=2, sort_keys=True)
        print(f"added {len(new)}, marked {len(stale)} stale")


if __name__ == "__main__":
    main()
