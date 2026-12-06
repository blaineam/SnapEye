#!/usr/bin/env python3
"""Microsoft Store screenshots (1920x1080) from real captures of the Windows app, headlines in nine languages.

  scripts/store-art/windows.py --raw store-shots/raw [--out design/store-art-windows] [--locales en-US,ja]
                               [--preview design/screens/store-art/windows-store]

Inputs: the PNGs scripts/ci/windows-store-shots.ps1 captures (region, markup, recording, settings, studio-*).
The captures are the real app; the only thing added here is the background and the headline. A shot whose capture
is missing is skipped and said so. The headlines reuse scripts/store-art/captions.json where they fit and add
windows-captions.json. Fonts: the Windows ones when run on Windows (the CI job), the Mac ones for a local preview.
Never yellow, gold or amber; no other platform's name in any image.
"""
import argparse
import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

sys.path.insert(0, str(Path(__file__).parent))
import render as base  # noqa: E402

HERE = Path(__file__).parent
CAPTIONS = {**base.CAPTIONS, **json.loads((HERE / "windows-captions.json").read_text(encoding="utf-8"))}
LOCALES = base.LOCALES
# file name, capture, caption key, how the capture is shown (screen: the whole desktop; window: one window)
SHOTS = [
    ("01-quick-capture", "region", "quick-capture", "screen"),
    ("02-markup", "markup", "markup", "window"),
    ("03-recording", "toolbar", "recording", "screen"),
    ("04-settings", "settings", "settings", "window"),
    ("05-studio", "studio-program", "studio", "window"),
    ("06-multi-camera", "studio-layout", "scenes", "window"),
    ("07-audio-mixer", "studio-audio", "audio", "window"),
    ("08-rundown", "studio-rundown", "rundown", "window"),
]
W, H = 1920, 1080
FONTS = {
    "default": [("C:/Windows/Fonts/segoeuib.ttf", 0), ("/System/Library/Fonts/SFNS.ttf", 0)],
    "ja": [("C:/Windows/Fonts/YuGothB.ttc", 0), ("C:/Windows/Fonts/meiryob.ttc", 0), ("/System/Library/Fonts/ヒラギノ角ゴシック W7.ttc", 0)],
    "zh-Hans": [("C:/Windows/Fonts/msyhbd.ttc", 0), ("C:/Windows/Fonts/msyh.ttc", 0), ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0)],
    "ko": [("C:/Windows/Fonts/malgunbd.ttf", 0), ("/System/Library/Fonts/AppleSDGothicNeo.ttc", 6)],
}


def font(locale, size):
    for path, index in FONTS.get(locale, FONTS["default"]):
        if Path(path).exists():
            f = ImageFont.truetype(path, size, index=index)
            if locale not in FONTS and path.endswith("SFNS.ttf"):
                try:
                    f.set_variation_by_name("Bold")
                except Exception:
                    pass
            return f
    raise SystemExit(f"no font for {locale}")


def card(img, max_w, max_h):
    """The capture, scaled to fit, with rounded corners and a soft shadow."""
    from PIL import ImageFilter
    s = min(max_w / img.width, max_h / img.height, 1.15)
    img = img.resize((round(img.width * s), round(img.height * s)), Image.LANCZOS).convert("RGBA")
    r = 14
    out = Image.new("RGBA", img.size, (0, 0, 0, 0))
    out.paste(img, (0, 0), base.rounded_mask(img.size, r))
    ImageDraw.Draw(out).rounded_rectangle([0, 0, out.width - 1, out.height - 1], radius=r, outline=(255, 255, 255, 46), width=1)
    pad = 60
    sh = Image.new("RGBA", (out.width + 2 * pad, out.height + 2 * pad), (0, 0, 0, 0))
    a = Image.new("L", sh.size, 0)
    a.paste(Image.new("L", out.size, 150), (pad, pad + 14))
    sh.putalpha(a.filter(ImageFilter.GaussianBlur(26)))
    return out, sh, pad


def compose(locale, raw, kind, key):
    canvas = base.gradient(W, H).convert("RGBA")
    d = ImageDraw.Draw(canvas)
    size = 58 if locale in ("ja", "zh-Hans", "ko") else 66
    fnt = font(locale, size)
    lines = base.wrap(CAPTIONS[key][locale], fnt, W - 260, d)
    y = 54
    for ln in lines:
        d.text(((W - d.textlength(ln, font=fnt)) / 2, y), ln, font=fnt, fill=(255, 255, 255, 255))
        y += int(size * 1.25)
    top = y + 34
    img, sh, pad = card(Image.open(raw), 1700, H - top - 54)
    x, yy = (W - img.width) // 2, top + (H - top - 54 - img.height) // 2
    canvas.alpha_composite(sh, (x - pad, yy - pad))
    canvas.alpha_composite(img, (x, yy))
    return canvas.convert("RGB")


def windows_block(previews, locales):
    """The gallery section for design/screens/store-art/index.html."""
    rows = ["<h2>windows-store (1920x1080, real captures of the app, English interface)</h2>"]
    for l in locales:
        imgs = sorted((Path(previews) / l).glob("*.jpg"))
        if imgs:
            rows.append(f"<h3>{l}</h3><div class=row>" + "".join(f"<a href='../../store-art-windows/{l}/{i.stem}.png'><img src='windows-store/{l}/{i.name}' alt=''></a>" for i in imgs) + "</div>")
    return "\n".join(rows)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--raw", required=True)
    ap.add_argument("--out", default=str(base.ROOT / "design/store-art-windows"))
    ap.add_argument("--locales", default=",".join(LOCALES))
    ap.add_argument("--preview", help="also write quarter-size JPEG previews here (for the gallery)")
    a = ap.parse_args()
    raw = Path(a.raw)
    made = 0
    for locale in a.locales.split(","):
        for name, cap, key, kind in SHOTS:
            # a capture in the listing's language where there is one (the Studio page is translated)
            lang = locale if locale in ("pt-BR", "zh-Hans") else locale.split("-")[0]
            src = raw / f"{cap}.{lang}.png"
            if not src.exists():
                src = raw / f"{cap}.png"
            if not src.exists():
                print(f"skip {locale} {name}: no capture {src.name}", file=sys.stderr)
                continue
            img = compose(locale, src, kind, key)
            p = Path(a.out) / locale / f"{name}.png"
            p.parent.mkdir(parents=True, exist_ok=True)
            img.save(p, optimize=True)
            made += 1
            if a.preview:
                q = Path(a.preview) / locale / f"{name}.jpg"
                q.parent.mkdir(parents=True, exist_ok=True)
                img.resize((W // 4, H // 4), Image.LANCZOS).save(q, quality=84)
    print("wrote", made, "images to", a.out)


if __name__ == "__main__":
    main()
