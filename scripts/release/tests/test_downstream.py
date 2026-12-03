import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent.parent
sys.path.insert(0, str(HERE.parent))
import downstream as D  # noqa: E402


class T(unittest.TestCase):
    def test_notes_extracts_one_section(self):
        t = "# C\n\n## [Unreleased]\n\n## [1.1.0] - 2026-01-01\n\n### Added\n- a\n\n## [1.0.0] - 2025-01-01\n- old\n"
        self.assertEqual(D.notes(t, "1.1.0"), "### Added\n- a\n")
        self.assertEqual(D.notes(t, "9.9.9"), "")

    def test_checksums(self):
        d = Path(tempfile.mkdtemp())
        (d / "b.txt").write_text("hi")
        (d / "a.txt").write_text("yo")
        (d / "SHA256SUMS").write_text("stale")
        lines = D.checksums(d).splitlines()
        self.assertEqual([l.split("  ")[1] for l in lines], ["a.txt", "b.txt"])
        self.assertEqual(lines[1].split("  ")[0], "8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4")

    def test_cask_and_pkgbuild_use_the_real_files(self):
        c = D.cask((REPO / "apple/macOS/Casks/snapeye.rb").read_text(), "ab" * 32)
        self.assertIn('sha256 "' + "ab" * 32 + '"', c)
        self.assertIn("SnapEye-#{version}.dmg", c)
        p = D.pkgbuild((REPO / "packaging/linux/PKGBUILD").read_text(), "cd" * 32)
        self.assertIn("sha256sums=('" + "cd" * 32 + "')", p)

    def test_flathub_swaps_dir_for_git(self):
        out = D.flathub((REPO / "packaging/linux/flatpak/io.github.blaineam.SnapEye.yml").read_text(), "v1.0.0", "f" * 40)
        self.assertIn("type: git", out)
        self.assertIn("tag: v1.0.0", out)
        self.assertNotIn("type: dir", out)
        self.assertIn("cargo-sources.json", out)

    def test_site_only_flips_direct_downloads_and_the_script_applies_it(self):
        d = Path(tempfile.mkdtemp())
        (d / "docs/assets").mkdir(parents=True)
        (d / "docs/download").mkdir(parents=True)
        shutil.copy(REPO / "docs/assets/downloads.json", d / "docs/assets/downloads.json")
        shutil.copy(REPO / "docs/download/index.html", d / "docs/download/index.html")
        shutil.copy(REPO / "scripts/set-download-links.py", d / "set.py")
        (d / "scripts").mkdir()
        shutil.move(d / "set.py", d / "scripts/set-download-links.py")
        r = subprocess.run([sys.executable, "-I", str(HERE.parent / "downstream.py"), "site", "--tag", "v1.2.3", "--root", str(d)], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        j = json.loads((d / "docs/assets/downloads.json").read_text())
        self.assertIsNone(j["windows-store"])
        self.assertIsNone(j["ios"])
        self.assertTrue(j["windows-zip"]["url"].endswith("/v1.2.3/SnapEye-Setup-1.2.3.exe"))
        r = subprocess.run([sys.executable, "-I", str(d / "scripts/set-download-links.py")], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        html = (d / "docs/download/index.html").read_text()
        self.assertIn("SnapEye-1.2.3.dmg", html)
        self.assertEqual(subprocess.run([sys.executable, "-I", str(HERE.parent / "downstream.py"), "site", "--tag", "v1.2.3-beta.1", "--root", str(d)], capture_output=True).returncode, 1)


if __name__ == "__main__":
    unittest.main()
