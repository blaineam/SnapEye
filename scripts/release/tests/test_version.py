import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent.parent
sys.path.insert(0, str(HERE.parent))
import version as V  # noqa: E402


def sandbox():
    """A scratch copy of just the files that carry a version."""
    d = Path(tempfile.mkdtemp())
    files = {c[0] for c in V.CONSUMERS} | set(V.PLIST_MUST_USE_SETTINGS) | {"VERSION", "Cargo.lock"}
    for f in files:
        if (REPO / f).exists():
            (d / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(REPO / f, d / f)
    return d


def run(root, *args):
    return subprocess.run([sys.executable, "-I", str(HERE.parent / "version.py"), "--root", str(root), *args], capture_output=True, text=True)


class Derived(unittest.TestCase):
    def test_code_is_monotonic_across_prereleases_and_bumps(self):
        order = ["0.9.0", "1.0.0-beta.1", "1.0.0-beta.2", "1.0.0-beta.49", "1.0.0-rc.1", "1.0.0-rc.2", "1.0.0-rc.49", "1.0.0", "1.0.1-rc.1", "1.0.1",
                 "1.1.0-beta.1", "1.1.0-rc.1", "1.1.0", "2.0.0"]
        codes = [V.code(v) for v in order]
        self.assertEqual(codes, sorted(codes))
        self.assertEqual(len(set(codes)), len(codes))

    def test_code_fits_play_and_apple(self):
        self.assertLess(V.code("99.99.99"), 2_100_000_000)

    def test_core_drops_prerelease(self):
        self.assertEqual(V.core("1.2.3-beta.4"), "1.2.3")
        self.assertEqual(V.core("1.2.3-rc.4"), "1.2.3")

    def test_a_candidate_sorts_below_its_final_and_above_every_beta(self):
        self.assertLess(V.code("1.0.0-beta.49"), V.code("1.0.0-rc.1"))
        self.assertLess(V.code("1.0.0-rc.49"), V.code("1.0.0"))
        self.assertEqual(V.code("1.0.0-rc.1"), 1_000_050)

    def test_numbers_out_of_range_are_rejected(self):
        for bad in ["1.0.0-beta.50", "1.0.0-rc.50", "1.0.0-rc.0", "1.0.0-beta.0"]:
            with self.assertRaises(SystemExit):
                V.code(bad)

    def test_bad_versions_rejected(self):
        for bad in ["1.0", "v1.0.0", "1.0.0-rc", "1.0.0-alpha.1", "1.0.0-beta.100", "1.0.0-rc.100", "01.0.0x"]:
            with self.assertRaises(SystemExit):
                V.parse(bad)
        with self.assertRaises(SystemExit):
            V.code("1.100.0")

    def test_bump(self):
        self.assertEqual(V.bump("1.2.3", "patch"), "1.2.4")
        self.assertEqual(V.bump("1.2.3", "minor"), "1.3.0")
        self.assertEqual(V.bump("1.2.3-beta.1", "major"), "2.0.0")


class Files(unittest.TestCase):
    def test_repository_is_consistent(self):
        r = run(REPO, "check")
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_set_updates_every_consumer_and_check_passes(self):
        d = sandbox()
        r = run(d, "set", "3.4.5")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(run(d, "check").returncode, 0)
        self.assertIn('MARKETING_VERSION: "3.4.5"', (d / "apple/iOS/project.yml").read_text())
        self.assertIn(f'CURRENT_PROJECT_VERSION: "{V.code("3.4.5")}"', (d / "apple/macOS/project.yml").read_text())
        self.assertIn('?: "3.4.5"', (d / "android/app/build.gradle.kts").read_text())
        self.assertIn("pkgver=3.4.5", (d / "packaging/linux/PKGBUILD").read_text())
        self.assertIn('version "3.4.5"', (d / "apple/macOS/Casks/snapeye.rb").read_text())
        self.assertEqual(run(d, "get").stdout.strip(), "3.4.5")

    def test_beta_keeps_apple_marketing_clean_and_aur_valid(self):
        d = sandbox()
        self.assertEqual(run(d, "set", "1.0.0-beta.2").returncode, 0)
        self.assertIn('MARKETING_VERSION: "1.0.0"', (d / "apple/iOS/project.yml").read_text())
        self.assertIn("pkgver=1.0.0_beta.2", (d / "packaging/linux/PKGBUILD").read_text())
        self.assertEqual(run(d, "check").returncode, 0)

    def test_check_fails_on_each_kind_of_drift(self):
        # Whatever version the repository is at: these tests must keep passing after a release.
        cur = (sandbox() / "VERSION").read_text().strip()
        for rel, old, new in [
            ("crates/snapeye-app/tauri.conf.json", f'"version": "{cur}"', '"version": "9.9.9"'),
            ("flake.nix", f'version = "{cur}";', 'version = "9.9.9";'),
            ("apple/iOS/project.yml", f'MARKETING_VERSION: "{cur}"', 'MARKETING_VERSION: "9.9.9"'),
            ("android/app/build.gradle.kts", f'?: "{cur}"', '?: "9.9.9"'),
        ]:
            d = sandbox()
            p = d / rel
            self.assertIn(old, p.read_text(), rel)
            p.write_text(p.read_text().replace(old, new))
            r = run(d, "check")
            self.assertEqual(r.returncode, 1, rel)
            self.assertIn(rel, r.stderr)

    def test_check_fails_when_a_plist_hardcodes_a_version(self):
        d = sandbox()
        p = d / "apple/macOS/App/Resources/Info.plist"
        p.write_text(p.read_text().replace("$(MARKETING_VERSION)", "1.0"))
        self.assertEqual(run(d, "check").returncode, 1)

    def test_check_fails_on_stale_lockfile(self):
        d = sandbox()
        lock = d / "Cargo.lock"
        cur = (d / "VERSION").read_text().strip()
        want = f'name = "snapeye-core"\nversion = "{cur}"'
        self.assertIn(want, lock.read_text())
        lock.write_text(lock.read_text().replace(want, 'name = "snapeye-core"\nversion = "0.0.9"'))
        self.assertEqual(run(d, "check").returncode, 1)

    def test_set_rejects_garbage_and_changes_nothing(self):
        d = sandbox()
        before = (d / "VERSION").read_text()
        self.assertNotEqual(run(d, "set", "banana").returncode, 0)
        self.assertEqual((d / "VERSION").read_text(), before)


if __name__ == "__main__":
    unittest.main()


class NonUtf8Default(unittest.TestCase):
    """Windows runners default to cp1252: the scripts must read repository files as UTF-8 regardless."""

    def test_check_passes_when_the_default_encoding_is_not_utf8(self):
        import os
        import subprocess
        import sys
        from pathlib import Path
        root = Path(__file__).resolve().parents[3]
        env = dict(os.environ, LC_ALL="C", LANG="C", PYTHONCOERCECLOCALE="0", PYTHONUTF8="0")
        r = subprocess.run([sys.executable, "-X", "utf8=0", "-X", "warn_default_encoding", str(root / "scripts/release/version.py"), "check"],
                           env=env, capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr[-600:])
        self.assertNotIn("EncodingWarning", r.stderr)
