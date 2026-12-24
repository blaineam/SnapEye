"""The per-store release notes: store limits, forbidden words, and no other platform's name in the Apple copy."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
NOTES = ROOT / "design/store-notes"
FORBIDDEN = [w.strip().lower() for w in (ROOT / "design/forbidden-words.txt").read_text().splitlines() if w.strip() and not w.startswith("#")]
OTHER_PLATFORMS = ["windows", "android", "linux", "steam", "microsoft", "google", "flatpak", "ubuntu"]
LIMITS = {"apple-whats-new.txt": 4000, "play-whats-new.txt": 500, "msstore-whats-new.txt": 1500}
COLOURS = ["yellow", "gold", "amber"]


class StoreNotes(unittest.TestCase):
    def test_every_note_exists_within_its_store_limit(self):
        for name, limit in LIMITS.items():
            text = (NOTES / name).read_text().strip()
            self.assertTrue(text, name)
            self.assertLessEqual(len(text), limit, name)

    def test_app_review_notes_fit_app_store_connect(self):
        text = (NOTES / "apple-review-notes.txt").read_text(encoding="utf-8").strip()
        self.assertLess(len(text), 4000, f"{len(text)} characters; App Store Connect keeps 4000")
        self.assertNotIn("Studio tab > Slides", text)
        for p in OTHER_PLATFORMS:
            self.assertNotIn(p, text.lower().replace("google.com", ""), p) if p != "google" else None

    def test_no_forbidden_words_or_banned_colours(self):
        for name in LIMITS:
            text = (NOTES / name).read_text().lower()
            for w in FORBIDDEN + COLOURS:
                self.assertIsNone(re.search(re.escape(w), text), f"{name} contains {w!r}")

    def test_apple_copy_names_only_apple_platforms(self):
        text = (NOTES / "apple-whats-new.txt").read_text().lower()
        for p in OTHER_PLATFORMS:
            self.assertNotIn(p, text)

    def test_notes_are_plain_text(self):
        for name in LIMITS:
            text = (NOTES / name).read_text()
            self.assertNotIn("<", text)
            self.assertNotRegex(text, r"(?m)^#")


if __name__ == "__main__":
    unittest.main()
