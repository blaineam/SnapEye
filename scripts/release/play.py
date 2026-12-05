#!/usr/bin/env python3
"""Google Play Publishing API: upload the AAB to a testing track, and promote a version code to production.

  play.py beta    --aab FILE --version-code N [--track-id ID] [--status draft|completed] [--notes FILE] [--apply]
  play.py promote --version-code N [--fraction 0.2] [--track production] [--apply]

Dry run unless --apply. Credentials: GOOGLE_PLAY_SERVICE_ACCOUNT_JSON (the JSON key's contents) in the environment.
The service account needs "Release to testing tracks" (beta) and "Release to production" (promote) in Play Console.
Defaults are SnapEye's: package com.blainemiller.snapeye and the closed-testing track "SnapEye Beta"
(track id 4697760218920853307). A brand-new app can only take `draft` releases until its first review passes.
"""
import argparse
import json
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import Client, die, jwt  # noqa: E402

PACKAGE = "com.blainemiller.snapeye"
BETA_TRACK_ID = "4697760218920853307"
API = "https://androidpublisher.googleapis.com/androidpublisher/v3/applications"
UPLOAD = "https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications"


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


def beta(client, a):
    tok = token(client)
    h, eid = edit(client, tok, a.package)
    code = a.version_code
    if a.aab:
        data = Path(a.aab).read_bytes() if client.apply else b""
        up = client.call("POST", f"{UPLOAD}/{a.package}/edits/{eid}/bundles?uploadType=media",
                         {**h, "Content-Type": "application/octet-stream"}, data, placeholder={"versionCode": code})
        if client.apply and int(up["versionCode"]) != code:
            die(f"Play stored version code {up['versionCode']}, expected {code}")
    release = {"name": a.name or f"{code}", "status": a.status, "versionCodes": [str(code)]}
    if a.notes:
        release["releaseNotes"] = [{"language": "en-US", "text": Path(a.notes).read_text(encoding="utf-8")[:500]}]
    client.call("PUT", f"{API}/{a.package}/edits/{eid}/tracks/{a.track_id}", h, {"track": a.track_id, "releases": [release]})
    client.call("POST", f"{API}/{a.package}/edits/{eid}:commit", h, None)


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
    b.add_argument("--track-id", default=BETA_TRACK_ID)
    b.add_argument("--status", choices=["draft", "completed"], default="draft")
    b.add_argument("--notes")
    b.add_argument("--name")
    p = sub.add_parser("promote")
    p.add_argument("--version-code", type=int, required=True)
    p.add_argument("--track", default="production")
    p.add_argument("--fraction", type=float, default=0.2)
    p.add_argument("--name")
    a = ap.parse_args(argv)
    client = client or Client(a.apply)
    (beta if a.cmd == "beta" else promote)(client, a)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
