"""The release-candidate and draft-release flow, end to end, against a fake `gh`: nothing is published, no tag is made."""
import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
import candidate  # noqa: E402

FILES = ["SnapEye-1.0.0-windows-x64.zip", "SnapEye-1.0.0-windows-arm64.zip", "SnapEye-Setup-1.0.0.exe", "SnapEye-1.0.0.dmg",
         "snapeye-1.0.0.apk", "snapeye_1.0.0_amd64.deb", "snapeye-1.0.0.x86_64.rpm", "SnapEye-1.0.0-x86_64.AppImage", "snapeye.flatpak"]


def parts(names=FILES):
    d = Path(tempfile.mkdtemp())
    for i, n in enumerate(names):
        sub = d / f"rel-{i}"
        sub.mkdir()
        (sub / n).write_bytes(b"x")
    (d / "rel-x").mkdir()
    (d / "rel-x" / "store.aab").write_bytes(b"x")  # not a download
    (d / "rel-x" / "x.msixbundle").write_bytes(b"x")
    return d


def fake_gh(published=None):
    """A `gh` that logs its arguments; `release view` answers draft/published/missing."""
    d = Path(tempfile.mkdtemp())
    log = d / "log"
    state = "missing" if published is None else ("published" if published else "draft")
    g = d / "gh"
    g.write_text(f"""#!/bin/sh
echo "$@" >> {log}
if [ "$1 $2" = "release view" ]; then
  case {state} in
    missing) exit 1;;
    draft) echo '{{"isDraft": true}}';;
    published) echo '{{"isDraft": false}}';;
  esac
fi
""")
    g.chmod(g.stat().st_mode | stat.S_IEXEC)
    return g, log


class Candidate(unittest.TestCase):
    def run_main(self, args, gh_path):
        env = dict(os.environ, GH=str(gh_path))
        return subprocess.run([sys.executable, "-I", str(ROOT / "scripts/release/candidate.py"), *args], env=env, capture_output=True, text=True)

    def test_assembles_every_download_and_nothing_else(self):
        out = Path(tempfile.mkdtemp()) / "release"
        names = candidate.assemble(parts(), out, live=False)
        self.assertEqual(sorted(FILES), names)

    def test_a_missing_platform_fails_the_candidate(self):
        for missing in FILES:
            with self.subTest(missing=missing):
                r = self.run_main(["assemble", "--parts", str(parts([f for f in FILES if f != missing])), "--out", tempfile.mkdtemp()], "gh")
                self.assertNotEqual(r.returncode, 0)
                self.assertIn("release candidate has no", r.stderr)

    def test_unsigned_files_are_fine_in_a_dry_run_and_refused_when_live(self):
        names = FILES[:3] + ["SnapEye-1.0.0-adhoc.dmg"] + FILES[4:]
        p = parts(names)
        self.assertEqual(self.run_main(["assemble", "--parts", str(p), "--out", tempfile.mkdtemp()], "gh").returncode, 0)
        r = self.run_main(["assemble", "--parts", str(p), "--out", tempfile.mkdtemp(), "--live"], "gh")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("unsigned dry-run files", r.stderr)

    def draft(self, published, extra=()):
        gh, log = fake_gh(published)
        out = Path(tempfile.mkdtemp())
        candidate.assemble(parts(), out, live=False)
        notes = out.parent / "notes.md"
        notes.write_text("notes")
        r = self.run_main(["draft", "--tag", "v1.0.0", "--title", "SnapEye 1.0.0", "--notes", str(notes), "--dir", str(out), *extra], gh)
        return r, (log.read_text().splitlines() if log.exists() else [])

    def test_creates_a_draft_and_never_publishes(self):
        r, calls = self.draft(None)
        self.assertEqual(r.returncode, 0, r.stderr)
        create = [c for c in calls if c.startswith("release create")]
        self.assertEqual(len(create), 1)
        self.assertIn("--draft", create[0])
        self.assertIn("--verify-tag", create[0], "the tag must already exist: the draft never creates one")
        self.assertNotIn("--prerelease", create[0])
        for f in FILES:
            self.assertIn(f, create[0])
        self.assertFalse([c for c in calls if c.startswith("release edit") or "--draft=false" in c or c.startswith("release delete")])

    def test_notes_over_githubs_limit_are_cut_at_a_line_with_a_link_to_the_changelog(self):
        notes = Path(tempfile.mkdtemp()) / "notes.md"
        notes.write_text("".join(f"- change number {i}\n" for i in range(9000)))  # about 170,000 characters
        self.assertGreater(len(notes.read_text()), 125_000)
        short = Path(candidate.fit_notes(str(notes), "v1.0.0")).read_text()
        self.assertLess(len(short), 125_000)
        self.assertIn("/blob/v1.0.0/CHANGELOG.md", short)
        body = short.split("\n\nThe list continues")[0]
        self.assertTrue(all(line.startswith("- change number ") for line in body.splitlines()), "cut in the middle of a line")
        small = notes.with_name("small.md")
        small.write_text("notes")
        self.assertEqual(candidate.fit_notes(str(small), "v1.0.0"), str(small))

    def test_beta_is_a_prerelease_draft(self):
        r, calls = self.draft(None, ["--prerelease"])
        create = [c for c in calls if c.startswith("release create")][0]
        self.assertIn("--draft", create)
        self.assertIn("--prerelease", create)

    def test_an_old_draft_is_replaced(self):
        r, calls = self.draft(False)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual([c.split()[:2] for c in calls if not c.startswith("release view")], [["release", "delete"], ["release", "create"]])

    def test_a_published_release_is_never_touched(self):
        r, calls = self.draft(True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("already a published release", r.stderr)
        self.assertEqual([c for c in calls if not c.startswith("release view")], [])


class Workflow(unittest.TestCase):
    """The shape of release.yml that keeps a release from going public by accident."""
    text = (ROOT / ".github/workflows/release.yml").read_text()

    def jobs(self):
        body = self.text.split("\njobs:\n", 1)[1]
        parts = re.split(r"\n  ([a-z0-9-]+):\n", "\n" + body)
        return {parts[i]: parts[i + 1] for i in range(1, len(parts) - 1, 2)}

    def test_only_publish_makes_a_release_public_and_it_needs_approval(self):
        for name, job in self.jobs().items():
            if "--draft=false" in job:
                self.assertEqual(name, "publish")
                self.assertIn("environment: release", job)
                self.assertIn("needs.plan.outputs.live == 'true'", job)

    def test_every_store_upload_job_is_live_only_and_behind_an_environment(self):
        jobs = self.jobs()
        for name in ("testflight", "play-beta", "ms-store", "play-production", "app-store-review", "flathub"):
            self.assertIn("environment: release", jobs[name]) if name in ("testflight", "play-beta") else self.assertIn("environment: release-promote", jobs[name])
            self.assertIn("live == 'true'", jobs[name], name)
        # the Store step is a job of its own that names the environment: a called reusable workflow did not receive the
        # environment's secrets in the v1.0.0 live run and sent nothing
        self.assertIn("uses: ./.github/actions/ms-store-submit", jobs["ms-store"])
        self.assertIn("secrets.MSSTORE_CLIENT_SECRET", jobs["ms-store"])
        self.assertNotIn("workflows/ms-store.yml", jobs["ms-store"])

    def test_a_version_that_leaves_the_app_store_out_reaches_no_apple_step(self):
        jobs = self.jobs()
        for name in ("apple-stores", "testflight"):
            self.assertRegex(jobs[name], r"\n?    if: .*needs\.plan\.outputs\.app_store != 'false'", name)
        # App Review runs only after a TestFlight upload, so leaving that out leaves review out too
        self.assertIn("needs.testflight.result == 'success'", jobs["app-store-review"])
        self.assertIn("needs.apple-stores.result == 'skipped' && needs.plan.outputs.app_store == 'false'", jobs["candidate"])
        parts = ROOT / "scripts/release/parts.py"
        run = lambda *a: subprocess.run([sys.executable, "-I", str(parts), *a], capture_output=True, text=True)
        self.assertEqual(run("1.0.2", "app-store").stdout.strip(), "false")
        self.assertEqual(run("1.0.2-rc.1", "app-store").stdout.strip(), "false")
        self.assertEqual(run("1.0.1", "app-store").stdout.strip(), "true")
        self.assertEqual(run("99.0.0", "app-store").stdout.strip(), "true")
        self.assertNotEqual(run("1.0.2", "appstore").returncode, 0)

    def test_store_finish_touches_a_store_only_when_applied_and_behind_an_environment(self):
        text = (ROOT / ".github/workflows/store-finish.yml").read_text(encoding="utf-8")
        body = text.split("\njobs:\n", 1)[1]
        parts = re.split(r"\n  ([a-z0-9-]+):\n", "\n" + body)
        jobs = {parts[i]: parts[i + 1] for i in range(1, len(parts) - 1, 2)}
        self.assertEqual(set(jobs), {"plan", "play", "testflight", "review", "msstore"})
        self.assertNotIn("environment:", jobs["plan"])
        self.assertNotIn("secrets.", jobs["plan"], "the plan sees no credential")
        want = {"play": "release", "testflight": "release", "review": "release-promote", "msstore": "release-promote"}
        for name, env in want.items():
            self.assertIn(f"environment: {env}\n", jobs[name], name)
            self.assertIn("inputs.apply", jobs[name], name)
        self.assertIn("commit: 'false'", jobs["msstore"], "the Store draft is never sent to certification from here")
        self.assertNotIn("promote", text.split("play.py", 1)[1].replace("release-promote", ""), "Play production is never touched")

    def test_a_tag_is_never_created_by_the_release_workflow(self):
        self.assertNotRegex(self.text, r"git tag|git push[^\n]*refs/tags")
        self.assertNotIn("git push --tags", self.text)


if __name__ == "__main__":
    unittest.main()
