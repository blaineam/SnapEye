#!/usr/bin/env python3
"""App Store Connect API steps that follow the upload (the upload itself is `xcrun altool` in release.yml).

  asc.py [--apply] testflight --platform ios|macos --build N.RUN --group "Name"   wait for the build, add it to a beta group(s)
                                                                                    (an internal group with access to all builds already has it)
  asc.py [--apply] review     --platform ios|macos --version X.Y.Z --build N.RUN  attach the build and submit for App Review

Dry run unless --apply. Credentials: ASC_KEY_P8 (the .p8 text), ASC_KEY_ID, ASC_ISSUER_ID in the environment.
Bundle id com.blainemiller.snapeye. The record exists ("SnapEye Studio", Apple ID 6842521947, one universal record for
iOS and macOS); ASC_APP_ID overrides it. Never exercised against the live API (needs the owner's key): the request shapes follow Apple's documentation and the owner's rocket tool, and are
unit-tested against a fake server only. Store listing text and screenshots are never touched here (owner decision).
"""
import argparse
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import Client, die, jwt, poll  # noqa: E402

BUNDLE_ID = "com.blainemiller.snapeye"
APP_ID = "6842521947"  # SnapEye Studio, universal iOS + macOS record
BASE = "https://api.appstoreconnect.apple.com"
PLATFORM = {"ios": "IOS", "macos": "MAC_OS"}
NOTES = Path(__file__).resolve().parents[2] / "design" / "store-notes" / "apple-review-notes.txt"


def auth(client):
    if not client.apply:
        return {"Authorization": "Bearer dry-run"}
    key, kid, iss = os.environ.get("ASC_KEY_P8"), os.environ.get("ASC_KEY_ID"), os.environ.get("ASC_ISSUER_ID")
    if not (key and kid and iss):
        die("ASC_KEY_P8, ASC_KEY_ID and ASC_ISSUER_ID must be set")
    now = int(time.time())
    return {"Authorization": "Bearer " + jwt("ES256", key, {"iss": iss, "iat": now, "exp": now + 1100, "aud": "appstoreconnect-v1"}, {"kid": kid})}


def get(client, h, path):
    return client.call("GET", BASE + path, h, placeholder={"data": [{"id": "ID", "attributes": {"processingState": "VALID"}}]})


def app_id(client, h):
    """The pinned record, checked to be the SnapEye bundle id so a wrong id fails before anything is uploaded or attached."""
    want = os.environ.get("ASC_APP_ID") or APP_ID
    d = client.call("GET", f"{BASE}/v1/apps/{want}", h, placeholder={"data": {"id": want, "attributes": {"bundleId": BUNDLE_ID}}})["data"]
    got = d["attributes"].get("bundleId")
    if got != BUNDLE_ID:
        die(f"App Store Connect app {want} has bundle id {got!r}, expected {BUNDLE_ID}")
    return d["id"]


def find_build(client, h, app, platform, build, wait):
    path = f"/v1/builds?filter[app]={app}&filter[version]={build}&filter[preReleaseVersion.platform]={PLATFORM[platform]}&sort=-uploadedDate&limit=1"

    def ready():
        d = get(client, h, path)["data"]
        if d and d[0]["attributes"].get("processingState") == "VALID":
            return d[0]["id"]
        if d and d[0]["attributes"].get("processingState") in ("FAILED", "INVALID"):
            die(f"build {build} failed processing")
        return None
    return poll(ready, f"build {build} to finish processing", timeout=wait, every=30)


INTERNAL_GROUP_422 = "Cannot add internal group to a build"


def testflight(client, a, wait=2400):
    h = auth(client)
    app = app_id(client, h)
    build = find_build(client, h, app, a.platform, a.build, wait)
    # No --group: every internal group of the app (internal testers need no beta review). With --group: those names.
    if a.group:
        groups = []
        for name in a.group:
            found = get(client, h, f"/v1/betaGroups?filter[app]={app}&filter[name]={name}")["data"]
            if not found:
                die(f"no TestFlight group named {name!r}: create it in App Store Connect (owner's testers)")
            groups.append(found[0])
    else:
        groups = get(client, h, f"/v1/betaGroups?filter[app]={app}&filter[isInternalGroup]=true&limit=50")["data"]
        if not groups:
            die("this app has no internal TestFlight group: create one in App Store Connect")
    for g in groups:
        attrs = g.get("attributes") or {}
        name = attrs.get("name") or g["id"]
        internal = attrs.get("isInternalGroup") is True
        # An internal group with access to all builds takes every processed build by itself, and Apple refuses to add one
        # by hand ("Cannot add internal group to a build", 422): nothing to do, and not a failure.
        if internal and attrs.get("hasAccessToAllBuilds") is True:
            print(f"TestFlight group {name!r} is internal with access to all builds: {a.platform} build {a.build} reaches it by itself")
            continue
        try:
            client.call("POST", f"{BASE}/v1/betaGroups/{g['id']}/relationships/builds", h,
                        {"data": [{"type": "builds", "id": build}]}, ok=(200, 204))
        except SystemExit as e:
            # Any other internal group answers the same 422 when it takes builds without being asked; only that exact answer
            # for an internal group is accepted, every other failure still stops the job.
            if internal and INTERNAL_GROUP_422 in str(e.code):
                print(f"TestFlight group {name!r} is internal and takes builds itself (422 \"{INTERNAL_GROUP_422}\"): {a.platform} build {a.build}")
                continue
            raise


EDITABLE = ("PREPARE_FOR_SUBMISSION", "DEVELOPER_REJECTED", "REJECTED", "METADATA_REJECTED", "INVALID_BINARY")
SUBMITTED = ("WAITING_FOR_REVIEW", "IN_REVIEW", "PENDING_DEVELOPER_RELEASE", "PENDING_APPLE_RELEASE", "READY_FOR_SALE", "PROCESSING_FOR_APP_STORE", "READY_FOR_DISTRIBUTION")


def review(client, a, wait=2400):
    h = auth(client)
    app = app_id(client, h)
    plat = PLATFORM[a.platform]
    vers = get(client, h, f"/v1/apps/{app}/appStoreVersions?filter[versionString]={a.version}&filter[platform]={plat}")["data"]
    if vers and vers[0].get("attributes", {}).get("appStoreState") in SUBMITTED:
        print(f"{plat} {a.version} is already {vers[0]['attributes']['appStoreState']}: nothing to submit")
        return
    build = find_build(client, h, app, a.platform, a.build, wait)
    if vers:
        vid = vers[0]["id"]
    else:
        vid = client.call("POST", f"{BASE}/v1/appStoreVersions", h, {"data": {"type": "appStoreVersions",
            "attributes": {"platform": plat, "versionString": a.version, "releaseType": "MANUAL"},
            "relationships": {"app": {"data": {"type": "apps", "id": app}}}}}, placeholder={"data": {"id": "VERSION"}})["data"]["id"]
    # The listing text and the screenshots are made by rocket and left alone here; a version with none is not submitted.
    locs = client.call("GET", f"{BASE}/v1/appStoreVersions/{vid}/appStoreVersionLocalizations?limit=50", h, placeholder={"data": [{"id": "L"}]}).get("data") or []
    if not locs:
        die(f"{plat} {a.version} has no store listing: run `rocket meta SnapEye --locale all` first")
    # App Store Connect defaults a new version to "sign-in required" and then refuses the submission (409) until a demo
    # account is given. SnapEye has no accounts: say so, unless a demo account was configured.
    rd = client.call("GET", f"{BASE}/v1/appStoreVersions/{vid}/appStoreReviewDetail", h, placeholder={"data": {"id": "RD", "attributes": {}}}).get("data")
    if not rd:
        die(f"{plat} {a.version} has no review details (contact name, phone, email): run `rocket meta SnapEye` first")
    attrs = {}
    if not rd.get("attributes", {}).get("demoAccountName") and rd.get("attributes", {}).get("demoAccountRequired") is not False:
        attrs["demoAccountRequired"] = False
    # The notes for App Review (what the app is for, how to reach each feature, every network host) live in git.
    notes = NOTES.read_text(encoding="utf-8").strip() if NOTES.exists() else ""
    if len(notes) > 4000:
        die(f"{NOTES.name} is {len(notes)} characters; App Store Connect keeps 4000")
    if notes and rd.get("attributes", {}).get("notes") != notes:
        attrs["notes"] = notes
    if attrs:
        client.call("PATCH", f"{BASE}/v1/appStoreReviewDetails/{rd['id']}", h,
                    {"data": {"type": "appStoreReviewDetails", "id": rd["id"], "attributes": attrs}})
    client.call("PATCH", f"{BASE}/v1/appStoreVersions/{vid}/relationships/build", h, {"data": {"type": "builds", "id": build}}, ok=(200, 204))
    # An open submission (left by an earlier try) is reused; a second one cannot be opened. A submission Apple returned with
    # issues (UNRESOLVED_ISSUES: the version was rejected, e.g. Guideline 2.1 Information Needed) is the one the Resolution
    # Center's "Resubmit to App Review" continues: its rejected items are marked resolved, then it is submitted again with
    # the new build attached to the same version.
    open_subs = get(client, h, f"/v1/reviewSubmissions?filter[app]={app}&filter[platform]={plat}&filter[state]=READY_FOR_REVIEW,UNRESOLVED_ISSUES")["data"]
    open_subs.sort(key=lambda x: (x.get("attributes") or {}).get("state") != "READY_FOR_REVIEW")
    returned = bool(open_subs) and (open_subs[0].get("attributes") or {}).get("state") == "UNRESOLVED_ISSUES"
    if open_subs:
        sub = open_subs[0]["id"]
    else:
        sub = client.call("POST", f"{BASE}/v1/reviewSubmissions", h, {"data": {"type": "reviewSubmissions", "attributes": {"platform": plat},
            "relationships": {"app": {"data": {"type": "apps", "id": app}}}}}, placeholder={"data": {"id": "SUB"}})["data"]["id"]
    items = client.call("GET", f"{BASE}/v1/reviewSubmissions/{sub}/items", h, placeholder={"data": []}).get("data") or []
    if returned:
        for it in items:
            if (it.get("attributes") or {}).get("resolved") is not True:
                client.call("PATCH", f"{BASE}/v1/reviewSubmissionItems/{it['id']}", h,
                            {"data": {"type": "reviewSubmissionItems", "id": it["id"], "attributes": {"resolved": True}}})
    if not items:
        client.call("POST", f"{BASE}/v1/reviewSubmissionItems", h, {"data": {"type": "reviewSubmissionItems",
            "relationships": {"reviewSubmission": {"data": {"type": "reviewSubmissions", "id": sub}},
                              "appStoreVersion": {"data": {"type": "appStoreVersions", "id": vid}}}}})
    client.call("PATCH", f"{BASE}/v1/reviewSubmissions/{sub}", h, {"data": {"type": "reviewSubmissions", "id": sub, "attributes": {"submitted": True}}})
    state = client.call("GET", f"{BASE}/v1/reviewSubmissions/{sub}", h, placeholder={"data": {"attributes": {"state": "WAITING_FOR_REVIEW"}}}).get("data", {}).get("attributes", {}).get("state")
    print(f"{plat} {a.version} build {a.build}: submitted for App Review, state {state}")


def main(argv, client=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--apply", action="store_true")
    sub = ap.add_subparsers(dest="cmd", required=True)
    t = sub.add_parser("testflight")
    r = sub.add_parser("review")
    for s in (t, r):
        s.add_argument("--platform", choices=list(PLATFORM), required=True)
        s.add_argument("--build", required=True)
    t.add_argument("--group", action="append", help="group name, repeatable; default: all internal groups")
    r.add_argument("--version", required=True)
    a = ap.parse_args(argv)
    client = client or Client(a.apply)
    (testflight if a.cmd == "testflight" else review)(client, a)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
