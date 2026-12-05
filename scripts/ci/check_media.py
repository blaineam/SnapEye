"""Check a recorded video with ffprobe and ffmpeg. Exits non-zero, saying why, if it is wrong.

  check_media.py FILE [--frames MIN-MAX] [--audio N] [--seconds S] [--loud 0,1] [--quiet 1]
                      [--sync SECONDS] [--size WxH]
"""
import argparse
import json
import re
import subprocess
import sys


def probe(path):
    r = subprocess.run(
        ["ffprobe", "-v", "error", "-count_frames", "-show_entries",
         "stream=codec_type,codec_name,width,height,start_time,duration,nb_read_frames",
         "-show_entries", "format=duration", "-of", "json", path],
        capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"FAIL: ffprobe could not read {path} (exit {r.returncode}): {r.stderr.strip()}")
    return json.loads(r.stdout)


def mean_volume(path, index):
    err = subprocess.run(
        ["ffmpeg", "-nostats", "-i", path, "-map", f"0:a:{index}", "-af", "volumedetect",
         "-f", "null", "-"], capture_output=True, text=True).stderr
    m = re.search(r"mean_volume: (-?[\d.]+|-inf) dB", err)
    if not m or m.group(1) == "-inf":
        return -999.0
    return float(m.group(1))


def hiss_window(path, start, length):
    """The same measure over one stretch, to show how the level moves through a recording."""
    err = subprocess.run(
        ["ffmpeg", "-nostats", "-ss", str(start), "-t", str(length), "-i", path, "-af",
         "highpass=f=4000,volumedetect", "-f", "null", "-"], capture_output=True, text=True).stderr
    m = re.search(r"mean_volume: (-?[\d.]+|-inf) dB", err)
    return "-inf" if not m else m.group(1)


def hiss(path, index, skip=0.0):
    """Mean volume of everything above 4 kHz: the hiss under a low tone. The first `skip` seconds
    are left out: the clean-up learns the room's noise before it can take it away."""
    err = subprocess.run(
        ["ffmpeg", "-nostats", "-ss", str(skip), "-i", path, "-map", f"0:a:{index}", "-af",
         "highpass=f=4000,volumedetect", "-f", "null", "-"], capture_output=True, text=True).stderr
    m = re.search(r"mean_volume: (-?[\d.]+|-inf) dB", err)
    return -999.0 if not m or m.group(1) == "-inf" else float(m.group(1))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("file")
    p.add_argument("--frames")
    p.add_argument("--audio", type=int)
    p.add_argument("--seconds", type=float)
    p.add_argument("--loud", default="")
    p.add_argument("--quiet", default="")
    p.add_argument("--sync", type=float)
    p.add_argument("--hiss-below-file", help="a recording of the same sound without the clean-up")
    p.add_argument("--hiss-skip", type=float, default=0.0, help="seconds of learning time to leave out")
    p.add_argument("--hiss-by", type=float, default=6.0, help="how many dB quieter above 4 kHz")
    p.add_argument("--size")
    a = p.parse_args()

    info = probe(a.file)
    video = [s for s in info["streams"] if s["codec_type"] == "video"]
    audio = [s for s in info["streams"] if s["codec_type"] == "audio"]
    print(json.dumps(info["streams"], indent=1))
    bad = []
    if len(video) != 1 or video[0]["codec_name"] != "h264":
        bad.append(f"expected one h264 video stream, got {[v['codec_name'] for v in video]}")
    else:
        v = video[0]
        if a.frames:
            lo, hi = map(int, a.frames.split("-"))
            n = int(v["nb_read_frames"])
            if not lo <= n <= hi:
                bad.append(f"{n} video frames, wanted {lo}-{hi}")
        if a.size and f"{v['width']}x{v['height']}" != a.size:
            bad.append(f"size {v['width']}x{v['height']}, wanted {a.size}")
        if a.seconds is not None:
            d = float(info["format"]["duration"])
            if abs(d - a.seconds) > 1.5:
                bad.append(f"lasts {d:.2f}s, wanted about {a.seconds}s")
    if a.audio is not None and len(audio) != a.audio:
        bad.append(f"{len(audio)} audio streams, wanted {a.audio}")
    for i in [int(x) for x in a.loud.split(",") if x]:
        vol = mean_volume(a.file, i)
        print(f"audio {i}: mean volume {vol} dB")
        if vol < -40:
            bad.append(f"audio {i} is silent ({vol} dB), wanted sound")
    for i in [int(x) for x in a.quiet.split(",") if x]:
        vol = mean_volume(a.file, i)
        print(f"audio {i}: mean volume {vol} dB")
        if vol > -60:
            bad.append(f"audio {i} has sound ({vol} dB), wanted silence")
    if a.hiss_below_file:
        ours, theirs = hiss(a.file, 0, a.hiss_skip), hiss(a.hiss_below_file, 0, a.hiss_skip)
        print(f"hiss above 4 kHz: {ours} dB cleaned, {theirs} dB plain")
        # second by second (cleaned / plain), so a failure shows when the level was lost
        trace = [f"{hiss_window(a.file, t, 1)}/{hiss_window(a.hiss_below_file, t, 1)}" for t in range(int(a.seconds or 10))]
        print("hiss per second (cleaned/plain):", " ".join(trace))
        if ours > theirs - a.hiss_by:
            bad.append(f"hiss only {theirs - ours:.1f} dB lower, wanted {a.hiss_by}")
    if a.sync is not None and video and audio:
        v, au = video[0], audio[0]
        start = abs(float(v.get("start_time", 0)) - float(au.get("start_time", 0)))
        end = abs(float(v.get("duration", 0)) - float(au.get("duration", 0)))
        print(f"A/V start offset {start:.3f}s, length difference {end:.3f}s")
        if start > a.sync or end > a.sync * 2:
            bad.append(f"audio and video drift apart (start {start:.3f}s, length {end:.3f}s)")
    if bad:
        print("FAIL: " + "; ".join(bad))
        sys.exit(1)
    print("ok")


main()
