#!/usr/bin/env python3
"""Microsoft Store: fill a submission for SnapEye Studio (product 9NP76PPPCS87) through the Store submission API.

  msstore.py [--apply] submit --bundle FILE.msixbundle [--commit] [--category NAME]

Dry run unless --apply: checks every local input (nine listings, the Windows screenshots, the package) and prints the plan.

The API is driven through Microsoft's own `msstore` command line tool (v0.4.x, which speaks the Partner Center
submission API), the way Blip, Glint and Haven do. It must be on PATH (or MSSTORE_BIN) and already configured
(`msstore reconfigure --tenantId ... --clientId ... --clientSecret ... --sellerId ...`; the workflow does this).

Flow, in the order that works (the tool's `publish` RECREATES the draft, so it comes first):
  1. `msstore publish BUNDLE -id APP --noCommit`  creates the API draft with the package. A NEW product has no
     published submission, and this still works: the API creates the first draft from nothing.
  2. `msstore submission get APP`                 the draft as JSON.
  3. Patch the draft: the nine listings (description, short description, features, keywords, release notes and
     the screenshots from design/store-art-windows/<locale>/), the package list, the notes for certification and
     the device families. Titles are never touched (the Store only accepts the reserved name).
  4. `msstore submission update APP JSON`, then the zip of package + screenshots goes to the draft's FileUploadUrl.
  5. Only with --commit: `msstore submission publish APP` and a status read. A failed commit prints every reason
     code. Without --commit the script stops at a filled draft and lists what Partner Center still shows as missing.

Traps (learnt on Blip, Glint and Haven):
  * A draft made in Partner Center cannot be edited or deleted by the API: delete it in the portal first.
  * A CommitFailed draft must be deleted before the next try (`msstore submission delete APP`).
  * On a first submission three things exist only in the portal and make the commit fail until filled once:
    Properties (privacy URL, category), Age ratings (IARC) and Pricing ($0, USD picked explicitly).
  * `submission update` takes the whole submission as ONE argument: Linux only (Windows caps a command line).
"""
import argparse
import ast
import json
import os
import struct
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PRODUCT = "9NP76PPPCS87"
NOTES_DIR = ROOT / "design" / "store-notes" / "msstore"
ART_DIR = ROOT / "design" / "store-art-windows"
# Store listing folder -> the Store API's language code.
LOCALES = {"en-US": "en-us", "zh-Hans": "zh-cn", "ja": "ja", "de-DE": "de", "fr-FR": "fr",
           "es-ES": "es", "ko": "ko", "pt-BR": "pt-br", "it": "it"}
SHOT_SIZES = {(1920, 1080), (2560, 1440)}
FILES = ("description", "short", "features", "keywords", "release-notes")
CAPTION_DIR = ROOT / "scripts" / "store-art"


def shot_captions():
    """Screenshot file stem -> {listing folder: caption}: the headlines windows.py draws on each picture, so the Store's
    caption field says the same in each language. Read without importing windows.py, which needs Pillow."""
    tree = ast.parse((CAPTION_DIR / "windows.py").read_text(encoding="utf-8"))
    shots = next(ast.literal_eval(n.value) for n in tree.body
                 if isinstance(n, ast.Assign) and getattr(n.targets[0], "id", "") == "SHOTS")
    words = {}
    for name in ("captions.json", "windows-captions.json"):
        words.update(json.loads((CAPTION_DIR / name).read_text(encoding="utf-8")))
    return {name: words[key] for name, _, key, _ in shots}


def die(msg):
    print(f"error: {msg}", file=sys.stderr)
    raise SystemExit(1)


def png_size(path):
    head = Path(path).read_bytes()[:24]
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        die(f"{path} is not a PNG")
    return struct.unpack(">II", head[16:24])


def lines(path):
    return [x.strip() for x in Path(path).read_text(encoding="utf-8").splitlines() if x.strip()]


def load_inputs(notes=None, art=None, strict=True):
    """Every listing's text and screenshots, or a single error naming everything that is missing."""
    notes, art = notes or NOTES_DIR, art or ART_DIR
    problems, listings = [], {}
    captions = shot_captions()
    for folder, code in LOCALES.items():
        d = Path(notes) / folder
        text = {}
        for name in FILES:
            f = d / f"{name}.txt"
            if not f.is_file():
                problems.append(f"{f}: missing")
                continue
            text[name] = f.read_text(encoding="utf-8").strip()
        shots = sorted((Path(art) / folder).glob("*.png")) if (Path(art) / folder).is_dir() else []
        if not shots:
            problems.append(f"{Path(art) / folder}: no screenshots (PNG, 1920x1080 or 2560x1440)")
        for s in shots:
            if png_size(s) not in SHOT_SIZES:
                problems.append(f"{s}: {png_size(s)[0]}x{png_size(s)[1]} is not 1920x1080 or 2560x1440")
        if text:
            if len(text["short"]) > 100:
                problems.append(f"{d}/short.txt: {len(text['short'])} characters, the Store allows 100")
            kw = lines(d / "keywords.txt")
            if len(kw) > 7 or any(len(k) > 30 for k in kw):
                problems.append(f"{d}/keywords.txt: at most 7 keywords of 30 characters")
            listings[code] = {"text": text, "features": lines(d / "features.txt"), "keywords": kw, "shots": shots,
                              "captions": [captions.get(s.stem, {}).get(folder) or s.stem.split("-", 1)[-1].replace("-", " ") for s in shots]}
    if problems and not strict:
        for p in problems:
            print(f"::warning title=Microsoft Store input::{p}")
    elif problems:
        die("the Store inputs are incomplete:\n  " + "\n  ".join(problems))
    return listings


class Cli:
    def __init__(self, binary):
        self.binary = binary

    def run(self, args, check=True):
        r = subprocess.run([self.binary, *args], capture_output=True, text=True, encoding="utf-8")
        if check and r.returncode != 0:
            die(f"msstore {' '.join(args[:2])} failed ({r.returncode})\n{(r.stdout or '')[-1500:]}\n{(r.stderr or '')[-800:]}")
        return r

    def draft(self, app):
        out = self.run(["submission", "get", app]).stdout
        at = out.find("{")
        if at < 0:
            die(f"submission get returned no JSON:\n{out[:500]}")
        return json.loads(out[at:])


def patch(draft, listings, bundle_name, notes_for_cert, category):
    draft.setdefault("Listings", {})
    en = (draft["Listings"].get("en-us") or {}).get("BaseListing")
    for code, item in listings.items():
        entry = draft["Listings"].setdefault(code, {"BaseListing": json.loads(json.dumps(en)) if en else {}})
        base = entry.setdefault("BaseListing", {})
        old_images = [dict(i, FileStatus="PendingDelete") for i in base.get("Images", []) if i.get("FileStatus") != "PendingUpload"]
        t = item["text"]
        base.update({"Description": t["description"], "ShortDescription": t["short"], "Features": item["features"],
                     "Keywords": item["keywords"], "ReleaseNotes": t["release-notes"]})
        base["Images"] = old_images + [
            {"FileName": f"{code}-{s.name}", "FileStatus": "PendingUpload", "ImageType": "Screenshot",
             "Description": c} for s, c in zip(item["shots"], item["captions"])]
    packages = [dict(p, FileStatus="PendingDelete") for p in draft.get("ApplicationPackages", []) if p.get("FileName") != bundle_name]
    packages.append({"FileName": bundle_name, "FileStatus": "PendingUpload", "MinimumDirectXVersion": "None", "MinimumSystemRam": "None"})
    draft["ApplicationPackages"] = packages
    draft["NotesForCertification"] = notes_for_cert
    draft["AllowTargetFutureDeviceFamilies"] = {"Desktop": True, "Mobile": False, "Xbox": False, "Holographic": False}
    draft["AllowMicrosoftDecideAppAvailabilityToFutureDeviceFamilies"] = False
    if category:
        draft["ApplicationCategory"] = category
    return draft


def missing_in_portal(draft):
    """What Partner Center would still flag, as far as the draft itself shows."""
    out = []
    if draft.get("ApplicationCategory") in (None, "", "NotSet", "None"):
        out.append("Properties: category is not set (and the privacy URL https://wemiller.com/privacy/ must be entered in the portal)")
    pricing = draft.get("Pricing") or {}
    if not pricing.get("PriceId"):
        out.append("Pricing: no price is set (pick $0 and USD explicitly in the portal)")
    out.append("Age ratings: the IARC questionnaire is portal-only on a first submission; check it shows as completed")
    return out


def summary(draft):
    """Every top-level field that is not a listing, short: shows what Partner Center will read (category, pricing, ratings...)."""
    return {k: (json.dumps(v)[:160]) for k, v in sorted(draft.items()) if k not in ("Listings", "FileUploadUrl", "ApplicationPackages", "NotesForCertification")}


def report_failure(cli, app):
    d = cli.draft(app)
    details = d.get("StatusDetails") or {}
    print(f"submission status: {d.get('Status')}", file=sys.stderr)
    for e in details.get("Errors", []):
        print(f"  {e.get('Code')}: {e.get('Details')}", file=sys.stderr)
    for e in details.get("Warnings", []):
        print(f"  (warning) {e.get('Code')}: {e.get('Details')}", file=sys.stderr)
    print("delete the failed draft before the next try: msstore submission delete " + app, file=sys.stderr)


def submit(a):
    app = os.environ.get("MSSTORE_APP_ID", PRODUCT)
    bundle = Path(a.bundle)
    if not bundle.is_file():
        die(f"no such file: {bundle}")
    listings = load_inputs(strict=a.apply)
    cert = (NOTES_DIR / "certification-notes.txt").read_text(encoding="utf-8").strip()
    print(f"ready: {len(listings)} languages, {sum(len(v['shots']) for v in listings.values())} screenshots, package {bundle.name}")
    if not a.apply:
        print("dry run: nothing sent")
        return
    cli = Cli(os.environ.get("MSSTORE_BIN", "msstore"))
    # 1. package into a fresh API draft. The tool may stop at a prompt it cannot show without a terminal; the
    #    draft exists anyway, so only the next read decides.
    #    An API draft that already exists (made earlier with `publish --noCommit`) is REUSED: the portal-only fields
    #    (pricing, age ratings, properties) live on it, and `publish` would recreate it from the last published one.
    existing = cli.run(["submission", "get", app], check=False)
    at = (existing.stdout or "").find("{")
    draft = json.loads(existing.stdout[at:]) if existing.returncode == 0 and at >= 0 else {}
    if draft.get("FileUploadUrl"):
        print("reusing the existing API draft (not recreated)")
    else:
        cli.run(["publish", str(bundle.resolve()), "-id", app, "--noCommit", "-v"], check=False)
        draft = cli.draft(app)
    if not draft.get("FileUploadUrl"):
        die("this draft has no upload address: it was made in Partner Center. Delete it in the portal, then run again.")
    patch(draft, listings, bundle.name, cert, a.category)
    upd = cli.run(["submission", "update", app, json.dumps(draft), "-v"], check=False)
    if upd.returncode != 0:
        die(f"msstore submission update failed ({upd.returncode})\n{(upd.stdout or '')[-2500:]}\n{(upd.stderr or '')[-1000:]}")
    print("draft updated: listings, package list, certification notes")
    # 2. package and screenshots to the draft's blob address.
    work = Path(tempfile.mkdtemp())
    zpath = work / "package.zip"
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_STORED) as z:
        z.write(bundle, bundle.name)
        for code, item in listings.items():
            for s in item["shots"]:
                z.write(s, f"{code}-{s.name}")
    import urllib.request
    req = urllib.request.Request(draft["FileUploadUrl"], data=zpath.read_bytes(), method="PUT",
                                 headers={"x-ms-blob-type": "BlockBlob", "Content-Type": "application/zip"})
    try:
        with urllib.request.urlopen(req) as r:
            code = r.status
    except Exception as e:  # the signed URL is never printed
        die(f"upload failed: {type(e).__name__} {str(e)[:200]}")
    print(f"uploaded {zpath.stat().st_size / 1e6:.1f} MB ({code})")
    after = cli.draft(app)
    print("packages:", json.dumps([[p.get("FileName"), p.get("FileStatus")] for p in after.get("ApplicationPackages", [])]))
    print("languages:", ", ".join(sorted(after.get("Listings", {}))))
    gaps = missing_in_portal(after)
    print("draft fields as the API reports them:")
    for k, v in summary(after).items():
        print(f"  {k} = {v}")
    if not a.commit:
        print("stopped at a filled draft (no --commit). Still missing or to check in Partner Center:")
        for g in gaps:
            print("  - " + g)
        return
    res = cli.run(["submission", "publish", app], check=False)
    if res.returncode != 0:
        print(f"commit failed ({res.returncode}): {(res.stdout or '')[-600:]}", file=sys.stderr)
        report_failure(cli, app)
        raise SystemExit(1)
    state = cli.draft(app).get("Status")
    if state in ("CommitFailed", "PreProcessingFailed"):
        report_failure(cli, app)
        raise SystemExit(1)
    print(f"committed, status {state}")


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--apply", action="store_true")
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("submit")
    s.add_argument("--bundle", required=True)
    s.add_argument("--commit", action="store_true")
    s.add_argument("--category", default=None, help="the API's ApplicationCategory value; left as the draft has it when omitted")
    a = ap.parse_args(argv)
    a.apply = a.apply or ap.parse_args(argv).apply
    submit(a)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
