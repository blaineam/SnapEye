#!/usr/bin/env python3
"""Microsoft Store submission API: create a submission for SnapEye Studio (product 9NP76PPPCS87) from the bundle.

  msstore.py [--apply] submit --bundle FILE.msixbundle [--commit]

Dry run unless --apply. Credentials: MSSTORE_TENANT_ID, MSSTORE_CLIENT_ID, MSSTORE_CLIENT_SECRET (an Entra app
added to Partner Center's "Microsoft Store submission API" users), product id from MSSTORE_APP_ID or 9NP76PPPCS87.

What the API can do: delete a pending submission, create a new one (a copy of the last published one, packages and
listings carried over), swap the package list, upload a zip to the submission's blob URL, commit, and poll its
status. What it cannot do: the FIRST submission of a product must be created in Partner Center by hand (the API
clones the last published submission; a new product has none), and pricing, age rating, and listing copy are never
touched here. Lessons from Haven (the owner's other app): a commit can fail on pricing leftovers from the previous
submission (an expired sale blocked every API commit for weeks), a failed submission must be deleted before the next
try, and the portal's own Submit button commits the portal's copy of the draft and ignores what the API staged, so
never mix the two on one draft. Without --commit the package is staged and left for the owner to submit in Partner
Center. Not exercised against the live API (no published submission exists yet); tested against a fake server.
"""
import argparse
import io
import json
import os
import sys
import zipfile
from pathlib import Path
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import Client, die, poll  # noqa: E402

PRODUCT = "9NP76PPPCS87"
API = "https://manage.devcenter.microsoft.com/v1.0/my/applications"


def token(client):
    if not client.apply:
        return "dry-run"
    t, c, s = (os.environ.get(k) for k in ("MSSTORE_TENANT_ID", "MSSTORE_CLIENT_ID", "MSSTORE_CLIENT_SECRET"))
    if not (t and c and s):
        die("MSSTORE_TENANT_ID, MSSTORE_CLIENT_ID and MSSTORE_CLIENT_SECRET must be set")
    body = f"grant_type=client_credentials&client_id={quote(c)}&client_secret={quote(s)}&resource=https%3A%2F%2Fmanage.devcenter.microsoft.com"
    r = client.call("POST", f"https://login.microsoftonline.com/{t}/oauth2/token", {"Content-Type": "application/x-www-form-urlencoded"}, body.encode())
    return r["access_token"]


def zip_bundle(path):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_STORED) as z:
        z.write(path, Path(path).name)
    return buf.getvalue()


def submit(client, a):
    app = os.environ.get("MSSTORE_APP_ID", PRODUCT)
    h = {"Authorization": f"Bearer {token(client)}"}
    info = client.call("GET", f"{API}/{app}", h, placeholder={"pendingApplicationSubmission": None})
    pending = info.get("pendingApplicationSubmission")
    if pending:
        die(f"submission {pending['id']} is already pending: finish or delete it in Partner Center first, the pipeline will not guess")
    sub = client.call("POST", f"{API}/{app}/submissions", h, None,
                      placeholder={"id": "SUB", "fileUploadUrl": "https://example.invalid/blob", "applicationPackages": []})
    sid = sub["id"]
    try:
        pkgs = [dict(p, fileStatus="PendingDelete") for p in sub.get("applicationPackages", [])]
        pkgs.append({"fileName": Path(a.bundle).name, "fileStatus": "PendingUpload", "minimumDirectXVersion": "None", "minimumSystemRam": "None"})
        sub["applicationPackages"] = pkgs
        client.call("PUT", f"{API}/{app}/submissions/{sid}", h, sub)
        client.call("PUT", sub["fileUploadUrl"], {"x-ms-blob-type": "BlockBlob"}, zip_bundle(a.bundle) if client.apply else b"")
        if not a.commit:
            print(f"staged submission {sid}; open Partner Center to review and submit it (no --commit)")
            return
        client.call("POST", f"{API}/{app}/submissions/{sid}/commit", h, None, ok=(200, 202))

        def done():
            st = client.call("GET", f"{API}/{app}/submissions/{sid}/status", h, placeholder={"status": "CommitDone"})
            if st["status"] in ("CommitFailed", "PreProcessingFailed", "CertificationFailed"):
                die(f"submission {sid}: {st['status']} {json.dumps(st.get('statusDetails'))[:500]}")
            return st["status"] in ("CommitDone", "PreProcessing", "Certification", "Publishing", "Published")
        poll(done, "the Store to accept the commit", timeout=1800, every=20)
    except SystemExit:
        if client.apply:
            print(f"failed: delete submission {sid} before retrying (Partner Center or DELETE {API}/{app}/submissions/{sid})", file=sys.stderr)
        raise


def main(argv, client=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--apply", action="store_true")
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("submit")
    s.add_argument("--bundle", required=True)
    s.add_argument("--commit", action="store_true")
    a = ap.parse_args(argv)
    client = client or Client(a.apply)
    submit(client, a)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
