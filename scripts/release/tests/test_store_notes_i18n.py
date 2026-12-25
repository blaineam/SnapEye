"""Localized store listings: every locale present, store limits, wording rules, the app name untranslated."""
import re
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
NOTES = ROOT / "design/store-notes"
LOCALES = ["en-US", "zh-Hans", "ja", "de-DE", "fr-FR", "es-ES", "ko", "pt-BR", "it"]
FORBIDDEN = [w.strip().lower() for w in (ROOT / "design/forbidden-words.txt").read_text().splitlines() if w.strip() and not w.startswith("#")]
# the same ideas in the other languages (the English list does not catch them)
FORBIDDEN += ["gottesdienst", "kirche", "église", "eglise", "iglesia", "教会", "교회", "礼拝", "예배", "igreja", "chiesa", "culto", "教堂", "礼拜", "佈道", "prédication", "predigt"]
COLOURS = ["yellow", "gold", "amber", "黄色", "金色", "琥珀", "gelb", "jaune", "amarillo", "dorado", "amarelo", "dourado", "giallo", "황금", "노란"]
PLAY = {"title.txt": 30, "short.txt": 80, "full.txt": 4000, "whats-new.txt": 500}
MS = {"description.txt": 10000, "short.txt": 100, "release-notes.txt": 1500}
OTHER_PLATFORMS = ["windows", "android", "linux", "steam", "microsoft", "google", "flatpak", "ubuntu"]
APPLE_DIR = ROOT.parent.parent  # not used: Apple files are outside git


def read(p):
    return Path(p).read_text(encoding="utf-8").strip()


class I18n(unittest.TestCase):
    def test_play_listing_for_every_locale(self):
        for loc in LOCALES:
            for name, cap in PLAY.items():
                t = read(NOTES / "play" / loc / name)
                self.assertTrue(t, f"{loc}/{name}")
                self.assertLessEqual(len(t), cap, f"play {loc}/{name}")
            self.assertEqual(read(NOTES / "play" / loc / "title.txt"), "SnapEye Studio")

    def test_microsoft_listing_for_every_locale(self):
        for loc in LOCALES:
            for name, cap in MS.items():
                t = read(NOTES / "msstore" / loc / name)
                self.assertTrue(t, f"{loc}/{name}")
                self.assertLessEqual(len(t), cap, f"msstore {loc}/{name}")
            feats = read(NOTES / "msstore" / loc / "features.txt").splitlines()
            self.assertTrue(1 <= len(feats) <= 20 and all(len(f) <= 200 for f in feats), loc)
            kws = read(NOTES / "msstore" / loc / "keywords.txt").splitlines()
            self.assertTrue(1 <= len(kws) <= 7 and all(len(k) <= 30 for k in kws), loc)

    def test_the_app_name_is_never_translated(self):
        for f in list((NOTES / "play").rglob("*.txt")) + list((NOTES / "msstore").rglob("*.txt")):
            t = f.read_text(encoding="utf-8")
            if f.name in ("title.txt", "short.txt", "keywords.txt", "features.txt"):
                continue
            self.assertRegex(t, r"SnapEye", f"{f.relative_to(NOTES)}")

    def test_english_matches_the_plain_notes(self):
        self.assertEqual(read(NOTES / "play/en-US/whats-new.txt"), read(NOTES / "play-whats-new.txt"))
        self.assertEqual(read(NOTES / "msstore/en-US/release-notes.txt"), read(NOTES / "msstore-whats-new.txt"))

    def test_wording_rules_everywhere(self):
        for f in list((NOTES / "play").rglob("*.txt")) + list((NOTES / "msstore").rglob("*.txt")):
            t = f.read_text(encoding="utf-8").lower()
            for w in FORBIDDEN + COLOURS:
                self.assertNotIn(w, t, f"{f.relative_to(NOTES)} contains {w!r}")
            # Italian/Spanish "oro" as a whole word only: "lavoro " is not a colour
            self.assertNotRegex(t, r"\boro\b", f"{f.relative_to(NOTES)} contains 'oro'")

    def test_play_copy_says_the_android_app_sells_nothing(self):
        # Play copy may name the computer and Apple platforms (the plan is bought there), but the Android app has no
        # billing: it must never point at Google Play purchases, and must say Studio recording and going live need a plan
        for f in (NOTES / "play").rglob("*.txt"):
            t = f.read_text(encoding="utf-8").lower()
            for p in ("microsoft store", "in-app purchase on android"):
                self.assertNotIn(p, t, f"{f.relative_to(NOTES)} contains {p!r}")
        self.assertIn("plan", read(NOTES / "play/en-US/full.txt").lower())

    def test_metainfo_is_translated_and_well_formed(self):
        root = ET.parse(ROOT / "packaging/linux/io.github.blaineam.SnapEye.metainfo.xml").getroot()
        lang = "{http://www.w3.org/XML/1998/namespace}lang"
        langs = {e.get(lang) for e in root.findall("summary") if e.get(lang)}
        self.assertEqual(langs, {"zh_CN", "ja", "de", "fr", "es", "ko", "pt_BR", "it"})
        plangs = [e.get(lang) for e in root.find("description").findall("p") if e.get(lang)]
        for l in langs:
            self.assertEqual(plangs.count(l), 3, l)  # what it is, where it runs and privacy, the optional plan
        self.assertEqual(root.find("name").text, "SnapEye")


if __name__ == "__main__":
    unittest.main()
