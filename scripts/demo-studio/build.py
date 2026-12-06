#!/usr/bin/env python3
"""Builds the generated parts of design/demo-studio/: the graphics, the clip (moves across the camera
photographs) and the sound beds (Pillow, the standard library, ffmpeg). The camera pictures are
photographs and are not made here (import.py; SOURCES.md). Run: python3 scripts/demo-studio/build.py"""
import argparse, math, os, random, struct, subprocess, sys, wave
from PIL import Image, ImageDraw, ImageFilter, ImageFont

W, H = 1920, 1080
FONTS = ["/System/Library/Fonts/Supplemental/Arial Bold.ttf", "/System/Library/Fonts/Helvetica.ttc",
         "C:/Windows/Fonts/arialbd.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"]
REG = ["/System/Library/Fonts/Supplemental/Arial.ttf", "C:/Windows/Fonts/arial.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]

def font(size, bold=True):
    for p in (FONTS if bold else REG):
        if os.path.exists(p):
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()

# Palette: indigo, teal, blue, pink, cool whites. Never yellow, gold or amber.
NAVY, TEAL, BLUE, PINK, WHITE = (14, 20, 44), (30, 170, 170), (50, 110, 220), (214, 80, 150), (240, 244, 250)

def lerp(a, b, t): return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))

def vgrad(w, h, top, bot):
    g = Image.new("RGB", (1, h))
    for y in range(h): g.putpixel((0, y), lerp(top, bot, y / (h - 1)))
    return g.resize((w, h))

def studio_dark():
    """The look of the photographed set: near-black curtain with soft folds and a cool light."""
    im = vgrad(W, H, (18, 20, 28), (8, 9, 13)).convert("RGBA")
    folds = Image.new("RGBA", (W, H), (0, 0, 0, 0)); d = ImageDraw.Draw(folds)
    rnd = random.Random(7); x = 0
    while x < W:
        w = rnd.randint(40, 110); d.rectangle([x, 0, x + w // 3, H], fill=(120, 135, 165, rnd.randint(8, 20))); x += w
    im.alpha_composite(folds.filter(ImageFilter.GaussianBlur(14)))
    glow = Image.new("RGBA", (W, H), (0, 0, 0, 0)); ImageDraw.Draw(glow).ellipse([W * 0.45, -H * 0.5, W * 1.1, H * 0.6], fill=(40, 110, 130, 70))
    im.alpha_composite(glow.filter(ImageFilter.GaussianBlur(160)))
    return im

def text_center(d, box, txt, f, fill):
    l, t, r, b = d.textbbox((0, 0), txt, font=f)
    d.text((box[0] + (box[2] - box[0] - (r - l)) / 2 - l, box[1] + (box[3] - box[1] - (b - t)) / 2 - t), txt, font=f, fill=fill)

def lower_third(name, role, strap=False):
    im = Image.new("RGBA", (W, H), (0, 0, 0, 0)); d = ImageDraw.Draw(im)
    x, y, w, h = (120, 800, 780, 130) if not strap else (1020, 880, 780, 110)
    sh = Image.new("RGBA", (W, H), (0, 0, 0, 0)); ImageDraw.Draw(sh).rounded_rectangle([x + 6, y + 10, x + w + 6, y + h + 10], 14, fill=(0, 0, 0, 120))
    im.alpha_composite(sh.filter(ImageFilter.GaussianBlur(14)))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([x, y, x + w, y + h], 14, fill=(14, 20, 46, 236))
    d.rounded_rectangle([x, y, x + 16, y + h], 8, fill=TEAL + (255,))
    d.text((x + 44, y + 16), name, font=font(54 if not strap else 44), fill=WHITE + (255,))
    d.text((x + 44, y + (78 if not strap else 66)), role.upper(), font=font(28 if not strap else 26, False), fill=(150, 220, 224, 255))
    return im

def logo_bug():
    im = Image.new("RGBA", (W, H), (0, 0, 0, 0)); d = ImageDraw.Draw(im)
    x, y = int(W * 0.88), int(H * 0.04)
    d.rounded_rectangle([x, y, x + 150, y + 92], 20, fill=(14, 20, 46, 220))
    d.ellipse([x + 16, y + 20, x + 68, y + 72], fill=TEAL + (255,)); d.ellipse([x + 30, y + 34, x + 54, y + 58], fill=NAVY + (255,))
    d.text((x + 80, y + 26), "OD", font=font(40), fill=WHITE + (255,))
    return im

def title_card():
    im = studio_dark(); d = ImageDraw.Draw(im)
    d.rectangle([160, 430, 176, 700], fill=TEAL + (255,))
    d.text((220, 410), "Open Desk", font=font(180), fill=WHITE + (255,))
    d.text((226, 660), "A SAMPLE PRODUCTION", font=font(44, False), fill=(150, 220, 224, 255))
    return im.convert("RGB")

def slide():
    """Dark, and its lower right is left empty: the presenter's picture sits there."""
    im = studio_dark(); d = ImageDraw.Draw(im)
    d.rectangle([120, 100, 136, 190], fill=TEAL + (255,))
    d.text((170, 92), "Season overview", font=font(88), fill=WHITE + (255,))
    d.text((172, 210), "Viewers by week, in thousands", font=font(38, False), fill=(160, 172, 200, 255))
    for i, v in enumerate([32, 38, 41, 52, 61, 74, 88]):
        x = 160 + i * 150; top = 900 - v * 6.6
        d.rounded_rectangle([x, top, x + 100, 900], 12, fill=(TEAL if i % 2 == 0 else BLUE) + (255,))
        d.text((x + 24, top - 52), str(v), font=font(38), fill=WHITE + (255,))
    d.line([140, 900, 1180, 900], fill=(90, 100, 130, 255), width=4)
    for i, t in enumerate(["Reach grew every week", "Top show: the interview", "Next: live questions"]):
        d.ellipse([1330, 264 + i * 100, 1356, 290 + i * 100], fill=PINK + (255,)); d.text((1378, 254 + i * 100), t, font=font(36, False), fill=WHITE + (255,))
    return im.convert("RGB")

def make_clip(out):
    """Eight seconds: a slow push on the wide shot, a dissolve to a slow slide across the desk
    angle, and a dissolve back, so it loops."""
    wide = Image.open(f"{out}/cameras/wide.jpg").convert("RGB"); desk = Image.open(f"{out}/cameras/desk.jpg").convert("RGB")
    def move(im, zoom, cx, cy):
        w, h = im.width / zoom, im.height / zoom
        x = min(max(cx * im.width - w / 2, 0), im.width - w); y = min(max(cy * im.height - h / 2, 0), im.height - h)
        return im.resize((1280, 720), Image.BICUBIC, box=(x, y, x + w, y + h))
    def a(t): return move(wide, 1.02 + 0.10 * t, 0.5, 0.5)
    def b(t): return move(desk, 1.14, 0.44 + 0.12 * t, 0.55)
    p = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "1280x720", "-r", "30", "-i", "-",
                          "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "26", "-preset", "slow", "-movflags", "+faststart", "-an", f"{out}/media/clip.mp4"], stdin=subprocess.PIPE)
    fade = 18
    for f in range(240):
        if f < 120: fr = a((f + fade) / (120 + fade))
        else: fr = b((f - 120) / (120 + fade))
        if 120 - fade <= f < 120: fr = Image.blend(fr, b(0), (f - (120 - fade)) / fade)
        if f >= 240 - fade: fr = Image.blend(fr, a(0), (f - (240 - fade)) / fade)
        p.stdin.write(fr.tobytes())
    p.stdin.close()
    if p.wait() != 0: raise SystemExit("ffmpeg could not write the clip")

# ---------------------------------------------------------------- sound
RATE = 48000

def write_wav(path, samples):
    peak = max(1e-9, max(abs(s) for s in samples))
    k = 0.8 / peak
    with wave.open(path, "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", int(max(-1, min(1, s * k)) * 32767)) for s in samples))

def biquad_bp(f0, q):
    w0 = 2 * math.pi * f0 / RATE; a = math.sin(w0) / (2 * q); a0 = 1 + a
    return (a / a0, 0, -a / a0, -2 * math.cos(w0) / a0, (1 - a) / a0)

def babble(path, f0, formants, seed, secs=16):
    """Speech-like: a buzzing voice through vowel resonators, in syllables and phrases."""
    rnd = random.Random(seed); n = RATE * secs
    out = [0.0] * n
    t = 0.0; ph = 0.0
    phrase_end = 0
    vowels = formants
    state = [[0.0, 0.0] for _ in range(3)]
    cur = vowels[0]; coefs = [biquad_bp(f, 6) for f in cur]
    syl_len = int(RATE * 0.2); i = 0
    while i < n:
        if i >= phrase_end:  # a pause between phrases
            gap = int(RATE * rnd.uniform(0.25, 0.7)); i += gap; phrase_end = i + int(RATE * rnd.uniform(1.4, 3.2)); continue
        cur = rnd.choice(vowels); coefs = [biquad_bp(f * rnd.uniform(0.95, 1.05), 7) for f in cur]
        pitch = f0 * rnd.uniform(0.85, 1.2)
        L = int(syl_len * rnd.uniform(0.8, 1.5))
        for j in range(L):
            if i + j >= n: break
            env = math.sin(math.pi * j / L) ** 0.8
            ph += pitch / RATE; ph -= int(ph)
            src = (2 * ph - 1) * env
            y = 0.0
            for k, (b0, b1, b2, a1, a2) in enumerate(coefs):
                z1, z2 = state[k]
                v = b0 * src + z1
                state[k][0] = b1 * src - a1 * v + z2; state[k][1] = b2 * src - a2 * v
                y += v
            out[i + j] += y + 0.02 * (rnd.random() - 0.5)
        i += L
    # fade the ends so the loop is seamless
    fade = int(RATE * 0.05)
    for k in range(fade):
        out[k] *= k / fade; out[n - 1 - k] *= k / fade
    write_wav(path, out)

def music(path, secs=16):
    n = RATE * secs; out = [0.0] * n
    bpm = 120; beat = RATE * 60 // bpm
    chords = [(220.0, 261.63, 329.63), (174.61, 220.0, 261.63), (196.0, 246.94, 293.66), (164.81, 196.0, 246.94)]
    for bar in range(secs * bpm // 240):
        ch = chords[bar % 4]; start = bar * 4 * beat; L = 4 * beat
        for f in ch:
            for j in range(L):
                idx = start + j
                if idx >= n: break
                env = min(1, j / 4000) * min(1, (L - j) / 6000)
                out[idx] += 0.16 * env * (math.sin(2 * math.pi * f * j / RATE) + 0.4 * math.sin(4 * math.pi * f * j / RATE) + 0.25 * math.sin(2 * math.pi * f * 1.004 * j / RATE))
        for b in range(4):
            k0 = start + b * beat
            for j in range(int(RATE * 0.18)):  # kick
                if k0 + j < n: out[k0 + j] += 0.7 * math.sin(2 * math.pi * (110 - 70 * j / (RATE * 0.18)) * j / RATE) * (1 - j / (RATE * 0.18)) ** 2
            h0 = k0 + beat // 2; rnd = random.Random(bar * 8 + b)
            for j in range(int(RATE * 0.04)):
                if h0 + j < n: out[h0 + j] += 0.18 * (rnd.random() - 0.5) * (1 - j / (RATE * 0.04))
        for j in range(L):  # bass
            idx = start + j
            if idx < n: out[idx] += 0.3 * math.sin(2 * math.pi * ch[0] / 2 * j / RATE) * min(1, j / 2000) * min(1, (L - j) / 3000)
    write_wav(path, out)

def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--out", default="design/demo-studio"); ap.add_argument("--only", default="")
    a = ap.parse_args(); o = a.out; only = a.only.split(",") if a.only else ["img", "clip", "audio"]
    for sub in ("cameras", "graphics", "media"): os.makedirs(os.path.join(o, sub), exist_ok=True)
    if "img" in only:
        lower_third("Alex", "Host").save(f"{o}/graphics/lower-third.png", optimize=True)
        lower_third("Sam", "Guest", True).save(f"{o}/graphics/name-strap.png", optimize=True)
        logo_bug().save(f"{o}/graphics/logo-bug.png", optimize=True)
        title_card().save(f"{o}/graphics/title-card.jpg", quality=90); slide().save(f"{o}/graphics/slide.jpg", quality=90)
    if "clip" in only: make_clip(o)
    if "audio" in only:
        babble(f"{o}/media/bed-host.wav", 190, [(730, 1090, 2440), (270, 2290, 3010), (570, 840, 2410), (300, 870, 2240)], 1)
        babble(f"{o}/media/bed-guest.wav", 118, [(660, 1720, 2410), (400, 1920, 2560), (520, 920, 2500), (310, 870, 2250)], 2)
        music(f"{o}/media/bed-music.wav")

if __name__ == "__main__":
    main()
