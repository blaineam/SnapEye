"""The Google Play edition's word check: the listing is clean, and the bundle scan finds what it should."""
import contextlib
import io
import shutil
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import play  # noqa: E402
import play_edition as pe  # noqa: E402


def app(**files):
    f = Path(tempfile.mkdtemp()) / "app.aab"
    with zipfile.ZipFile(f, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(name.replace("__", "/"), data)
    return str(f)


def run(*args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = pe.main(list(args))
    return code, out.getvalue()


class PlayEdition(unittest.TestCase):
    CLEAN = b"\x00\x12remote_not_started\x00industrial explain planet\xff"

    def test_the_listing_names_no_paid_version(self):
        self.assertEqual(pe.listing_hits(pe.LISTING), [])
        self.assertEqual(set(pe.LISTING_WORDS), set(play.LANGS))

    def test_a_paid_word_in_any_language_of_the_listing_is_found(self):
        added = {"en-US": "Needs a plan.", "de-DE": "Mit Tarif.", "es-ES": "Funciones de pago.", "fr-FR": "Un forfait.", "it": "Un piano.",
                 "ja": "プランが必要です。", "ko": "플랜이 필요합니다.", "pt-BR": "Um plano.", "zh-Hans": "需要付费方案。"}
        for loc, text in added.items():
            notes = Path(tempfile.mkdtemp()) / "play"
            shutil.copytree(pe.LISTING, notes)
            f = notes / loc / "full.txt"
            f.write_text(f.read_text(encoding="utf-8") + text, encoding="utf-8")
            code, out = run("listing", str(notes))
            self.assertEqual(code, 1, loc)
            self.assertIn(loc, out)

    def test_a_clean_play_bundle_passes(self):
        self.assertEqual(run("bundle", app(base__resources_pb=self.CLEAN))[0], 0)

    def test_paid_words_names_and_texts_in_a_bundle_are_found(self):
        german = next(t for t in pe.strings(pe.DIRECT_RES)["paywall_reason"] if "Livegehen" in t)
        for bad in (b"Your Studio Plan", b"a PayWall b", b"key SNP1.abc", b"https://licensed.wemiller.com/v1", b"free preview", b"Trial",
                    b"plan_held", german.encode()):
            code, out = run("bundle", app(base__resources_pb=self.CLEAN, base__dex__classes_dex=b"\x00" + bad + b"\x00"))
            self.assertEqual(code, 1, bad)
            self.assertIn("classes_dex", out)

    def test_webrtc_field_trials_are_not_an_offer_but_a_free_trial_is(self):
        lib = "base__lib__x86_64__lib.so"
        self.assertEqual(run("bundle", app(base__resources_pb=self.CLEAN, **{lib: b"\x00field trial string\x00"}))[0], 0)
        self.assertEqual(run("bundle", app(base__resources_pb=self.CLEAN, **{lib: b"\x00free trial\x00"}))[0], 1)

    def test_a_file_that_is_not_the_play_edition_is_refused(self):
        code, out = run("bundle", app(base__resources_pb=b"nothing here"))
        self.assertEqual(code, 1)
        self.assertIn("not the Google Play edition", out)

    def test_the_direct_edition_must_show_its_paid_strings(self):
        reason = next(t for t in pe.strings(pe.DIRECT_RES)["paywall_reason"] if t.startswith("Recording")).encode()
        self.assertEqual(run("bundle", "--direct", app(resources_arsc=b"\x00paywall_reason\x00" + reason))[0], 0)
        self.assertEqual(run("bundle", "--direct", app(resources_arsc=self.CLEAN))[0], 1)


if __name__ == "__main__":
    unittest.main()
