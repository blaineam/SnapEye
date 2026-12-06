#!/usr/bin/env python3
"""Turns four photographs into the sample studio's camera pictures (design/demo-studio/cameras/).
Refuses pictures that are too small, upright or an unexpected shape; crops to 16:9, evens the colour,
drops all hidden data (location, device, time) and records them in SOURCES.md. See SHOOT.md."""
import argparse, datetime, os, shutil, subprocess, sys, tempfile
from PIL import Image, ImageEnhance, ImageFilter, ImageOps

NAMES = ("wide", "host", "guest", "desk")
W, H = 1920, 1080
MARK = "## Camera pictures: photographs"


def open_photo(path):
    if path.lower().endswith((".heic", ".heif")):
        if not shutil.which("sips"):
            raise ValueError("HEIC needs a Mac; export the photo as JPEG")
        tmp = os.path.join(tempfile.mkdtemp(), "p.jpg")
        subprocess.run(["sips", "-s", "format", "jpeg", path, "--out", tmp], check=True, capture_output=True)
        path = tmp
    im = Image.open(path)
    return ImageOps.exif_transpose(im).convert("RGB")


def crop_16_9(im):
    """16:9 as it is, or 3:2 and 4:3 cropped top and bottom. Anything else is refused."""
    w, h = im.size
    if w < h:
        raise ValueError(f"it is upright ({w}x{h}); shoot with the phone sideways")
    ratio = w / h
    if all(abs(ratio - r) > 0.03 for r in (16 / 9, 3 / 2, 4 / 3)):
        raise ValueError(f"unexpected shape {w}x{h}; use 16:9, 3:2 or 4:3")
    ch = round(w * 9 / 16)
    if ch < h:
        top = (h - ch) // 2
        im = im.crop((0, top, w, top + ch))
    if im.width < W or im.height < H:
        raise ValueError(f"too small ({w}x{h}); it needs at least {W}x{H} after cropping to 16:9")
    return im


def grade(im):
    """Gentle and the same for all four: half-way grey-world white balance (takes the orange of house
    lights out), a touch of contrast and saturation, light sharpening."""
    im = im.resize((W, H), Image.LANCZOS)
    small = im.resize((64, 36))
    px = list(small.getdata())
    means = [sum(p[i] for p in px) / len(px) for i in range(3)]
    grey = sum(means) / 3
    gains = [1 + (grey / max(m, 1) - 1) * 0.5 for m in means]
    im = Image.merge("RGB", [c.point(lambda v, g=g: min(255, round(v * g))) for c, g in zip(im.split(), gains)])
    im = ImageEnhance.Contrast(im).enhance(1.06)
    im = ImageEnhance.Color(im).enhance(1.04)
    return im.filter(ImageFilter.UnsharpMask(radius=2, percent=50, threshold=3))


def warm_share(im):
    """Share of the picture that reads as yellow, gold or amber."""
    hsv = im.resize((192, 108)).convert("HSV")
    px = list(hsv.getdata())
    # Pillow hue is 0..255: 28..46 is about 40 to 65 degrees
    return sum(1 for h, s, v in px if 28 <= h <= 46 and s > 120 and v > 110) / len(px)


def record(out, files):
    path = os.path.join(out, "SOURCES.md")
    text = open(path, encoding="utf-8").read() if os.path.exists(path) else "# Sources and licence\n"
    text = text.split(MARK)[0].rstrip() + "\n\n"
    text += (f"{MARK}\n\n`cameras/{{{','.join(NAMES)}}}.jpg` are the project owner's own photographs, imported "
             f"{datetime.date.today().isoformat()} with `scripts/demo-studio/import.py` (hidden data removed). The "
             "people in them signed a release the owner keeps. These photographs are **not** covered by the "
             "repository's AGPL licence: they are included for use in SnapEye and its listings only.\n")
    open(path, "w", encoding="utf-8").write(text)


def run(files, out):
    made = {}
    for name in NAMES:
        try:
            made[name] = grade(crop_16_9(open_photo(files[name])))
        except (OSError, ValueError, subprocess.CalledProcessError) as e:
            raise SystemExit(f"{name} ({files[name]}): {e}. Nothing was changed.")
    cams = os.path.join(out, "cameras")
    os.makedirs(cams, exist_ok=True)
    for name, im in made.items():
        share = warm_share(im)
        if share > 0.06:
            print(f"note: {name} is {share:.0%} yellow/orange; consider cooler light or moving that object")
        clean = Image.new("RGB", im.size)
        clean.paste(im)  # a new picture carries none of the photo's hidden data
        clean.save(os.path.join(cams, f"{name}.jpg"), quality=88, optimize=True)
    # build.py leaves photographs alone
    open(os.path.join(cams, "PHOTOS"), "w").write("camera pictures are photographs; see ../SOURCES.md\n")
    record(out, files)
    print(f"wrote {', '.join(f'{n}.jpg' for n in NAMES)} to {cams}")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for n in NAMES:
        ap.add_argument(f"--{n}", required=True)
    ap.add_argument("--out", default=os.path.join(os.path.dirname(__file__), "..", "..", "design", "demo-studio"))
    a = ap.parse_args()
    run({n: getattr(a, n) for n in NAMES}, a.out)


if __name__ == "__main__":
    main()
