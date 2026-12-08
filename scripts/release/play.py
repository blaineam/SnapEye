#!/usr/bin/env python3
"""Google Play Publishing API: upload the AAB to a testing track, and promote a version code to production.

  play.py tracks  [--apply]                      list the app's tracks as the API names them (read only)
  play.py beta    --aab FILE --version-code N [--track NAME] [--status draft|completed] [--notes FILE] [--listings] [--apply]
  play.py promote --version-code N [--fraction 0.2] [--track production] [--apply]

Dry run unless --apply. Credentials: GOOGLE_PLAY_SERVICE_ACCOUNT_JSON (the JSON key's contents) in the environment.
The service account needs "Release to testing tracks" (beta) and "Release to production" (promote) in Play Console.
With --listings the same edit also writes the store listing in nine languages (title, short and full description from
design/store-notes/play/<locale>/, release notes from each whats-new.txt) and the images from design/store-art-play/<locale>/
(phone, 7-inch and 10-inch screenshots, the feature graphic) plus the icon android/store/play-icon-512.png, then reads the
listings and the track back. The track is the CLOSED testing track "SnapEye Beta": on a personal developer account production
needs a closed test with at least 12 opted-in testers for 14 days first.
Defaults are SnapEye's: package com.blainemiller.snapeye and the closed-testing track "SnapEye Beta". The API names a custom
closed track by its name; the number in the Play Console address (4697760218920853307) is NOT an API track id ("Track not
found", the first live run). The track is looked up in the edit's own track list before anything is uploaded, so a wrong name
stops the run at once and says which names exist. A brand-new app can only take `draft` releases until its first review passes.
"""
import argparse
import json
import os
import sys
import time
import urllib.parse
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import Client, die, jwt  # noqa: E402

PACKAGE = "com.blainemiller.snapeye"
BETA_TRACK = "SnapEye Beta"   # the closed testing track's name; its Play Console number is not accepted by the API
API = "https://androidpublisher.googleapis.com/androidpublisher/v3/applications"
UPLOAD = "https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications"


ROOT = Path(__file__).resolve().parents[2]
# folder under design/store-notes/play and design/store-art-play -> Play language code
LANGS = {"en-US": "en-US", "zh-Hans": "zh-CN", "ja": "ja-JP", "de-DE": "de-DE", "fr-FR": "fr-FR",
         "es-ES": "es-ES", "ko": "ko-KR", "pt-BR": "pt-BR", "it": "it-IT"}
IMAGE_TYPES = {"phone": "phoneScreenshots", "tablet7": "sevenInchScreenshots", "tablet10": "tenInchScreenshots"}
LIMITS = {"title": 30, "short": 80, "full": 4000, "whats-new": 500}


def load_listings(notes=None, art=None, icon=None):
    """Every locale's text and images, or one error naming everything that is missing or over a Play limit."""
    notes, art, icon = Path(notes or ROOT / "design/store-notes/play"), Path(art or ROOT / "design/store-art-play"), Path(icon or ROOT / "android/store/play-icon-512.png")
    problems, out = [], {}
    if not icon.is_file():
        problems.append(f"{icon}: missing")
    for folder, lang in LANGS.items():
        item = {"images": {}}
        for name in LIMITS:
            f = notes / folder / f"{name}.txt"
            if not f.is_file():
                problems.append(f"{f}: missing")
                continue
            text = f.read_text(encoding="utf-8").strip()
            if len(text) > LIMITS[name]:
                problems.append(f"{f}: {len(text)} characters, Play allows {LIMITS[name]}")
            item[name] = text
        for kind, play_type in IMAGE_TYPES.items():
            files = sorted((art / folder / kind).glob("*.png"))
            if kind == "phone" and len(files) < 2:
                problems.append(f"{art / folder / kind}: Play needs at least 2 phone screenshots")
            item["images"][play_type] = files[:8]
        fg = art / folder / "feature-graphic.png"
        if not fg.is_file():
            problems.append(f"{fg}: missing")
        item["feature"], item["icon"] = fg, icon
        out[lang] = item
    if problems:
        die("the Play listing is incomplete:\n  " + "\n  ".join(problems))
    return out


def write_listings(client, h, package, eid, listings):
    for lang, item in listings.items():
        client.call("PUT", f"{API}/{package}/edits/{eid}/listings/{lang}", h,
                    {"language": lang, "title": item["title"], "shortDescription": item["short"], "fullDescription": item["full"]})
        for play_type, files in item["images"].items():
            client.call("DELETE", f"{API}/{package}/edits/{eid}/listings/{lang}/{play_type}", h, None, ok=(200, 204))
            for f in files:
                client.call("POST", f"{UPLOAD}/{package}/edits/{eid}/listings/{lang}/{play_type}?uploadType=media",
                            {**h, "Content-Type": "image/png"}, f.read_bytes() if client.apply else b"")
        for play_type, f in (("featureGraphic", item["feature"]), ("icon", item["icon"])):
            client.call("DELETE", f"{API}/{package}/edits/{eid}/listings/{lang}/{play_type}", h, None, ok=(200, 204))
            client.call("POST", f"{UPLOAD}/{package}/edits/{eid}/listings/{lang}/{play_type}?uploadType=media",
                        {**h, "Content-Type": "image/png"}, f.read_bytes() if client.apply else b"")


def token(client):
    raw = os.environ.get("GOOGLE_PLAY_SERVICE_ACCOUNT_JSON", "")
    if not client.apply:
        return "dry-run-token"
    if not raw:
        die("GOOGLE_PLAY_SERVICE_ACCOUNT_JSON is not set")
    sa = json.loads(raw)
    now = int(time.time())
    assertion = jwt("RS256", sa["private_key"], {
        "iss": sa["client_email"], "scope": "https://www.googleapis.com/auth/androidpublisher",
        "aud": "https://oauth2.googleapis.com/token", "iat": now, "exp": now + 3000})
    r = client.call("POST", "https://oauth2.googleapis.com/token", {"Content-Type": "application/x-www-form-urlencoded"},
                    ("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion=" + assertion).encode())
    return r["access_token"]


def edit(client, tok, package):
    h = {"Authorization": f"Bearer {tok}"}
    eid = client.call("POST", f"{API}/{package}/edits", h, {}, placeholder={"id": "EDIT"})["id"]
    return h, eid


def track_url(package, eid, track):
    return f"{API}/{package}/edits/{eid}/tracks/{urllib.parse.quote(track, safe='')}"


def edit_tracks(client, h, package, eid, wanted=None):
    """The edit's tracks (the names the API accepts). In a dry run the wanted name stands in."""
    got = client.call("GET", f"{API}/{package}/edits/{eid}/tracks", h, placeholder={"tracks": [{"track": wanted or BETA_TRACK, "releases": []}]}).get("tracks") or []
    return got


def resolve_track(client, h, package, eid, wanted):
    """Refuse a track name the API does not list, before a single byte is uploaded."""
    names = [t.get("track") for t in edit_tracks(client, h, package, eid, wanted)]
    if wanted not in names:
        die(f"Google Play has no track named {wanted!r} for {package}; the API lists: {names}. Pass the right one with --track.")
    return wanted


def tracks(client, a):
    """Read only: what Play calls each track and what is on it. The edit is deleted, nothing is changed."""
    tok = token(client)
    h, eid = edit(client, tok, a.package)
    for t in edit_tracks(client, h, a.package, eid):
        print(f"track {t.get('track')!r}: " + json.dumps([[r.get("name"), r.get("status"), r.get("versionCodes")] for r in t.get("releases", [])]))
    client.call("DELETE", f"{API}/{a.package}/edits/{eid}", h, None, ok=(200, 204))


def beta(client, a):
    listings = load_listings() if a.listings else None
    tok = token(client)
    h, eid = edit(client, tok, a.package)
    track = resolve_track(client, h, a.package, eid, a.track)
    code = a.version_code
    if listings:
        write_listings(client, h, a.package, eid, listings)
    if a.aab:
        # A bundle Play already holds under this version code is not uploaded again (Play refuses a second one).
        held = client.call("GET", f"{API}/{a.package}/edits/{eid}/bundles", h, placeholder={"bundles": []}).get("bundles") or []
        if any(int(b.get("versionCode", -1)) == code for b in held):
            print(f"Play already holds a bundle with version code {code}: not uploaded again")
        else:
            data = Path(a.aab).read_bytes() if client.apply else b""
            up = client.call("POST", f"{UPLOAD}/{a.package}/edits/{eid}/bundles?uploadType=media",
                             {**h, "Content-Type": "application/octet-stream"}, data, placeholder={"versionCode": code})
            if client.apply and int(up["versionCode"]) != code:
                die(f"Play stored version code {up['versionCode']}, expected {code}")
    release = {"name": a.name or f"{code}", "status": a.status, "versionCodes": [str(code)]}
    if listings:
        release["releaseNotes"] = [{"language": lang, "text": item["whats-new"]} for lang, item in listings.items()]
    elif a.notes:
        release["releaseNotes"] = [{"language": "en-US", "text": Path(a.notes).read_text(encoding="utf-8")[:500]}]
    client.call("PUT", track_url(a.package, eid, track), h, {"track": track, "releases": [release]})
    if listings and client.apply:
        got = client.call("GET", f"{API}/{a.package}/edits/{eid}/listings", h).get("listings", [])
        want = sorted(listings)
        if sorted(x.get("language") for x in got) != want:
            die(f"Play holds listings for {sorted(x.get('language') for x in got)}, expected {want}")
    client.call("POST", f"{API}/{a.package}/edits/{eid}:commit", h, None)
    if client.apply:
        got = client.call("GET", f"{API}/{a.package}/tracks/{urllib.parse.quote(track, safe='')}", h).get("releases", [])
        print(f"Play track {track!r} (closed testing): " + json.dumps([[r.get("name"), r.get("status"), r.get("versionCodes")] for r in got])
              + (f"; {len(listings)} listings with images" if listings else ""))


def promote(client, a):
    tok = token(client)
    h, eid = edit(client, tok, a.package)
    release = {"name": a.name or f"{a.version_code}", "versionCodes": [str(a.version_code)]}
    if a.fraction and a.fraction < 1:
        release.update(status="inProgress", userFraction=a.fraction)
    else:
        release["status"] = "completed"
    client.call("PUT", f"{API}/{a.package}/edits/{eid}/tracks/{a.track}", h, {"track": a.track, "releases": [release]})
    client.call("POST", f"{API}/{a.package}/edits/{eid}:commit", h, None)


def main(argv, client=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--apply", action="store_true")
    ap.add_argument("--package", default=PACKAGE)
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("beta")
    b.add_argument("--aab")
    b.add_argument("--version-code", type=int, required=True)
    b.add_argument("--track", "--track-id", dest="track", default=BETA_TRACK, help="the closed track's name as the API lists it (play.py tracks)")
    b.add_argument("--status", choices=["draft", "completed"], default="draft")
    b.add_argument("--notes")
    b.add_argument("--listings", action="store_true", help="also write the nine-language listing and images in the same edit")
    b.add_argument("--name")
    sub.add_parser("tracks")
    p = sub.add_parser("promote")
    p.add_argument("--version-code", type=int, required=True)
    p.add_argument("--track", default="production")
    p.add_argument("--fraction", type=float, default=0.2)
    p.add_argument("--name")
    a = ap.parse_args(argv)
    client = client or Client(a.apply)
    {"beta": beta, "promote": promote, "tracks": tracks}[a.cmd](client, a)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
