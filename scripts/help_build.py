#!/usr/bin/env python3
"""Builds the Studio guide the apps ship from its one source, design/help/studio-guide.<lang>.json.

    python3 scripts/help_build.py            # write both sets of bundles
    python3 scripts/help_build.py --check    # exit 1 if a bundle is missing or is not what the source gives
    python3 scripts/help_build.py --out DIR  # write to DIR/apple and DIR/web instead (for a look, or a test)
    python3 scripts/help_build.py --side apple   # only that side (apple or web); goes with any of the above

Two sets, nine languages each, nothing fetched at run time:

    apple/SnapEyeKit/Sources/SnapEyeKit/Resources/StudioGuide/<lang>.json   iPhone, iPad and Mac
    crates/snapeye-app/ui/studio/help/<lang>.json                           the web Studio

What a bundle is, compared with its source:
  * only what that side shows: a topic, task, step, example or entry tagged for the other side is left out, and a
    link to a topic that is left out goes with it;
  * `only` is spelled out. Apple bundles keep it as a list of iphone / ipad / mac where a line is not for all
    three, so the app picks by the device it runs on. Web bundles have no `only` at all;
  * every control name, written [[English name]] in the source, is replaced by that side's own translation of
    that string, still inside [[ ]] so the page can draw it as a control name. A Korean particle that follows
    a name is fitted to the name that was put in;
  * `tags` is dropped (the bundle no longer needs it) and `generated` says where the file came from.

Run scripts/help_check.py first: this script refuses to build from a guide that does not pass it.
Standard library only. The rules are in design/STUDIO-HELP.md.
"""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import help_check as hc  # noqa: E402

ROOT = hc.ROOT
OUT = {
    "apple": ROOT / "apple/SnapEyeKit/Sources/SnapEyeKit/Resources/StudioGuide",
    "web": ROOT / "crates/snapeye-app/ui/studio/help",
}
SIDE = {"apple": ["iphone", "ipad", "mac"], "web": ["web"]}
LINK_LISTS = {"related", "uses"}
# Korean particles that change with the last sound of the word before them: (after a consonant, after a vowel).
PARTICLES = {"을": ("을", "를"), "를": ("을", "를"), "이": ("이", "가"), "가": ("이", "가"), "은": ("은", "는"),
             "는": ("은", "는"), "과": ("과", "와"), "와": ("과", "와"), "으로": ("으로", "로"), "로": ("으로", "로")}
PARTICLE_AFTER = hc.re.compile(r"(으로|을|를|이|가|은|는|과|와|로)(?=[\s,.]|$)")


def particle(name, rest):
    """`rest` (the text after a control name) with its leading Korean particle fitted to `name`."""
    m = PARTICLE_AFTER.match(rest)
    last = name.rstrip(" .…:)")[-1:]
    if not m or not ("가" <= last <= "힣"):
        return rest      # a name that ends in Latin letters or a digit: the translator's choice stands
    final = (ord(last) - 0xAC00) % 28
    after_consonant, after_vowel = PARTICLES[m.group(1)]
    if m.group(1) in ("으로", "로"):
        fitted = after_vowel if final in (0, 8) else after_consonant      # ㄹ takes 로
    else:
        fitted = after_vowel if final == 0 else after_consonant
    return fitted + rest[m.end():]


class Builder:
    def __init__(self, cat, lang, side):
        self.cat, self.lang, self.side, self.devices = cat, lang, side, set(SIDE[side])
        self.problems = []

    def text(self, value, where):
        parts = hc.MARK.split(value)         # text, name, text, name, ... text
        out = [parts[0]]
        for i in range(1, len(parts), 2):
            name = self.cat.name(parts[i], self.lang, self.side)
            if not name:
                self.problems.append(f"{self.lang} {self.side}: {where}: no string for [[{parts[i]}]]")
                name = parts[i]
            out.append(f"[[{name}]]")
            out.append(particle(name, parts[i + 1]) if self.lang == "ko" else parts[i + 1])
        return "".join(out)

    def shown(self, node):
        if isinstance(node, dict) and "only" in node:
            return bool(hc.expand(node["only"]) & self.devices)
        return True

    def build(self, node, where=""):
        if isinstance(node, str):
            return self.text(node, where)
        if isinstance(node, list):
            return [self.build(n, f"{where}[{i}]") for i, n in enumerate(node) if self.shown(n)]
        if isinstance(node, dict):
            out = {}
            for key, value in node.items():
                if key == "tags":
                    continue
                if key == "only":
                    own = sorted(hc.expand(value) & self.devices, key=SIDE[self.side].index)
                    if self.side == "apple" and len(own) < len(self.devices):
                        out["only"] = own
                elif hc.structure(key, value):
                    out[key] = value
                else:
                    out[key] = self.build(value, f"{where}.{key}" if where else key)
            if set(out) == {"text"}:
                return out["text"]       # an item that needed its object only for `only`
            return out
        return node


def links(node, known):
    """Drops every link to a topic this side does not have."""
    if isinstance(node, list):
        for n in node:
            links(n, known)
    elif isinstance(node, dict):
        for key in list(node):
            if key in LINK_LISTS and isinstance(node[key], list):      # `labels.related` is a heading, not a list of links
                node[key] = [i for i in node[key] if i in known]
            elif key == "topic" and node[key] not in known:
                del node[key]
            else:
                links(node[key], known)


def bundle(cat, lang, side, problems):
    source = json.loads((hc.HELP / f"studio-guide.{lang}.json").read_text(encoding="utf-8"))
    b = Builder(cat, lang, side)
    out = b.build(source)
    problems.extend(b.problems)
    links(out, {t["id"] for t in out["topics"]} | {out["start"]["id"]})
    head = {"schema": out.pop("schema"), "language": out.pop("language"), "side": side,
            "generated": f"by scripts/help_build.py from design/help/studio-guide.{lang}.json: edit that file, not this one"}
    return json.dumps({**head, **out}, ensure_ascii=False, indent=1) + "\n"


def main():
    argv = sys.argv[1:]
    out = dict(OUT)
    if "--out" in argv:
        base = Path(argv[argv.index("--out") + 1])
        out = {side: base / side for side in OUT}
    if hc.main() != 0:
        print("help_build: the guide does not pass scripts/help_check.py; nothing was built")
        return 1
    cat, problems, stale = hc.Catalogues(), [], []
    if "--side" in argv:                 # one side only: each app's own CI job checks the bundles that app ships
        only = argv[argv.index("--side") + 1]
        if only not in out:
            print(f"help_build: --side is apple or web, not {only}")
            return 1
        out = {only: out[only]}
    for side, folder in out.items():
        for lang in hc.LANGS:
            data = bundle(cat, lang, side, problems)
            path = folder / f"{lang}.json"
            if "--check" in argv:
                if not path.exists() or path.read_text(encoding="utf-8") != data:
                    stale.append(str(path.relative_to(ROOT) if path.is_relative_to(ROOT) else path))
            else:
                folder.mkdir(parents=True, exist_ok=True)
                path.write_text(data, encoding="utf-8")
    for line in problems:
        print(line)
    if stale:
        print("help_build: out of date, run python3 scripts/help_build.py:")
        for s in stale:
            print("  " + s)
    return 1 if problems or stale else 0


if __name__ == "__main__":
    sys.exit(main())
