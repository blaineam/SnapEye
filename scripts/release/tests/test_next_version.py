import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import next_version as N  # noqa: E402
import version as V  # noqa: E402

REPO = HERE.parent.parent.parent


def c(subject, body=""):
    return {"sha": "x", "subject": subject, "body": body}


class Classify(unittest.TestCase):
    def test_levels(self):
        self.assertEqual(N.classify(c("feat: add x"))[0], "minor")
        self.assertEqual(N.classify(c("feat(win): add x"))[0], "minor")
        self.assertEqual(N.classify(c("fix: y"))[0], "patch")
        self.assertEqual(N.classify(c("feat!: z"))[0], "major")
        self.assertEqual(N.classify(c("fix: z", "BREAKING CHANGE: gone"))[0], "major")
        self.assertEqual(N.classify(c("Microsoft Store: name reserved"))[0], "patch")
        for q in ("docs: a", "chore: b", "ci: c", "test: d", "refactor: e", "style: f", "build: g"):
            self.assertIsNone(N.classify(c(q))[0], q)

    def test_decide_picks_highest(self):
        self.assertEqual(N.decide(["patch", "minor", "patch"]), "minor")
        self.assertEqual(N.decide(["patch", "major", "minor"]), "major")
        self.assertIsNone(N.decide([]))

    def test_next_from(self):
        self.assertEqual(N.next_from(None, [], None)[0], "1.0.0")
        self.assertEqual(N.next_from("v1.4.2", ["minor"])[0], "1.5.0")
        self.assertEqual(N.next_from("v1.4.2", ["major"])[0], "2.0.0")
        self.assertEqual(N.next_from("v1.4.2", [])[0], None)
        self.assertEqual(N.next_from("v1.4.2", [], "1.5.0-beta.1")[0], "1.5.0-beta.1")


def git(d, *a):
    subprocess.run(["git", "-C", str(d), "-c", "user.name=t", "-c", "user.email=t@t", *a], check=True, capture_output=True)


class Repo(unittest.TestCase):
    def make(self):
        d = Path(tempfile.mkdtemp())
        git(d, "init", "-q", "-b", "main")
        (d / "VERSION").write_text("0.1.0\n")
        (d / "Cargo.toml").write_text('[workspace.package]\nversion = "0.1.0"\n')
        (d / "CHANGELOG.md").write_text("# Changelog\n\n## [Unreleased]\n\n### Added\n- hand written note\n\n## [0.0.1] - 2020-01-01\n- old\n")
        git(d, "add", "-A")
        git(d, "commit", "-qm", "Initial work")
        return d

    def run_next(self, d, *extra):
        r = subprocess.run([sys.executable, "-I", str(HERE.parent / "next_version.py"), "--root", str(d), "--today", "2026-12-04", *extra], capture_output=True, text=True)
        return r, (json.loads(r.stdout.splitlines()[0]) if r.stdout.strip() else None)

    def test_first_release_is_1_0_0_and_changelog_rolls(self):
        d = self.make()
        r, out = self.run_next(d, "--apply")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(out["next"], "1.0.0")
        text = (d / "CHANGELOG.md").read_text()
        self.assertIn("## [Unreleased]\n\n## [1.0.0] - 2026-12-04", text)
        self.assertIn("hand written note", text)
        self.assertIn("## [0.0.1]", text)
        self.assertEqual((d / "VERSION").read_text().strip(), "1.0.0")
        self.assertIn('version = "1.0.0"', (d / "Cargo.toml").read_text())

    def test_after_a_tag_feat_makes_minor_and_chore_only_makes_nothing(self):
        d = self.make()
        git(d, "tag", "v1.0.0")
        (d / "a").write_text("1")
        git(d, "add", "-A"); git(d, "commit", "-qm", "chore: tidy")
        r, out = self.run_next(d)
        self.assertIsNone(out["next"])
        self.assertEqual(self.run_next(d, "--apply")[0].returncode, 3)
        (d / "b").write_text("1")
        git(d, "add", "-A"); git(d, "commit", "-qm", "feat(win): new thing")
        r, out = self.run_next(d)
        self.assertEqual((out["next"], out["level"]), ("1.1.0", "minor"))

    def test_release_commits_are_ignored_and_no_commits_means_nothing(self):
        d = self.make()
        git(d, "tag", "v1.0.0")
        r, out = self.run_next(d)
        self.assertIsNone(out["next"])
        (d / "a").write_text("1")
        git(d, "add", "-A"); git(d, "commit", "-qm", "release: v1.0.1")
        self.assertIsNone(self.run_next(d)[1]["next"])

    def test_prerelease_tags_do_not_count_as_the_base(self):
        d = self.make()
        git(d, "tag", "v1.0.0")
        git(d, "tag", "v1.1.0-beta.1")
        (d / "a").write_text("1")
        git(d, "add", "-A"); git(d, "commit", "-qm", "fix: bug")
        self.assertEqual(self.run_next(d)[1]["next"], "1.0.1")


if __name__ == "__main__":
    unittest.main()
