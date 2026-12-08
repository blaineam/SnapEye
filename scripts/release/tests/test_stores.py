import base64
import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import asc  # noqa: E402
import common  # noqa: E402
import play  # noqa: E402


def keypair(kind):
    d = tempfile.mkdtemp()
    if kind == "ec":
        subprocess.run(["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", f"{d}/k.pem"], check=True, capture_output=True)
        subprocess.run(["openssl", "pkcs8", "-topk8", "-nocrypt", "-in", f"{d}/k.pem", "-out", f"{d}/p8.pem"], check=True, capture_output=True)
        return Path(f"{d}/p8.pem").read_text(), d
    subprocess.run(["openssl", "genrsa", "-out", f"{d}/k.pem", "2048"], check=True, capture_output=True)
    return Path(f"{d}/k.pem").read_text(), d


class Recorder:
    """Fake server: records requests, answers from a table keyed by (method, url-substring)."""
    def __init__(self, answers):
        self.answers, self.seen = answers, []

    def __call__(self, method, url, headers, body):
        self.seen.append((method, url, body))
        best = None
        for (m, frag), ans in self.answers.items():
            if m == method and frag in url and (best is None or len(frag) > len(best[0])):
                best = (frag, ans)
        return best[1] if best else (200, {})

    def methods(self):
        return [(m, u.split("?")[0].rsplit("/", 1)[-1]) for m, u, _ in self.seen]


class Tokens(unittest.TestCase):
    def test_rs256_verifies_with_openssl(self):
        pem, d = keypair("rsa")
        tok = common.jwt("RS256", pem, {"a": 1})
        h, c, s = tok.split(".")
        sig = base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))
        Path(f"{d}/sig").write_bytes(sig)
        Path(f"{d}/msg").write_text(f"{h}.{c}")
        subprocess.run(["openssl", "rsa", "-in", f"{d}/k.pem", "-pubout", "-out", f"{d}/pub.pem"], check=True, capture_output=True)
        r = subprocess.run(["openssl", "dgst", "-sha256", "-verify", f"{d}/pub.pem", "-signature", f"{d}/sig", f"{d}/msg"], capture_output=True, text=True)
        self.assertIn("Verified OK", r.stdout)

    def test_es256_is_raw_64_bytes_with_kid(self):
        pem, _ = keypair("ec")
        tok = common.jwt("ES256", pem, {"iss": "x"}, {"kid": "KID"})
        h, c, s = tok.split(".")
        self.assertEqual(len(base64.urlsafe_b64decode(s + "=" * (-len(s) % 4))), 64)
        self.assertEqual(json.loads(base64.urlsafe_b64decode(h + "==="))["kid"], "KID")

    def test_der_to_raw_pads_short_integers(self):
        der = bytes([0x30, 0x08, 0x02, 0x02, 0x00, 0x80, 0x02, 0x02, 0x01, 0x02])
        raw = common.der_to_raw(der)
        self.assertEqual(raw[:32], b"\x00" * 31 + b"\x80")
        self.assertEqual(raw[32:], b"\x00" * 30 + b"\x01\x02")


class Play(unittest.TestCase):
    def test_dry_run_sends_nothing_and_prints_the_plan(self):
        calls = []
        c = common.Client(False, transport=lambda *a: calls.append(a) or (500, {}), log=lambda *_: None)
        play.main(["beta", "--version-code", "10099", "--aab", "/nonexistent.aab"], client=c)
        self.assertEqual(calls, [])
        self.assertEqual([m for m, _, _ in c.calls], ["POST", "GET", "GET", "POST", "PUT", "POST"])

    def test_beta_upload_sequence_targets_the_beta_track(self):
        pem, _ = keypair("rsa")
        os.environ["GOOGLE_PLAY_SERVICE_ACCOUNT_JSON"] = json.dumps({"private_key": pem, "client_email": "sa@x.iam"})
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("POST", "/edits"): (200, {"id": "E1"}),
                        ("GET", "/edits/E1/tracks"): (200, {"tracks": [{"track": "internal"}, {"track": "SnapEye Beta"}]}),
                        ("POST", "bundles"): (200, {"versionCode": 10099})})
        c = common.Client(True, transport=rec)
        play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab)], client=c)
        put = [s for s in rec.seen if s[0] == "PUT"][0]
        self.assertTrue(put[1].endswith("/edits/E1/tracks/SnapEye%20Beta"), "the track is named, and a space is quoted")
        self.assertEqual(put[2]["track"], "SnapEye Beta")
        self.assertEqual(put[2]["releases"][0]["status"], "draft")
        self.assertEqual(put[2]["releases"][0]["versionCodes"], ["10099"])
        self.assertTrue([1 for m, u, _ in rec.seen if u.endswith("edits/E1:commit")])

    def test_wrong_stored_version_code_aborts_before_the_track_changes(self):
        pem, _ = keypair("rsa")
        os.environ["GOOGLE_PLAY_SERVICE_ACCOUNT_JSON"] = json.dumps({"private_key": pem, "client_email": "sa@x.iam"})
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("POST", "/edits"): (200, {"id": "E1"}), ("POST", "bundles"): (200, {"versionCode": 7}),
                        ("GET", "/edits/E1/tracks"): (200, {"tracks": [{"track": "SnapEye Beta"}]})})
        with self.assertRaises(SystemExit):
            play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab)], client=common.Client(True, transport=rec))
        self.assertFalse([s for s in rec.seen if s[0] == "PUT"])

    def listing_server(self):
        pem, _ = keypair("rsa")
        os.environ["GOOGLE_PLAY_SERVICE_ACCOUNT_JSON"] = json.dumps({"private_key": pem, "client_email": "sa@x.iam"})
        langs = [{"language": v} for v in play.LANGS.values()]
        return Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("POST", "/edits"): (200, {"id": "E1"}),
                         ("POST", "bundles"): (200, {"versionCode": 10099}), ("GET", "/edits/E1/listings"): (200, {"listings": langs}),
                         ("GET", "/edits/E1/tracks"): (200, {"tracks": [{"track": "SnapEye Beta"}]}),
                         ("GET", "/tracks/"): (200, {"releases": [{"name": "r", "status": "draft", "versionCodes": ["10099"]}]})})

    def test_listings_are_written_in_nine_languages_with_images_in_the_same_edit(self):
        rec = self.listing_server()
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab), "--listings"], client=common.Client(True, transport=rec))
        puts = [b for m, u, b in rec.seen if m == "PUT" and "/listings/" in u]
        self.assertEqual(sorted(p["language"] for p in puts), sorted(play.LANGS.values()))
        ja = [p for p in puts if p["language"] == "ja-JP"][0]
        self.assertLessEqual(len(ja["title"]), 30)
        self.assertLessEqual(len(ja["shortDescription"]), 80)
        types = {u.split("/listings/")[1].split("?")[0] for m, u, _ in rec.seen if m == "POST" and "/listings/" in u}
        self.assertTrue({"de-DE/phoneScreenshots", "it-IT/sevenInchScreenshots", "ko-KR/tenInchScreenshots", "zh-CN/featureGraphic", "pt-BR/icon"} <= types)
        track = [b for m, u, b in rec.seen if m == "PUT" and "/tracks/" in u][0]
        self.assertEqual(sorted(n["language"] for n in track["releases"][0]["releaseNotes"]), sorted(play.LANGS.values()))
        self.assertTrue([1 for m, u, _ in rec.seen if m == "POST" and u.endswith("edits/E1:commit")])
        self.assertTrue([1 for m, u, _ in rec.seen if m == "GET" and "/tracks/" in u], "the track is read back after the commit")

    def test_a_track_the_api_does_not_list_stops_the_run_before_any_upload(self):
        # the first live run used the number from the Play Console address and got "Track not found" after nine minutes of uploads
        rec = self.listing_server()
        rec.answers[("GET", "/edits/E1/tracks")] = (200, {"tracks": [{"track": "internal"}, {"track": "SnapEye Beta"}]})
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        err = io.StringIO()
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(err):
            play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab), "--listings", "--track", "4697760218920853307"],
                      client=common.Client(True, transport=rec))
        self.assertIn("SnapEye Beta", err.getvalue(), "the error names the tracks that exist")
        self.assertFalse([u for m, u, _ in rec.seen if m != "GET" and ("/listings" in u or "bundles" in u or "/tracks/" in u or u.endswith(":commit"))],
                         "nothing is uploaded, written or committed")

    def test_a_bundle_play_already_holds_is_not_uploaded_again(self):
        rec = self.listing_server()
        rec.answers[("GET", "/edits/E1/bundles")] = (200, {"bundles": [{"versionCode": 10099}]})
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab)], client=common.Client(True, transport=rec))
        self.assertFalse([1 for m, u, _ in rec.seen if m == "POST" and "bundles" in u])
        self.assertTrue([1 for m, u, _ in rec.seen if m == "PUT" and "/tracks/" in u])

    def test_tracks_lists_the_names_and_changes_nothing(self):
        rec = self.listing_server()
        play.main(["--apply", "tracks"], client=common.Client(True, transport=rec))
        self.assertEqual({m for m, u, _ in rec.seen if "oauth2" not in u} - {"GET", "POST", "DELETE"}, set())
        self.assertEqual([m for m, u, _ in rec.seen if "edits" in u and m != "GET" and "oauth2" not in u], ["POST", "DELETE"], "an edit is opened and discarded, never committed")

    def test_incomplete_art_stops_before_any_request(self):
        import shutil
        art = Path(tempfile.mkdtemp()) / "art"
        shutil.copytree(play.ROOT / "design/store-art-play", art)
        for f in (art / "ja" / "phone").glob("*.png"):
            f.unlink()
        with self.assertRaises(SystemExit):
            play.load_listings(art=art)

    def test_a_title_over_the_play_limit_is_refused(self):
        import shutil
        notes = Path(tempfile.mkdtemp()) / "n"
        shutil.copytree(play.ROOT / "design/store-notes/play", notes)
        (notes / "de-DE" / "title.txt").write_text("x" * 31, encoding="utf-8")
        with self.assertRaises(SystemExit):
            play.load_listings(notes=notes)

    def test_promote_is_a_staged_rollout_by_default(self):
        c = common.Client(False, log=lambda *_: None)
        play.main(["promote", "--version-code", "10099"], client=c)
        body = [b for m, u, b in c.calls if m == "PUT"][0]
        self.assertEqual(body["releases"][0]["status"], "inProgress")
        self.assertEqual(body["releases"][0]["userFraction"], 0.2)
        self.assertEqual(body["track"], "production")

    def test_apply_without_credentials_fails(self):
        os.environ.pop("GOOGLE_PLAY_SERVICE_ACCOUNT_JSON", None)
        with self.assertRaises(SystemExit):
            play.main(["--apply", "promote", "--version-code", "1"])


class Asc(unittest.TestCase):
    def setUp(self):
        pem, _ = keypair("ec")
        os.environ.update(ASC_KEY_P8=pem, ASC_KEY_ID="K", ASC_ISSUER_ID="I")

    def server(self, extra=None):
        a = {("GET", "/v1/apps/6842521947"): (200, {"data": {"id": "6842521947", "attributes": {"bundleId": "com.blainemiller.snapeye"}}}),
             ("GET", "/v1/builds"): (200, {"data": [{"id": "B1", "attributes": {"processingState": "VALID"}}]}),
             ("GET", "betaGroups"): (200, {"data": [{"id": "G1"}, {"id": "G2"}]}),
             ("GET", "/v1/apps/6842521947/appStoreVersions?"): (200, {"data": []}),
             ("POST", "/v1/appStoreVersions"): (201, {"data": {"id": "V1"}}),
             ("POST", "/v1/reviewSubmissions"): (201, {"data": {"id": "S1"}}),
             ("GET", "appStoreVersionLocalizations"): (200, {"data": [{"id": "L1"}]}),
             ("GET", "appStoreReviewDetail"): (200, {"data": {"id": "RD1", "attributes": {"demoAccountRequired": True}}}),
             ("GET", "/v1/reviewSubmissions?"): (200, {"data": []}),
             ("GET", "/v1/reviewSubmissions/S1/items"): (200, {"data": []}),
             ("GET", "/v1/reviewSubmissions/S1"): (200, {"data": {"attributes": {"state": "WAITING_FOR_REVIEW"}}})}
        a.update(extra or {})
        return Recorder(a)

    def test_testflight_adds_the_processed_build_to_the_group(self):
        rec = self.server()
        asc.main(["--apply", "testflight", "--platform", "ios", "--build", "10099.5"], client=common.Client(True, transport=rec))
        posts = [s for s in rec.seen if s[0] == "POST"]
        self.assertEqual([p[1].rsplit("/v1/", 1)[-1] for p in posts], ["betaGroups/G1/relationships/builds", "betaGroups/G2/relationships/builds"])
        self.assertEqual(posts[0][2], {"data": [{"type": "builds", "id": "B1"}]})
        self.assertTrue(any("filter[isInternalGroup]=true" in u for _, u, _ in rec.seen), "default targets the internal groups")
        self.assertTrue(any("filter[version]=10099.5" in u for _, u, _ in rec.seen))

    def test_an_internal_group_with_access_to_all_builds_is_left_alone(self):
        # the first live run: POST .../relationships/builds -> 422 "Cannot add internal group to a build"
        group = {"id": "G1", "attributes": {"name": "Team", "isInternalGroup": True, "hasAccessToAllBuilds": True}}
        for platform in ("ios", "macos"):
            rec = self.server({("GET", "betaGroups"): (200, {"data": [group]}),
                               ("POST", "relationships/builds"): (422, {"errors": [{"detail": "Cannot add internal group to a build."}]})})
            asc.main(["--apply", "testflight", "--platform", platform, "--build", "1000099.272"], client=common.Client(True, transport=rec))
            self.assertFalse([1 for m, _, _ in rec.seen if m == "POST"], f"{platform}: nothing is added by hand")

    def test_that_exact_422_is_accepted_for_an_internal_group_only(self):
        refused = (422, {"errors": [{"title": "Builds cannot be assigned to this internal group.", "detail": "Cannot add internal group to a build."}]})
        internal = {"id": "G1", "attributes": {"name": "Team", "isInternalGroup": True, "hasAccessToAllBuilds": False}}
        rec = self.server({("GET", "betaGroups"): (200, {"data": [internal]}), ("POST", "relationships/builds"): refused})
        asc.main(["--apply", "testflight", "--platform", "macos", "--build", "1.1"], client=common.Client(True, transport=rec))
        external = {"id": "G2", "attributes": {"name": "Public", "isInternalGroup": False}}
        rec = self.server({("GET", "betaGroups"): (200, {"data": [external]}), ("POST", "relationships/builds"): refused})
        with self.assertRaises(SystemExit):
            asc.main(["--apply", "testflight", "--platform", "ios", "--build", "1.1"], client=common.Client(True, transport=rec))

    def test_any_other_failure_adding_a_build_still_stops_the_job(self):
        internal = {"id": "G1", "attributes": {"name": "Team", "isInternalGroup": True, "hasAccessToAllBuilds": False}}
        rec = self.server({("GET", "betaGroups"): (200, {"data": [internal]}), ("POST", "relationships/builds"): (409, {"errors": [{"detail": "conflict"}]})})
        with self.assertRaises(SystemExit):
            asc.main(["--apply", "testflight", "--platform", "ios", "--build", "1.1"], client=common.Client(True, transport=rec))

    def test_the_pinned_record_must_be_the_snapeye_bundle(self):
        rec = self.server({("GET", "/v1/apps/6842521947"): (200, {"data": {"id": "6842521947", "attributes": {"bundleId": "com.example.other"}}})})
        with self.assertRaises(SystemExit):
            asc.main(["--apply", "testflight", "--platform", "ios", "--build", "1.1"], client=common.Client(True, transport=rec))
        self.assertEqual([m for m, _, _ in rec.seen], ["GET"], "nothing is attached to a wrong app")

    def test_named_groups_override_the_internal_default(self):
        rec = self.server({("GET", "betaGroups"): (200, {"data": [{"id": "GX"}]})})
        asc.main(["--apply", "testflight", "--platform", "macos", "--build", "1.1", "--group", "Close"], client=common.Client(True, transport=rec))
        self.assertTrue(any("filter[name]=Close" in u for _, u, _ in rec.seen))

    def test_review_submits_in_order_and_never_touches_listing_text(self):
        rec = self.server()
        asc.main(["--apply", "review", "--platform", "macos", "--version", "1.0.0", "--build", "10099.5"], client=common.Client(True, transport=rec))
        urls = [u for _, u, _ in rec.seen if _ != "GET" or True]
        order = [(m, u.split("v1/")[-1].split("?")[0]) for m, u, _ in rec.seen if m != "GET"]
        self.assertEqual(order, [("POST", "appStoreVersions"), ("PATCH", "appStoreReviewDetails/RD1"), ("PATCH", "appStoreVersions/V1/relationships/build"),
                                 ("POST", "reviewSubmissions"), ("POST", "reviewSubmissionItems"), ("PATCH", "reviewSubmissions/S1")])
        self.assertFalse([u for m, u, _ in rec.seen if m != "GET" and "Localization" in u])
        self.assertEqual([b for m, u, b in rec.seen if m == "PATCH" and u.endswith("reviewSubmissions/S1")][0]["data"]["attributes"], {"submitted": True})

    def test_review_says_there_is_no_demo_account_instead_of_hitting_the_409(self):
        rec = self.server()
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        patch = [b for m, u, b in rec.seen if m == "PATCH" and "appStoreReviewDetails" in u][0]
        self.assertIs(patch["data"]["attributes"]["demoAccountRequired"], False)

    def test_the_review_notes_in_git_are_sent_with_the_submission(self):
        rec = self.server()
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        patch = [b for m, u, b in rec.seen if m == "PATCH" and "appStoreReviewDetails" in u][0]
        notes = patch["data"]["attributes"]["notes"]
        self.assertEqual(notes, asc.NOTES.read_text(encoding="utf-8").strip())
        self.assertLessEqual(len(notes), 4000)

    def test_notes_already_on_the_version_are_not_sent_again(self):
        same = asc.NOTES.read_text(encoding="utf-8").strip()
        rec = self.server({("GET", "appStoreReviewDetail"): (200, {"data": {"id": "RD1", "attributes": {"demoAccountRequired": False, "notes": same}}})})
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        self.assertFalse([1 for m, u, _ in rec.seen if m == "PATCH" and "appStoreReviewDetails" in u])

    def test_a_demo_account_that_is_configured_is_left_alone(self):
        rec = self.server({("GET", "appStoreReviewDetail"): (200, {"data": {"id": "RD1", "attributes": {"demoAccountName": "demo", "demoAccountRequired": True}}})})
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        sent = [b["data"]["attributes"] for m, u, b in rec.seen if m == "PATCH" and "appStoreReviewDetails" in u]
        self.assertFalse([a for a in sent if "demoAccountRequired" in a])

    def test_an_open_empty_submission_is_reused_not_duplicated(self):
        rec = self.server({("GET", "/v1/reviewSubmissions?"): (200, {"data": [{"id": "S9"}]}),
                           ("GET", "/v1/reviewSubmissions/S9/items"): (200, {"data": []}),
                           ("GET", "/v1/reviewSubmissions/S9"): (200, {"data": {"attributes": {"state": "WAITING_FOR_REVIEW"}}})})
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        self.assertFalse([1 for m, u, _ in rec.seen if m == "POST" and u.endswith("/v1/reviewSubmissions")])
        self.assertTrue([1 for m, u, _ in rec.seen if m == "PATCH" and u.endswith("/reviewSubmissions/S9")])

    def test_a_version_apple_returned_gets_the_new_build_and_is_resubmitted(self):
        # iOS 1.0.0 was returned under Guideline 2.1: same version, new build, the returned submission continues
        rec = self.server({("GET", "/v1/apps/6842521947/appStoreVersions?"): (200, {"data": [{"id": "V1", "attributes": {"appStoreState": "REJECTED"}}]}),
                           ("GET", "/v1/reviewSubmissions?"): (200, {"data": [{"id": "S7", "attributes": {"state": "UNRESOLVED_ISSUES"}}]}),
                           ("GET", "/v1/reviewSubmissions/S7/items"): (200, {"data": [{"id": "I1", "attributes": {"state": "REJECTED", "resolved": False}}]}),
                           ("GET", "/v1/reviewSubmissions/S7"): (200, {"data": {"attributes": {"state": "WAITING_FOR_REVIEW"}}})})
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1000099.272"], client=common.Client(True, transport=rec))
        order = [(m, u.split("v1/")[-1].split("?")[0]) for m, u, _ in rec.seen if m != "GET"]
        self.assertEqual(order, [("PATCH", "appStoreReviewDetails/RD1"), ("PATCH", "appStoreVersions/V1/relationships/build"),
                                 ("PATCH", "reviewSubmissionItems/I1"), ("PATCH", "reviewSubmissions/S7")])
        self.assertEqual([b for m, u, b in rec.seen if u.endswith("reviewSubmissionItems/I1")][0]["data"]["attributes"], {"resolved": True})
        self.assertFalse([1 for m, u, _ in rec.seen if m == "POST"], "no new version, no second submission")
        self.assertTrue(any("UNRESOLVED_ISSUES" in u for _, u, _ in rec.seen))

    def test_a_version_already_waiting_for_review_is_not_submitted_again(self):
        rec = self.server({("GET", "/v1/apps/6842521947/appStoreVersions?"): (200, {"data": [{"id": "V1", "attributes": {"appStoreState": "WAITING_FOR_REVIEW"}}]})})
        asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        self.assertEqual({m for m, _, _ in rec.seen}, {"GET"})

    def test_a_version_without_a_listing_is_not_submitted(self):
        rec = self.server({("GET", "appStoreVersionLocalizations"): (200, {"data": []})})
        with self.assertRaises(SystemExit):
            asc.main(["--apply", "review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=common.Client(True, transport=rec))
        self.assertFalse([1 for m, u, _ in rec.seen if m in ("POST", "PATCH") and "review" in u.lower()])

    def test_missing_app_record_is_a_clear_error(self):
        rec = self.server({("GET", "/v1/apps/6842521947"): (404, {"errors": [{"title": "not found"}]})})
        with self.assertRaises(SystemExit):
            asc.main(["--apply", "testflight", "--platform", "ios", "--build", "1.1"], client=common.Client(True, transport=rec))

    def test_dry_run_makes_no_requests(self):
        calls = []
        c = common.Client(False, transport=lambda *a: calls.append(a) or (500, {}), log=lambda *_: None)
        asc.main(["review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=c)
        self.assertEqual(calls, [])


if __name__ == "__main__":
    unittest.main()
