#!/usr/bin/env python3
"""Device-framed store art with localized captions, from real app captures.

  scripts/store-art/render.py [--out DIR] [--locales en-US,ja] [--targets apple-iphone,...]

Inputs: design/screens/store-capture/mac-*.png (real Mac views) and design/screens/studio-<device>-<scene>-dark.png (device = iphone, ipad, mac). A target without its capture is
skipped and said so: Android, Windows and Linux art need real captures of those apps (design/store-art/README.md).
Output: DIR/<target>/<locale>/NN-<scene>.png at the store's exact size, plus a Play feature graphic. Never yellow,
gold or amber. The window controls on the Mac frame are neutral grey on purpose.
"""
import argparse
import json
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[2]
SCREENS = ROOT / "design/screens"
CAPTIONS = json.loads((Path(__file__).parent / "captions.json").read_text(encoding="utf-8"))
LOCALES = ["en-US", "zh-Hans", "ja", "de-DE", "fr-FR", "es-ES", "ko", "pt-BR", "it"]
SCENES = ["scenes", "titles", "audio", "rundown", "destinations"]
FONTS = {
    "ja": ("/System/Library/Fonts/ヒラギノ角ゴシック W7.ttc", 0),
    "zh-Hans": ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
    "ko": ("/System/Library/Fonts/AppleSDGothicNeo.ttc", 6),
}
DEFAULT_FONT = "/System/Library/Fonts/SFNS.ttf"
# target: (device capture, width, height, frame kind, caption size as a fraction of width)
TARGETS = {
    "apple-iphone": ("iphone", 1320, 2868, "phone", 0.074),
    "apple-ipad": ("ipad", 2064, 2752, "tablet", 0.056),
    # 13-inch iPad, landscape (developer.apple.com/help/app-store-connect/reference/screenshot-specifications, read 2026-12-06:
    # 2752x2064 or 2732x2048). Same capture names as portrait; a target only takes captures of its own orientation.
    "apple-ipad-landscape": ("ipad", 2752, 2064, "tablet", 0.034),
    "apple-mac": ("mac", 2880, 1800, "window", 0.034),
    # Google Play: phone 9:16 (Play allows at most 2:1, the 1080x2400 captures are scaled into it), 7 and 10 inch tablets
    "play-phone": ("1080x2400", 1080, 1920, "phone", 0.074),
    "play-tablet7": ("1200x1920", 1200, 1920, "tablet", 0.066),
    "play-tablet10": ("2560x1600", 2560, 1600, "tablet", 0.034),
}
# Order is the listing order (design/screens/android/store/README.md says what each capture shows).
PLAY_SCENES = {"remote": "remote-control", "remote-mixer": "remote-mixer", "camera": "phone-camera-running", "player": "stills",
               "recordings": "screen-capture", "pairing": "phone-camera-pairing"}
BG_TOP, BG_BOTTOM = (16, 22, 43), (14, 66, 78)  # indigo to teal, from the icon


def font(locale, size):
    path, index = FONTS.get(locale, (DEFAULT_FONT, 0))
    f = ImageFont.truetype(path, size, index=index)
    if locale not in FONTS:
        try:
            f.set_variation_by_name("Bold")
        except Exception:
            pass
    return f


def gradient(w, h):
    img = Image.new("RGB", (w, h))
    d = ImageDraw.Draw(img)
    for y in range(h):
        t = y / max(1, h - 1)
        d.line([(0, y), (w, y)], fill=tuple(round(BG_TOP[i] + (BG_BOTTOM[i] - BG_TOP[i]) * t) for i in range(3)))
    return img


def wrap(text, fnt, max_w, draw):
    # break on spaces; CJK has none, so break by character when a line is too wide
    words = text.split(" ") if " " in text else list(text)
    sep = " " if " " in text else ""
    lines, cur = [], ""
    for w in words:
        trial = (cur + sep + w) if cur else w
        if draw.textlength(trial, font=fnt) <= max_w:
            cur = trial
        else:
            lines.append(cur)
            cur = w
    lines.append(cur)
    if not sep and len(lines) > 1:  # CJK: balance the lines instead of leaving a short orphan
        n = len(lines)
        per = -(-len(text) // n)
        lines = [text[i * per:(i + 1) * per] for i in range(n)]
    return lines


def rounded_mask(size, radius):
    m = Image.new("L", size, 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, size[0] - 1, size[1] - 1], radius=radius, fill=255)
    return m


def frame(shot, kind, box_w, real=False):
    """Return an RGBA image of the framed capture, box_w wide."""
    bezel = {"phone": 0.034, "tablet": 0.026, "window": 0.0}[kind] * box_w
    bezel = int(bezel)
    inner_w = box_w - 2 * bezel
    scale = inner_w / shot.width
    shot = shot.resize((inner_w, round(shot.height * scale)), Image.LANCZOS).convert("RGBA")
    title_h = int(0.034 * box_w) if kind == "window" else int(0.07 * box_w) if kind == "phone" and not real else 0
    out_w, out_h = box_w, shot.height + 2 * bezel + title_h
    out = Image.new("RGBA", (out_w, out_h), (0, 0, 0, 0))
    d = ImageDraw.Draw(out)
    r_out = {"phone": 0.115, "tablet": 0.05, "window": 0.012}[kind] * box_w
    r_in = max(4, r_out - bezel)
    d.rounded_rectangle([0, 0, out_w - 1, out_h - 1], radius=r_out, fill=(8, 10, 16, 255) if kind != "window" else (34, 38, 50, 255),
                        outline=(70, 78, 98, 255), width=max(2, box_w // 400))
    if kind == "window":
        for i in range(3):
            cx = int(0.014 * box_w) + i * int(0.0125 * box_w)
            rr = int(0.0042 * box_w)
            d.ellipse([cx - rr, title_h // 2 - rr, cx + rr, title_h // 2 + rr], fill=(112, 118, 134, 255))
    mask = rounded_mask(shot.size, 0 if kind == "window" else r_in)
    if kind == "window":
        mask = Image.new("L", shot.size, 255)
    if title_h and kind == "phone":
        ImageDraw.Draw(out).rectangle([bezel, bezel, out_w - bezel, bezel + title_h], fill=shot.getpixel((shot.width // 2, 2)))
    out.paste(shot, (bezel, bezel + title_h), mask)
    if kind == "phone" and not real:  # dynamic island
        iw, ih = int(0.27 * box_w), int(0.034 * box_w)
        d.rounded_rectangle([(out_w - iw) // 2, bezel + int(0.02 * box_w), (out_w + iw) // 2, bezel + int(0.02 * box_w) + ih], radius=ih // 2, fill=(0, 0, 0, 255))
    return out


def shadow(img, blur):
    from PIL import ImageFilter
    pad = blur * 3
    a = Image.new("L", (img.width + 2 * pad, img.height + 2 * pad), 0)
    a.paste(img.split()[3].point(lambda v: int(v * 0.55)), (pad, pad))
    sh = Image.new("RGBA", a.size, (0, 0, 0, 0))
    sh.putalpha(a)
    return sh.filter(ImageFilter.GaussianBlur(blur)), pad


# real full-window captures from the apps (store-capture/), used first where a target has them
IOS_REAL = {"phone-camera-running": "{d}-phone-camera-running.png", "phone-camera-pairing": "{d}-phone-camera-pairing.png",
            "remote-control": "{d}-remote-control.png", "studio": "{d}-studio.png"}
REAL = {"apple-iphone": {k: "../store-raw/" + v.format(d="iphone") for k, v in IOS_REAL.items()},
        "apple-ipad": {k: "../store-raw/" + v.format(d="ipad") for k, v in IOS_REAL.items()},
        "apple-mac": {"quick-capture": "mac-1-quick-capture.png", "recording-camera": "mac-2-recording-camera.png", "studio": "mac-3-studio.png"}}
EXTRA_SCENES = {"apple-iphone": list(IOS_REAL), "apple-ipad": list(IOS_REAL), "apple-mac": ["quick-capture", "recording-camera", "studio"]}


# iPhone and iPad: real captures of the app with the sample studio, per language (apple/iOS StoreCaptureTests.testStudioStoreSet).
IOS_SCENES = ["studio", "titles", "audio", "stills", "remote-control"]
IOS_TARGETS = ("apple-iphone", "apple-ipad", "apple-ipad-landscape")
CAPTURE_LANG = {"en-US": "en", "de-DE": "de", "es-ES": "es", "fr-FR": "fr"}


def source(target, dev, scene, locale="en-US"):
    if target in IOS_TARGETS:
        return SCREENS / "store-capture" / CAPTURE_LANG.get(locale, locale) / f"{dev}-{scene}.jpg"
    if target.startswith("play-"):
        return SCREENS / "android/store" / f"{scene}-{dev}.png"
    real = REAL.get(target, {}).get(scene)
    return (SCREENS / "store-capture" / real).resolve() if real else SCREENS / f"studio-{dev}-{scene}-dark.png"


def render(target, locale, scene, index):
    dev, w, h, kind, cap = TARGETS[target]
    src = source(target, dev, scene, locale)
    if not src.exists():
        return None
    if target in IOS_TARGETS:
        with Image.open(src) as probe:
            if (probe.width > probe.height) != (w > h):  # a portrait capture is never framed into a landscape picture, or back
                return None
    canvas = gradient(w, h).convert("RGBA")
    d = ImageDraw.Draw(canvas)
    key = PLAY_SCENES.get(scene, scene) if target.startswith("play-") else scene
    if dev == "ipad":  # a caption that names the phone has an "-ipad" twin
        key = f"{key}-ipad" if f"{key}-ipad" in CAPTIONS else key
    text = CAPTIONS[key][locale]
    fnt = font(locale, int(cap * w * (0.82 if locale in FONTS else 1)))
    margin = int(0.07 * w)
    lines = wrap(text, fnt, w - 2 * margin, d)
    line_h = int(fnt.size * 1.25)
    y = int(0.045 * h) if kind == "window" else int(0.035 * h)
    for ln in lines:
        d.text(((w - d.textlength(ln, font=fnt)) / 2, y), ln, font=fnt, fill=(255, 255, 255, 255))
        y += line_h
    top = y + int(0.03 * h)
    box_w = int(w * (0.80 if kind == "window" else (0.70 if w > h else 0.72) if kind == "tablet" else 0.80))
    shot = Image.open(src)
    if target == "apple-ipad-landscape":  # the whole device stays in the picture: as wide as the height under the caption allows
        bezel_share = 2 * 0.026
        room = h - top - int(0.04 * h)
        box_w = min(int(w * 0.90), int(room / ((1 - bezel_share) * shot.height / shot.width + bezel_share)))
    fr = frame(shot, kind, box_w, real="store-raw" in str(src) or "android/store" in str(src) or target in IOS_TARGETS)
    avail = h - top
    if fr.height > avail:  # let the device run off the bottom edge, as store art usually does
        pass
    x = (w - fr.width) // 2
    sh, pad = shadow(fr, max(8, w // 90))
    canvas.alpha_composite(sh, (x - pad, top - pad + int(0.012 * h))) if x - pad >= 0 and top - pad >= 0 else None
    canvas.alpha_composite(fr, (x, top))
    return canvas.convert("RGB")


def feature_graphic(locale):
    w, h = 1024, 500
    canvas = gradient(w, h).convert("RGBA")
    icon = Image.open(ROOT / "docs/assets/icon-512.png").convert("RGBA").resize((300, 300), Image.LANCZOS)
    canvas.alpha_composite(icon, (90, 100))
    d = ImageDraw.Draw(canvas)
    big, small = font(locale, 74), font(locale, 36)
    d.text((430, 170), "SnapEye Studio", font=big, fill=(255, 255, 255, 255))
    for i, ln in enumerate(wrap(CAPTIONS["tagline"][locale], small, 540, d)):
        d.text((432, 270 + i * 48), ln, font=small, fill=(200, 226, 232, 255))
    return canvas.convert("RGB")


def gallery(folder, targets, locales):
    targets = [t for t in TARGETS if (folder / t).is_dir()]  # everything already rendered, not just this run
    html = ["<!doctype html><meta charset=utf-8><title>SnapEye store art</title><style>body{font:15px system-ui;background:#0b0f1a;color:#e8eef4;margin:24px}h2{margin-top:40px}h3{margin:18px 0 6px;color:#9fb4c4}.row{display:flex;gap:12px;flex-wrap:wrap}img{border-radius:6px;max-height:420px}p{max-width:70ch;color:#9fb4c4}</style>",
            "<h1>SnapEye store art preview</h1><p>Provisional: the screens are the current Studio renders in <code>design/screens</code> (English interface), framed with localized captions. Real captures of the quick-capture flow, the phone camera and the Android, Windows and Linux apps are still needed. Previews are 25% size; full-size PNGs at the exact store sizes are made by <code>scripts/store-art/render.py</code>.</p>"]
    for t in targets:
        html.append(f"<h2>{t}</h2>")
        for l in locales:
            imgs = sorted((folder / t / l).glob("*.jpg"))
            if imgs:
                html.append(f"<h3>{l}</h3><div class=row>" + "".join(f"<img src='{t}/{l}/{i.name}' alt=''>" for i in imgs) + "</div>")
    html.append("<h2>Google Play feature graphic</h2><div class=row>" + "".join(f"<div><h3>{l}</h3><img src='play-feature-graphic/{l}.jpg' alt=''></div>" for l in locales) + "</div>")
    if (folder / "windows-store").is_dir():  # the Microsoft Store images (windows.py makes them and their previews)
        import windows
        html.append(windows.windows_block(folder / "windows-store", locales))
    (folder / "index.html").write_text("\n".join(html), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(ROOT / "design/store-art/out"))
    ap.add_argument("--locales", default=",".join(LOCALES))
    ap.add_argument("--targets", default=",".join(TARGETS))
    ap.add_argument("--preview", help="also write quarter-size JPEG previews and an index.html gallery into this folder")
    a = ap.parse_args()
    out = Path(a.out)
    made = 0
    for target in a.targets.split(","):
        for locale in a.locales.split(","):
            plan = list(PLAY_SCENES) if target.startswith("play-") else IOS_SCENES if target in IOS_TARGETS else EXTRA_SCENES.get(target, []) + SCENES
            for i, scene in enumerate(plan, 1):
                img = render(target, locale, scene, i)
                if img is None:
                    print(f"skip {target} {locale} {scene}: no capture in this orientation", file=sys.stderr)
                    continue
                p = out / target / locale / f"{i:02d}-{scene}.png"
                p.parent.mkdir(parents=True, exist_ok=True)
                img.save(p, optimize=True)
                made += 1
                if a.preview:
                    q = Path(a.preview) / target / locale / (p.stem + ".jpg")
                    q.parent.mkdir(parents=True, exist_ok=True)
                    img.resize((img.width // 4, img.height // 4), Image.LANCZOS).save(q, quality=82)
    for locale in a.locales.split(","):
        p = out / "play-feature-graphic" / f"{locale}.png"
        p.parent.mkdir(parents=True, exist_ok=True)
        fg = feature_graphic(locale)
        fg.save(p, optimize=True)
        made += 1
        if a.preview:
            q = Path(a.preview) / "play-feature-graphic" / f"{locale}.jpg"
            q.parent.mkdir(parents=True, exist_ok=True)
            fg.resize((512, 250), Image.LANCZOS).save(q, quality=85)
    if a.preview:
        gallery(Path(a.preview), a.targets.split(","), a.locales.split(","))
    print("wrote", made, "images to", out)


if __name__ == "__main__":
    main()
