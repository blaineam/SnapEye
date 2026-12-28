#!/usr/bin/env python3
"""The Google Play edition names no paid version: checks the built bundle and the Play listing text for paid words.

  play_edition.py listing [DIR]             the nine-language listing (default design/store-notes/play) and play-whats-new.txt
  play_edition.py bundle FILE.aab           every file inside a built Play bundle
  play_edition.py bundle --direct FILE.apk  the opposite, to prove the scan can see: the direct edition MUST contain them

Exit 0: clean. Exit 1: a paid word (or, with --direct, none) was found. The paid strings come from the direct edition's own
resources (android/app/src/direct/res), so a string added there is looked for here without touching this file.
"""
import argparse
import re
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LISTING = ROOT / "design/store-notes/play"
DIRECT_RES = ROOT / "android/app/src/direct/res"
MAIN_RES = ROOT / "android/app/src/main/res"
# A string only the Play edition has: a file without it is not the Play bundle, and its scan would prove nothing.
PLAY_MARK = b"remote_not_started"

# Whole words or phrases, any language, that no build and no listing may carry.
EVERYWHERE = ["Studio plan", "paywall", "licence", "subscription", "Free preview", "free trial", "trial", "in-app purchase",
              "Miller Suite", "Miller Ultimate", "licensed.wemiller.com", "wemiller.com/support", "SNP1."]
# The listing is prose, so single words count there too; each is matched at the start of a word (or anywhere in Chinese,
# Japanese and Korean, which do not put spaces between words).
LISTING_WORDS = {
    "en-US": ["plan", "plans", "paid", "pay", "paying", "buy", "bought", "price", "purchase", "sell", "sells", "license", "subscribe", "unlock", "upgrade"],
    "de-DE": ["tarif", "abo", "abonn", "bezahl", "kostenpflichtig", "kauf", "gekauft", "verkauf", "preis", "lizenz", "testzeit", "gratis-vorschau"],
    "es-ES": ["plan", "de pago", "suscri", "compra", "precio", "licencia", "vende", "vista previa gratuita", "prueba gratuita"],
    "fr-FR": ["forfait", "formule", "payant", "abonnement", "achet", "achat", "prix", "vend ", "aperçu gratuit", "essai gratuit"],
    "it": ["piano", "piani", "a pagamento", "abbonament", "acquist", "prezzo", "licenza", "vende", "anteprima gratuita", "prova gratuita"],
    "ja": ["プラン", "有料", "購入", "サブスク", "定期購読", "価格", "ライセンス", "販売", "トライアル", "無料プレビュー"],
    "ko": ["플랜", "요금제", "유료", "구입", "구매", "구독", "가격", "라이선스", "판매", "무료 체험", "무료 미리 보기"],
    "pt-BR": ["plano", "pago", "paga", "assinatura", "compr", "preço", "licença", "vende", "prévia gratuita", "teste gratuito"],
    "zh-Hans": ["方案", "套餐", "付费", "购买", "订阅", "价格", "许可证", "销售", "试用", "免费预览"],
}
# WebRTC's own library calls its experiments "field trials" (a symbol nobody sees), so the bare word is not looked for in
# native libraries. "free trial" and every other word still are, and the app's own words are never in one.
NOT_IN_NATIVE = {"trial"}
SKIP = (".png", ".webp", ".jpg", ".ttf", ".otf")   # pictures and fonts: no words, only chance matches


def strings(res):
    """{name: {text, ...}} over every language of an Android resource folder."""
    out = {}
    for f in sorted(Path(res).glob("values*/strings*.xml")):
        for e in ET.parse(f).getroot().iter("string"):
            text = "".join(e.itertext()).replace("\\'", "'").replace('\\"', '"').replace("\\n", "\n").strip()
            out.setdefault(e.get("name"), set()).add(text)
    return out


def direct_only():
    """What only the direct edition has: its resource names, and its texts long enough to be nobody else's."""
    direct, shared = strings(DIRECT_RES), strings(MAIN_RES)
    if not direct:
        raise SystemExit(f"{DIRECT_RES}: no strings; the paid words to look for come from there")
    common = set().union(*shared.values())
    texts = {t for ts in direct.values() for t in ts if len(t.encode()) >= 16 and t not in common}
    return sorted(direct), sorted(texts)


def _word(w):
    b = w.encode()
    left = rb"(?<![A-Za-z0-9_])" if b[:1].isalnum() and b[0] < 128 else b""
    right = rb"(?![A-Za-z0-9_])" if b[-1:].isalnum() and b[-1] < 128 else b""
    return left + re.escape(b) + right


def bundle_hits(path):
    """[(file inside, word)] for every paid word or direct-only string in a built app."""
    names, texts = direct_only()
    # Format arguments are stored as written, so a text is compared up to its first one.
    phrases = [t for t in (re.split(r"%\d", t)[0].strip() for t in texts) if len(t.encode()) >= 16]
    words = re.compile(b"|".join(_word(w) for w in EVERYWHERE), re.I)
    native = re.compile(b"|".join(_word(w) for w in EVERYWHERE if w not in NOT_IN_NATIVE), re.I)
    exact = re.compile(b"|".join([_word(n) for n in names] + [re.escape(t.encode()) for t in phrases]))
    hits, marked = [], False
    with zipfile.ZipFile(path) as z:
        for name in z.namelist():
            if name.lower().endswith(SKIP) or name.endswith("/"):
                continue
            data = z.read(name)
            marked = marked or PLAY_MARK in data
            found = {m.group().decode(errors="replace") for rx in (native if name.endswith(".so") else words, exact) for m in rx.finditer(data)}
            hits += [(name, w) for w in sorted(found)]
    return hits, marked


def listing_hits(folder):
    """[(file, word)] for every paid word in the Play listing; raises when a language is missing."""
    folder, hits = Path(folder), []
    files = [(loc, f) for loc in LISTING_WORDS for f in sorted((folder / loc).glob("*.txt"))]
    missing = [loc for loc in LISTING_WORDS if not (folder / loc / "full.txt").is_file()]
    extra = [d.name for d in folder.iterdir() if d.is_dir() and d.name not in LISTING_WORDS]
    if missing or extra:
        raise SystemExit(f"{folder}: no listing for {missing}; no paid-word list for {extra}")
    plain = folder.parent / "play-whats-new.txt"
    if plain.is_file():
        files.append(("en-US", plain))
    for loc, f in files:
        text = f.read_text(encoding="utf-8")
        for w in EVERYWHERE + LISTING_WORDS[loc]:
            left = r"(?<!\w)" if w[0].isascii() else ""
            # English words are matched whole ("plan", not "planet"); the others are word beginnings.
            right = r"(?!\w)" if loc == "en-US" and w[-1].isalnum() else ""
            if re.search(left + re.escape(w) + right, text, re.I):
                hits.append((str(f), w))
    return hits


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="what", required=True)
    s = sub.add_parser("listing"); s.add_argument("dir", nargs="?", default=str(LISTING))
    s = sub.add_parser("bundle"); s.add_argument("file"); s.add_argument("--direct", action="store_true")
    a = p.parse_args(argv)
    if a.what == "listing":
        hits = listing_hits(a.dir)
    else:
        hits, marked = bundle_hits(a.file)
        if a.direct:
            if marked or not any(w == "paywall_reason" for _, w in hits) or not any(w not in direct_only()[0] for _, w in hits):
                print(f"{a.file}: this should be the direct edition, but the scan does not see its paid strings")
                return 1
            print(f"{a.file}: the direct edition, and the scan sees its paid strings ({len(hits)})")
            return 0
        if not marked:
            print(f"{a.file}: not the Google Play edition (build it with -PsnapeyeStore=play)")
            return 1
    for f, w in hits:
        print(f"{f}: contains {w!r}")
    if hits:
        print("The Google Play edition and its listing name no plan, price, trial or purchase (design/RELEASING-ANDROID.md).")
        return 1
    print("no paid words")
    return 0


if __name__ == "__main__":
    sys.exit(main())
