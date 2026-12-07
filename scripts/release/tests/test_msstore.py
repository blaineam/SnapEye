"""Microsoft Store script against a fake `msstore` command line tool and a fake blob server."""
import io
import json
import os
import struct
import sys
import tempfile
import threading
import unittest
import zlib
import zipfile
from contextlib import redirect_stderr, redirect_stdout
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import msstore  # noqa: E402

FAKE = r'''#!/usr/bin/env python3
import json, os, sys
state = json.load(open(os.environ["FAKE_STATE"]))
def save(): json.dump(state, open(os.environ["FAKE_STATE"], "w"))
a = sys.argv[1:]
state.setdefault("calls", []).append(a[:2])
if a[:2] == ["submission", "get"] and not state.get("draft"):
    state.setdefault("calls", []).append(["no-draft"]); save(); sys.exit(1)
if a[0] == "publish":
    if state.get("portal_draft"):
        state["draft"] = {"Listings": {}, "ApplicationPackages": []}      # no FileUploadUrl
    elif not state.get("draft"):
        state["draft"] = {"FileUploadUrl": state["blob"], "Listings": {"en-us": {"BaseListing": {"Title": "SnapEye Studio"}}}, "ApplicationPackages": [], "Status": "None"}
    save(); sys.exit(1 if state.get("publish_prompts") else 0)
if a[:2] == ["submission", "get"]:
    print("log line"); print(json.dumps(state["draft"])); save(); sys.exit(0)
if a[:2] == ["submission", "update"]:
    if state.get("update_error"): print(state["update_error"]); save(); sys.exit(2)
    state["updated"] = json.loads(a[3]); state["draft"].update(state["updated"]); save(); sys.exit(0)
if a[:2] == ["submission", "publish"]:
    if state.get("commit_errors"):
        state["draft"]["Status"] = "CommitFailed"
        state["draft"]["StatusDetails"] = {"Errors": [{"Code": c, "Details": d} for c, d in state["commit_errors"]]}
        save(); sys.exit(1)
    state["draft"]["Status"] = "CommitStarted"; save(); sys.exit(0)
sys.exit(3)
'''


def png(path, w, h):
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    raw = b"".join(b"\x00" + b"\x00\x00\x00" * w for _ in range(h))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


class Blob(BaseHTTPRequestHandler):
    puts = []

    def do_PUT(self):
        Blob.puts.append(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(201)
        self.end_headers()

    def log_message(self, *a):
        pass


class MsStore(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.art = self.tmp / "art"
        for folder in msstore.LOCALES:
            (self.art / folder).mkdir(parents=True)
            png(self.art / folder / "01-record.png", 1920, 1080)
        self.server = HTTPServer(("127.0.0.1", 0), Blob)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        Blob.puts = []
        self.state = self.tmp / "state.json"
        self.write_state({"blob": f"http://127.0.0.1:{self.server.server_port}/blob?sig=SECRET"})
        fake = self.tmp / "msstore"
        fake.write_text(FAKE, encoding="utf-8", newline="\n")
        fake.chmod(0o755)
        os.environ.update(MSSTORE_BIN=str(fake), FAKE_STATE=str(self.state))
        msstore.ART_DIR = self.art
        self.bundle = self.tmp / "SnapEye-1.0.0.msixbundle"
        self.bundle.write_bytes(b"bundle")

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()

    def write_state(self, extra):
        cur = json.loads(self.state.read_text()) if self.state.exists() else {}
        cur.update(extra)
        self.state.write_text(json.dumps(cur))

    def read(self):
        return json.loads(self.state.read_text())

    def run_submit(self, *extra, apply=True):
        out, err = io.StringIO(), io.StringIO()
        code = 0
        with redirect_stdout(out), redirect_stderr(err):
            try:
                msstore.main([*(["--apply"] if apply else []), "submit", "--bundle", str(self.bundle), *extra])
            except SystemExit as e:
                code = e.code
        return code, out.getvalue(), err.getvalue()

    def test_dry_run_sends_nothing(self):
        code, out, _ = self.run_submit(apply=False)
        self.assertEqual(code, 0)
        self.assertIn("9 languages", out)
        self.assertFalse(self.read().get("calls"))

    def test_first_submission_fills_the_draft_in_nine_languages_and_stops(self):
        code, out, _ = self.run_submit()
        self.assertEqual(code, 0, out)
        upd = self.read()["updated"]
        self.assertEqual(sorted(upd["Listings"]), sorted(msstore.LOCALES.values()))
        ja = upd["Listings"]["ja"]["BaseListing"]
        self.assertEqual(ja["Title"], "SnapEye Studio")          # the reserved name is kept
        self.assertIn("ja-01-record.png", [i["FileName"] for i in ja["Images"]])
        self.assertLessEqual(len(ja["ShortDescription"]), 100)
        self.assertLessEqual(len(ja["Keywords"]), 7)
        self.assertEqual(upd["ApplicationPackages"][-1], {"FileName": self.bundle.name, "FileStatus": "PendingUpload", "MinimumDirectXVersion": "None", "MinimumSystemRam": "None"})
        self.assertTrue(upd["AllowTargetFutureDeviceFamilies"]["Desktop"])
        self.assertNotIn(["submission", "publish"], self.read()["calls"])
        self.assertIn("Pricing", out)                              # reported as still missing
        self.assertIn("Properties", out)

    def test_an_existing_api_draft_is_reused_and_never_recreated(self):
        self.write_state({"draft": {"FileUploadUrl": f"http://127.0.0.1:{self.server.server_port}/blob?sig=SECRET", "ApplicationCategory": "PhotoAndVideo",
                                    "Pricing": {"PriceId": "Free"}, "Listings": {"en-us": {"BaseListing": {"Title": "SnapEye Studio"}}}, "ApplicationPackages": []}})
        code, out, _ = self.run_submit()
        self.assertEqual(code, 0, out)
        self.assertIn("reusing the existing API draft", out)
        self.assertNotIn(["publish", "-id"][:1], [c[:1] for c in self.read()["calls"] if c[0] == "publish"])
        self.assertIn("ApplicationCategory = ", out)
        self.assertNotIn("Pricing: no price", out)

    def test_screenshots_and_bundle_are_uploaded_in_one_zip(self):
        self.run_submit()
        self.assertEqual(len(Blob.puts), 1)
        z = zipfile.ZipFile(io.BytesIO(Blob.puts[0]))
        names = z.namelist()
        self.assertIn(self.bundle.name, names)
        self.assertEqual(len([n for n in names if n.endswith("-01-record.png")]), 9)

    def test_the_signed_upload_address_is_never_printed(self):
        _, out, err = self.run_submit()
        self.assertNotIn("SECRET", out + err)

    def test_a_locale_without_screenshots_fails_clearly(self):
        for f in (self.art / "ko").glob("*.png"):
            f.unlink()
        code, _, err = self.run_submit()
        self.assertEqual(code, 1)
        self.assertIn("ko: no screenshots", err.replace(str(self.art) + "/", ""))
        self.assertFalse(self.read().get("calls"))

    def test_a_wrong_sized_screenshot_fails(self):
        png(self.art / "it" / "02-wrong.png", 1000, 700)
        code, _, err = self.run_submit()
        self.assertEqual(code, 1)
        self.assertIn("1000x700", err)

    def test_a_portal_made_draft_is_reported(self):
        self.write_state({"portal_draft": True})
        code, _, err = self.run_submit()
        self.assertEqual(code, 1)
        self.assertIn("Partner Center", err)

    def test_publish_that_stops_at_a_prompt_is_fine_when_the_draft_exists(self):
        self.write_state({"publish_prompts": True})
        code, _, _ = self.run_submit()
        self.assertEqual(code, 0)

    def test_update_failure_shows_the_service_reason(self):
        self.write_state({"update_error": "The JSON you provided has no 'Pricing' object"})
        code, _, err = self.run_submit()
        self.assertEqual(code, 1)
        self.assertIn("Pricing", err)

    def test_commit_failure_reports_each_reason_code(self):
        self.write_state({"commit_errors": [["InvalidPricingAvailabilitySettings", "pricing"], ["MissingAgeRating", "no IARC"]]})
        code, _, err = self.run_submit("--commit")
        self.assertEqual(code, 1)
        for want in ("InvalidPricingAvailabilitySettings", "MissingAgeRating", "submission delete"):
            self.assertIn(want, err)

    def test_commit_success(self):
        code, out, _ = self.run_submit("--commit")
        self.assertEqual(code, 0)
        self.assertIn("committed", out)

    def test_category_is_only_set_when_given(self):
        self.run_submit()
        self.assertNotIn("ApplicationCategory", self.read()["updated"])
        self.write_state({"draft": None})
        self.run_submit("--category", "PhotoAndVideo_Something")
        self.assertEqual(self.read()["updated"]["ApplicationCategory"], "PhotoAndVideo_Something")


class RealStoreInputs(unittest.TestCase):
    """The files that will actually be submitted."""

    def real(self):  # explicit paths: other tests in this file point the module's folders at fakes
        return msstore.load_inputs(msstore.ROOT / "design/store-notes/msstore", msstore.ROOT / "design/store-art-windows")

    def test_every_committed_screenshot_has_a_caption_in_its_language(self):
        captions = msstore.shot_captions()
        listings = self.real()
        self.assertEqual(sorted(listings), sorted(msstore.LOCALES.values()))
        for folder, code in msstore.LOCALES.items():
            shots = listings[code]["shots"]
            self.assertEqual([s.stem for s in shots], sorted(captions), folder)
            self.assertEqual(listings[code]["captions"], [captions[s.stem][folder] for s in shots])
            self.assertTrue(all(0 < len(c) <= 200 for c in listings[code]["captions"]), folder)

    def test_the_draft_gets_the_localized_caption_not_the_file_name(self):
        draft = {}
        msstore.patch(draft, self.real(), "SnapEye.msixbundle", "notes", None)
        images = draft["Listings"]["de"]["BaseListing"]["Images"]
        self.assertEqual(images[0]["Description"], msstore.shot_captions()["01-quick-capture"]["de-DE"])


if __name__ == "__main__":
    unittest.main()
