import base64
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
import msstore  # noqa: E402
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
        self.assertEqual([m for m, _, _ in c.calls], ["POST", "POST", "PUT", "POST"])

    def test_beta_upload_sequence_targets_the_beta_track(self):
        pem, _ = keypair("rsa")
        os.environ["GOOGLE_PLAY_SERVICE_ACCOUNT_JSON"] = json.dumps({"private_key": pem, "client_email": "sa@x.iam"})
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("POST", "/edits"): (200, {"id": "E1"}),
                        ("POST", "bundles"): (200, {"versionCode": 10099})})
        c = common.Client(True, transport=rec)
        play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab)], client=c)
        put = [s for s in rec.seen if s[0] == "PUT"][0]
        self.assertIn("/edits/E1/tracks/4697760218920853307", put[1])
        self.assertEqual(put[2]["releases"][0]["status"], "draft")
        self.assertEqual(put[2]["releases"][0]["versionCodes"], ["10099"])
        self.assertTrue(rec.seen[-1][1].endswith("edits/E1:commit"))

    def test_wrong_stored_version_code_aborts_before_the_track_changes(self):
        pem, _ = keypair("rsa")
        os.environ["GOOGLE_PLAY_SERVICE_ACCOUNT_JSON"] = json.dumps({"private_key": pem, "client_email": "sa@x.iam"})
        aab = Path(tempfile.mkdtemp()) / "a.aab"
        aab.write_bytes(b"aab")
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("POST", "/edits"): (200, {"id": "E1"}), ("POST", "bundles"): (200, {"versionCode": 7})})
        with self.assertRaises(SystemExit):
            play.main(["--apply", "beta", "--version-code", "10099", "--aab", str(aab)], client=common.Client(True, transport=rec))
        self.assertFalse([s for s in rec.seen if s[0] == "PUT"])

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
             ("POST", "/v1/reviewSubmissions"): (201, {"data": {"id": "S1"}})}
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
        self.assertEqual(order, [("POST", "appStoreVersions"), ("PATCH", "appStoreVersions/V1/relationships/build"), ("POST", "reviewSubmissions"),
                                 ("POST", "reviewSubmissionItems"), ("PATCH", "reviewSubmissions/S1")])
        self.assertFalse([u for u in urls if "Localization" in u])
        self.assertEqual(rec.seen[-1][2]["data"]["attributes"], {"submitted": True})

    def test_missing_app_record_is_a_clear_error(self):
        rec = self.server({("GET", "/v1/apps/6842521947"): (404, {"errors": [{"title": "not found"}]})})
        with self.assertRaises(SystemExit):
            asc.main(["--apply", "testflight", "--platform", "ios", "--build", "1.1"], client=common.Client(True, transport=rec))

    def test_dry_run_makes_no_requests(self):
        calls = []
        c = common.Client(False, transport=lambda *a: calls.append(a) or (500, {}), log=lambda *_: None)
        asc.main(["review", "--platform", "ios", "--version", "1.0.0", "--build", "1.1"], client=c)
        self.assertEqual(calls, [])


class MsStore(unittest.TestCase):
    def setUp(self):
        os.environ.update(MSSTORE_TENANT_ID="t", MSSTORE_CLIENT_ID="c", MSSTORE_CLIENT_SECRET="s")
        self.bundle = Path(tempfile.mkdtemp()) / "SnapEye-1.0.0-windows.msixbundle"
        self.bundle.write_bytes(b"bundle")

    def test_refuses_when_a_submission_is_already_pending(self):
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("GET", "/applications/9NP76PPPCS87"): (200, {"pendingApplicationSubmission": {"id": "P"}})})
        with self.assertRaises(SystemExit):
            msstore.main(["--apply", "submit", "--bundle", str(self.bundle)], client=common.Client(True, transport=rec))
        self.assertFalse([s for s in rec.seen if s[0] in ("PUT", "POST") and "submissions" in s[1]])

    def test_stage_without_commit_leaves_the_submit_to_the_owner(self):
        sub = {"id": "S", "fileUploadUrl": "https://blob.example/x", "applicationPackages": [{"fileName": "old.msixbundle", "fileStatus": "Uploaded"}]}
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("GET", "/applications/9NP76PPPCS87"): (200, {}),
                        ("POST", "/submissions"): (201, sub)})
        msstore.main(["--apply", "submit", "--bundle", str(self.bundle)], client=common.Client(True, transport=rec))
        put = [s for s in rec.seen if s[0] == "PUT" and "submissions/S" in s[1]][0]
        status = {p["fileName"]: p["fileStatus"] for p in put[2]["applicationPackages"]}
        self.assertEqual(status, {"old.msixbundle": "PendingDelete", self.bundle.name: "PendingUpload"})
        self.assertFalse([s for s in rec.seen if s[1].endswith("/commit")])

    def test_commit_polls_status(self):
        sub = {"id": "S", "fileUploadUrl": "https://blob.example/x", "applicationPackages": []}
        rec = Recorder({("POST", "oauth2"): (200, {"access_token": "T"}), ("GET", "/applications/9NP76PPPCS87"): (200, {}),
                        ("POST", "/submissions"): (201, sub), ("POST", "submissions/S/commit"): (202, {}), ("GET", "/applications/9NP76PPPCS87/submissions/S/status"): (200, {"status": "CommitDone"})})
        msstore.main(["--apply", "submit", "--bundle", str(self.bundle), "--commit"], client=common.Client(True, transport=rec))
        self.assertTrue([s for s in rec.seen if s[1].endswith("/commit")])


if __name__ == "__main__":
    unittest.main()
