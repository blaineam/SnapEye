#!/usr/bin/env python3
"""Builds design/demo-studio/ art, sound and clip from nothing but code (Pillow + the standard
library + ffmpeg for the clip). Everything is original: stylised, faceless figures, generated music
and babble, no photographs. Run: python3 scripts/demo-studio/build.py [--out design/demo-studio]"""
import argparse, math, os, random, struct, subprocess, sys, wave
from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageChops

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
INDIGO, NAVY, TEAL, BLUE, PINK, WHITE = (62, 52, 140), (14, 20, 44), (30, 170, 170), (50, 110, 220), (214, 80, 150), (240, 244, 250)
SKIN = [(201, 148, 118), (140, 94, 70), (226, 176, 150)]

def lerp(a, b, t): return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))

def vgrad(w, h, top, bot):
    g = Image.new("RGB", (1, h))
    for y in range(h): g.putpixel((0, y), lerp(top, bot, y / (h - 1)))
    return g.resize((w, h))

def backdrop(seed, blur, accent=TEAL, shift=0.0):
    """The set behind the people: dark wall, vertical LED strips, a lit logo panel, bokeh."""
    rnd = random.Random(seed)
    im = vgrad(W, H, (22, 24, 58), (10, 12, 30)).convert("RGBA")
    d = ImageDraw.Draw(im)
    # wall panels
    for i in range(-1, 9):
        x = int(i * 260 + shift * 260)
        d.rectangle([x, 0, x + 250, int(H * 0.72)], fill=(26 + (i % 2) * 6, 30 + (i % 2) * 6, 70 + (i % 2) * 8, 255))
    # LED strips
    for i in range(7):
        x = int(i * 330 + 60 + shift * 330)
        col = accent if i % 2 == 0 else PINK
        d.rectangle([x, 80, x + 10, int(H * 0.66)], fill=col + (255,))
    glow = Image.new("RGBA", (W, H), (0, 0, 0, 0)); ImageDraw.Draw(glow).rectangle([0, 0, W, H], fill=(0, 0, 0, 0))
    gl = im.filter(ImageFilter.GaussianBlur(24)); im = Image.blend(im, ImageChops.screen(im, gl), 0.5)
    d = ImageDraw.Draw(im)
    # a big screen on the wall
    sx, sy = int(W * 0.34 + shift * 200), 120
    d.rounded_rectangle([sx, sy, sx + 640, sy + 360], 18, fill=(16, 22, 56, 255), outline=(90, 110, 190, 255), width=4)
    for k in range(5):
        h = 60 + rnd.randint(0, 200)
        d.rectangle([sx + 50 + k * 110, sy + 330 - h, sx + 120 + k * 110, sy + 330], fill=(accent if k % 2 == 0 else BLUE) + (255,))
    # bokeh
    bk = Image.new("RGBA", (W, H), (0, 0, 0, 0)); bd = ImageDraw.Draw(bk)
    for _ in range(26):
        r = rnd.randint(18, 60); x, y = rnd.randint(0, W), rnd.randint(40, int(H * 0.7))
        bd.ellipse([x - r, y - r, x + r, y + r], fill=(rnd.choice([accent, PINK, BLUE, WHITE]) + (46,)))
    im = Image.alpha_composite(im, bk.filter(ImageFilter.GaussianBlur(5)))
    if blur: im = im.filter(ImageFilter.GaussianBlur(blur))
    return im

def floor_and_desk(im, desk=True, y_desk=0.74):
    d = ImageDraw.Draw(im)
    d.rectangle([0, int(H * 0.72), W, H], fill=(20, 22, 44, 255))
    for i in range(0, W, 120):
        d.line([i, int(H * 0.72), i - 260 + i // 4, H], fill=(34, 38, 72, 255), width=2)
    if desk:
        top = int(H * y_desk)
        d.rounded_rectangle([int(W * 0.08), top, int(W * 0.92), top + 26], 10, fill=(232, 236, 246, 255))
        d.rectangle([int(W * 0.1), top + 26, int(W * 0.9), H], fill=(40, 46, 96, 255))
        d.rectangle([int(W * 0.1), top + 26, int(W * 0.9), top + 34], fill=TEAL + (255,))

def person(im, cx, base, s, skin, hair, shirt, style="short", headset=False, tilt=0):
    """A faceless, stylised seated figure. cx,base = x of the spine and y of the desk edge."""
    d = ImageDraw.Draw(im)
    sh = int(300 * s)
    # shoulders / torso
    d.rounded_rectangle([cx - sh // 2 - 20, base - int(210 * s), cx + sh // 2 + 20, base + int(300 * s)], int(110 * s), fill=shirt + (255,))
    d.polygon([(cx - int(40 * s), base - int(205 * s)), (cx, base - int(130 * s)), (cx + int(40 * s), base - int(205 * s))], fill=lerp(shirt, WHITE, 0.55) + (255,))
    # neck
    d.rounded_rectangle([cx - int(32 * s), base - int(280 * s), cx + int(32 * s), base - int(190 * s)], int(14 * s), fill=lerp(skin, (0, 0, 0), 0.18) + (255,))
    # head
    hx, hy, hw, hh = cx + tilt, base - int(430 * s), int(120 * s), int(150 * s)
    if style == "long":
        d.rounded_rectangle([hx - hw - 24, hy - hh * 0.6, hx - hw + 40, hy + hh + 60 * s], int(30 * s), fill=hair + (255,))
        d.rounded_rectangle([hx + hw - 40, hy - hh * 0.6, hx + hw + 24, hy + hh + 60 * s], int(30 * s), fill=hair + (255,))
    d.ellipse([hx - hw, hy - hh, hx + hw, hy + hh], fill=skin + (255,))
    # soft side shade and highlight so it reads as light from the left
    shade = Image.new("RGBA", im.size, (0, 0, 0, 0)); sd = ImageDraw.Draw(shade)
    sd.ellipse([hx + int(hw * 0.2), hy - hh, hx + hw + 30, hy + hh], fill=(10, 10, 40, 70))
    im.alpha_composite(shade.filter(ImageFilter.GaussianBlur(int(26 * s))))
    d = ImageDraw.Draw(im)
    # hair
    if style == "short":
        d.pieslice([hx - hw - 6, hy - hh - 14, hx + hw + 6, hy + int(hh * 0.35)], 180, 360, fill=hair + (255,))
    elif style == "long":
        d.pieslice([hx - hw - 10, hy - hh - 22, hx + hw + 10, hy + int(hh * 0.5)], 180, 360, fill=hair + (255,))
    elif style == "bald":
        pass
    d.ellipse([hx - hw - 6, hy - 10, hx - hw + 18, hy + 40], fill=lerp(skin, (0, 0, 0), 0.1) + (255,))
    d.ellipse([hx + hw - 18, hy - 10, hx + hw + 6, hy + 40], fill=lerp(skin, (0, 0, 0), 0.1) + (255,))
    if headset:
        d.arc([hx - hw - 12, hy - hh - 8, hx + hw + 12, hy + hh - 40], 200, 340, fill=(30, 30, 40, 255), width=int(12 * s))
        d.line([hx - hw - 4, hy + 10, hx - hw + 30, hy + int(120 * s)], fill=(30, 30, 40, 255), width=int(8 * s))
        d.ellipse([hx - hw + 20, hy + int(112 * s), hx - hw + 54, hy + int(142 * s)], fill=(30, 30, 40, 255))

def vignette(im, strength=0.55):
    v = Image.new("L", (W, H), 0); ImageDraw.Draw(v).ellipse([-W * 0.25, -H * 0.3, W * 1.25, H * 1.3], fill=255)
    v = v.filter(ImageFilter.GaussianBlur(160))
    dark = Image.new("RGBA", (W, H), (4, 6, 18, 255))
    return Image.composite(im, Image.blend(im, dark, strength), v)

def finish(im, seed):
    im = vignette(im.convert("RGBA")).convert("RGB")
    n = Image.effect_noise((W, H), 12).convert("RGB")
    return Image.blend(im, ImageChops.overlay(im, n), 0.08)

def mic(d, x, y, s=1.0):
    d.rounded_rectangle([x - 8 * s, y - 120 * s, x + 8 * s, y], 4, fill=(70, 74, 100, 255))
    d.rounded_rectangle([x - 28 * s, y - 190 * s, x + 28 * s, y - 110 * s], 24 * s, fill=(30, 32, 48, 255), outline=(120, 130, 170, 255), width=3)

def cam_wide():
    im = backdrop(1, 3); floor_and_desk(im)
    person(im, int(W * 0.31), int(H * 0.74), 1.0, SKIN[0], (40, 28, 30), (60, 72, 150), "long", True)
    person(im, int(W * 0.69), int(H * 0.74), 1.0, SKIN[1], (20, 18, 24), (180, 70, 130), "short")
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([int(W * 0.08), int(H * 0.74), int(W * 0.92), int(H * 0.74) + 26], 10, fill=(232, 236, 246, 255))
    mic(d, int(W * 0.40), int(H * 0.74)); mic(d, int(W * 0.60), int(H * 0.74))
    # laptop on the desk
    d.polygon([(int(W * 0.47), int(H * 0.74)), (int(W * 0.53), int(H * 0.74)), (int(W * 0.525), int(H * 0.67)), (int(W * 0.475), int(H * 0.67))], fill=(24, 28, 52, 255))
    return finish(im, 1)

def cam_host():
    im = backdrop(2, 14, TEAL, 0.3)
    d = ImageDraw.Draw(im)
    d.rectangle([0, int(H * 0.86), W, H], fill=(24, 26, 52, 255))
    person(im, int(W * 0.43), int(H * 1.0), 1.55, SKIN[0], (40, 28, 30), (60, 72, 150), "long", True)
    d = ImageDraw.Draw(im); mic(d, int(W * 0.64), int(H * 1.0), 1.6)
    return finish(im, 2)

def cam_guest():
    im = backdrop(3, 14, PINK, 0.6)
    d = ImageDraw.Draw(im)
    d.rectangle([0, int(H * 0.86), W, H], fill=(24, 26, 52, 255))
    person(im, int(W * 0.58), int(H * 1.0), 1.55, SKIN[1], (20, 18, 24), (180, 70, 130), "short", False, -10)
    d = ImageDraw.Draw(im); mic(d, int(W * 0.36), int(H * 1.0), 1.6)
    return finish(im, 3)

def cam_desk():
    im = vgrad(W, H, (210, 216, 232), (150, 160, 192)).convert("RGBA")
    d = ImageDraw.Draw(im)
    for i in range(0, W, 90): d.line([i, 0, i, H], fill=(196, 202, 222, 255), width=1)
    # laptop
    d.rounded_rectangle([520, 250, 1400, 760], 28, fill=(30, 34, 60, 255))
    d.rounded_rectangle([548, 276, 1372, 730], 14, fill=(14, 20, 50, 255))
    for k in range(6):
        h = 80 + (k * 53) % 260
        d.rectangle([620 + k * 118, 700 - h, 700 + k * 118, 700], fill=(TEAL if k % 2 else BLUE) + (255,))
    d.rounded_rectangle([440, 760, 1480, 800], 14, fill=(170, 178, 204, 255))
    # mug, notebook, headphones
    d.ellipse([1560, 640, 1760, 760], fill=(236, 240, 250, 255)); d.rectangle([1580, 560, 1740, 700], fill=PINK + (255,)); d.ellipse([1580, 536, 1740, 590], fill=(120, 40, 80, 255))
    d.rounded_rectangle([140, 480, 470, 860], 16, fill=INDIGO + (255,)); d.line([180, 480, 180, 860], fill=(200, 205, 240, 255), width=6)
    d.arc([1500, 120, 1840, 440], 180, 360, fill=(30, 30, 40, 255), width=22); d.ellipse([1480, 330, 1560, 440], fill=(30, 30, 40, 255)); d.ellipse([1780, 330, 1860, 440], fill=(30, 30, 40, 255))
    mic(d, 300, 400, 1.2)
    sh = Image.new("RGBA", (W, H), (0, 0, 0, 0)); ImageDraw.Draw(sh).rectangle([0, 0, W, H], fill=(0, 0, 0, 0))
    return finish(im, 4)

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
    im = vgrad(W, H, INDIGO, NAVY).convert("RGBA"); d = ImageDraw.Draw(im)
    for i in range(8):
        r = 220 + i * 120; d.ellipse([W * 0.7 - r, H * 0.2 - r, W * 0.7 + r, H * 0.2 + r], outline=lerp(INDIGO, TEAL, i / 8) + (110,), width=3)
    d.rectangle([160, 430, 176, 650], fill=TEAL + (255,))
    d.text((220, 410), "Open Desk", font=font(190), fill=WHITE + (255,))
    d.text((226, 650), "A SAMPLE PRODUCTION", font=font(44, False), fill=(150, 220, 224, 255))
    return finish(im, 5)

def slide():
    im = vgrad(W, H, (248, 249, 253), (226, 230, 244)).convert("RGBA"); d = ImageDraw.Draw(im)
    d.rectangle([0, 0, W, 18], fill=TEAL + (255,))
    d.text((120, 90), "Season overview", font=font(96), fill=NAVY + (255,))
    d.text((124, 220), "Viewers by week, in thousands", font=font(40, False), fill=(90, 100, 140, 255))
    vals = [32, 38, 41, 52, 61, 74, 88]
    for i, v in enumerate(vals):
        x = 160 + i * 160; top = 900 - v * 7
        d.rounded_rectangle([x, top, x + 110, 900], 12, fill=(TEAL if i % 2 == 0 else BLUE) + (255,))
        d.text((x + 14, top - 54), str(v), font=font(40), fill=NAVY + (255,))
    d.line([120, 900, 1320, 900], fill=(140, 150, 190, 255), width=4)
    for i, t in enumerate(["Reach grew every week", "Top show: the interview", "Next: live questions"]):
        d.ellipse([1380, 360 + i * 150, 1412, 392 + i * 150], fill=PINK + (255,)); d.text((1432, 350 + i * 150), t, font=font(40, False), fill=NAVY + (255,), spacing=6)
    return im.convert("RGB")

def make_clip(path):
    """Eight seconds of looping b-roll: a harbour skyline sliding past with moving lights."""
    sky = vgrad(1280, 720, (24, 30, 90), (214, 120, 170))
    wide = Image.new("RGB", (2560, 720))
    wide.paste(sky, (0, 0)); wide.paste(sky, (1280, 0))
    rnd = random.Random(9); d = ImageDraw.Draw(wide)
    for layer, (col, hmin, hmax) in enumerate([((44, 52, 120), 200, 380), ((22, 26, 70), 120, 300)]):
        x = 0
        while x < 1280:
            w = rnd.randint(60, 140); h = rnd.randint(hmin, hmax)
            for off in (0, 1280):
                d.rectangle([x + off, 720 - h, x + w + off, 720], fill=col)
                for wy in range(720 - h + 20, 700, 34):
                    if rnd.random() < 0.45: d.rectangle([x + 14 + off, wy, x + 28 + off, wy + 14], fill=(170, 224, 232))
            x += w + 6
    d.rectangle([0, 640, 2560, 720], fill=(10, 14, 40))
    p = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "1280x720", "-r", "30", "-i", "-",
                          "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "27", "-preset", "slow", "-movflags", "+faststart", "-an", path], stdin=subprocess.PIPE)
    for f in range(240):
        off = int(1280 * f / 240)
        fr = wide.crop((off, 0, off + 1280, 720)).copy(); fd = ImageDraw.Draw(fr)
        bx = int((f * 9) % 1700 - 200); fd.polygon([(bx, 660), (bx + 150, 660), (bx + 120, 690), (bx + 30, 690)], fill=(230, 236, 250)); fd.rectangle([bx + 60, 620, bx + 66, 660], fill=(230, 236, 250))
        p.stdin.write(fr.tobytes())
    p.stdin.close(); p.wait()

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
        if not os.path.exists(f"{o}/cameras/PHOTOS"):  # never draw over the owner's photographs (import.py)
            for n, f in (("wide", cam_wide), ("host", cam_host), ("guest", cam_guest), ("desk", cam_desk)): f().save(f"{o}/cameras/{n}.jpg", quality=88, optimize=True)
        lower_third("Alex", "Host").save(f"{o}/graphics/lower-third.png", optimize=True)
        lower_third("Sam", "Guest", True).save(f"{o}/graphics/name-strap.png", optimize=True)
        logo_bug().save(f"{o}/graphics/logo-bug.png", optimize=True)
        title_card().save(f"{o}/graphics/title-card.jpg", quality=90); slide().save(f"{o}/graphics/slide.jpg", quality=90)
    if "clip" in only: make_clip(f"{o}/media/clip.mp4")
    if "audio" in only:
        babble(f"{o}/media/bed-host.wav", 190, [(730, 1090, 2440), (270, 2290, 3010), (570, 840, 2410), (300, 870, 2240)], 1)
        babble(f"{o}/media/bed-guest.wav", 118, [(660, 1720, 2410), (400, 1920, 2560), (520, 920, 2500), (310, 870, 2250)], 2)
        music(f"{o}/media/bed-music.wav")

if __name__ == "__main__":
    main()
