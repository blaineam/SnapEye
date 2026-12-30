#!/usr/bin/env python3
"""Work out the next SnapEye version from Conventional Commits and prepare the release commit.

  next_version.py                   print JSON: current tag, next version, level, commits (no changes)
  next_version.py --apply           also run scripts/version.sh set and roll CHANGELOG.md
  next_version.py --release-as X.Y.Z   force a version (first release, a beta or a release candidate)

Rules (documented in design/RELEASE-PIPELINE.md):
  breaking (`type!:` or a BREAKING CHANGE footer) -> major;  feat -> minor;  anything else that changes the
  product (fix, perf, revert, or a commit with no conventional prefix, which this repository has many of) -> patch;
  docs, chore, ci, test, style, build, refactor only -> no release.
  No v* tag yet: the first release is 1.0.0 (the Microsoft Store wants 1.0.0 first).
"""
import argparse
import datetime
import json
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import version as V  # noqa: E402

CONV = re.compile(r"^(?P<type>[a-z]+)(?:\((?P<scope>[^)]*)\))?(?P<bang>!)?:\s*(?P<desc>.+)$")
QUIET = {"docs", "chore", "ci", "test", "tests", "style", "build", "refactor"}
SECTIONS = [("feat", "Added"), ("fix", "Fixed"), ("perf", "Changed"), ("revert", "Changed"), ("other", "Changed")]
STABLE_TAG = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")


def git(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, check=True).stdout


def last_stable_tag(root):
    tags = [t for t in git(root, "tag", "--list", "v*").split() if STABLE_TAG.match(t)]
    tags.sort(key=lambda t: tuple(map(int, STABLE_TAG.match(t).groups())))
    return tags[-1] if tags else None


def commits_since(root, tag):
    rng = f"{tag}..HEAD" if tag else "HEAD"
    raw = git(root, "log", "--no-merges", "--format=%h%x1f%s%x1f%b%x1e", rng)
    out = []
    for rec in raw.split("\x1e"):
        rec = rec.strip("\n")
        if not rec.strip():
            continue
        sha, subject, body = (rec.split("\x1f") + ["", ""])[:3]
        if re.match(r"^(release|Release)[: ]", subject):
            continue
        out.append({"sha": sha.strip(), "subject": subject.strip(), "body": body})
    return out


def classify(c):
    """Return (level, kind, text) for one commit; level in major/minor/patch/None."""
    m = CONV.match(c["subject"])
    breaking = bool(re.search(r"(?m)^BREAKING[ -]CHANGE:", c["body"])) or bool(m and m.group("bang"))
    if not m:
        return ("major" if breaking else "patch"), "other", c["subject"]
    t, desc = m.group("type"), m.group("desc")
    if m.group("scope"):
        desc = f"{m.group('scope')}: {desc}"
    if breaking:
        return "major", "breaking", desc
    if t == "feat":
        return "minor", "feat", desc
    if t in QUIET:
        return None, t, desc
    if t in ("fix", "perf", "revert"):
        return "patch", t, desc
    return "patch", "other", c["subject"]


def decide(level_list):
    for lv in ("major", "minor", "patch"):
        if lv in level_list:
            return lv
    return None


def next_from(current_tag, levels, release_as=None):
    if release_as:
        V.parse(release_as)
        return release_as, "release-as"
    if current_tag is None:
        return ("1.0.0", "first")
    lv = decide(levels)
    if lv is None:
        return None, None
    return V.bump(current_tag.lstrip("v"), lv), lv


def render_notes(entries):
    groups = {}
    for kind, text in entries:
        title = "Breaking changes" if kind == "breaking" else dict(SECTIONS).get(kind)
        if title:
            groups.setdefault(title, []).append(text)
    order = ["Breaking changes", "Added", "Fixed", "Changed"]
    return "".join(f"### {t}\n" + "".join(f"- {x}\n" for x in groups[t]) + "\n" for t in order if t in groups)


def roll_changelog(root, new_version, entries, today):
    p = root / "CHANGELOG.md"
    text = p.read_text(encoding="utf-8")
    if re.search(rf"(?m)^## \[{re.escape(new_version)}\]", text):
        return
    head = f"## [{new_version}] - {today}\n"
    generated = render_notes(entries)
    if "## [Unreleased]" in text:
        before, after = text.split("## [Unreleased]", 1)
        # the hand-written Unreleased notes become this release's notes, then a fresh empty Unreleased
        after = after.lstrip("\n")
        body_end = re.search(r"(?m)^## \[", after)
        notes, rest = (after[: body_end.start()], after[body_end.start():]) if body_end else (after, "")
        extra = f"### Commits in this release\n{generated}" if generated.strip() else ""
        text = f"{before}## [Unreleased]\n\n{head}\n{notes.rstrip()}\n\n{extra}{rest}".rstrip() + "\n"
    else:
        text = text.rstrip() + f"\n\n{head}\n{generated}"
    p.write_text(text, encoding="utf-8", newline="\n")


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=str(HERE.parent.parent))
    ap.add_argument("--release-as")
    ap.add_argument("--apply", action="store_true")
    ap.add_argument("--today", default=datetime.date.today().isoformat())
    a = ap.parse_args(argv)
    root = Path(a.root)
    tag = last_stable_tag(root)
    commits = commits_since(root, tag)
    classified = [classify(c) for c in commits]
    levels = [lv for lv, _, _ in classified if lv]
    nxt, level = next_from(tag, levels, a.release_as)
    if a.release_as is None and tag and not commits:
        nxt = level = None
    result = {"current_tag": tag, "next": nxt, "level": level, "commit_count": len(commits)}
    print(json.dumps(result))
    if a.apply:
        if not nxt:
            print("nothing to release", file=sys.stderr)
            return 3
        V.set_version(root, nxt)
        roll_changelog(root, nxt, [(k, t) for lv, k, t in classified if lv], a.today)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
