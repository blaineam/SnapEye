#!/usr/bin/env python3
"""Release-candidate assembly and the DRAFT release, as scripts so the whole flow is testable without GitHub.

  candidate.py assemble --parts DIR --out DIR [--live]    gather what users download; every platform must be there
  candidate.py draft --tag vX.Y.Z --title T --notes FILE --dir DIR [--prerelease]    create (never publish) a draft release

`gh` is taken from $GH (default `gh`) so a test can put a fake in its place. Publishing is a different step
(release.yml `publish`, behind the `release` environment): nothing here can make a release public.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

DOWNLOADS = ("*.zip", "SnapEye-Setup-*.exe", "*.dmg", "*.apk", "*.deb", "*.rpm", "*.AppImage", "*.tar.gz", "*.flatpak")
REQUIRED = ("*-windows-x64.zip", "*-windows-arm64.zip", "SnapEye-Setup-*.exe", "*.dmg", "*.apk", "*.deb", "*.rpm", "*.AppImage", "*.flatpak")
UNSIGNED = ("adhoc", "debugsigned")


def fail(msg):
    print(f"::error::{msg}", file=sys.stderr)
    sys.exit(1)


def assemble(parts, out, live):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    for pat in DOWNLOADS:
        for f in Path(parts).rglob(pat):
            if f.is_file():
                shutil.copy2(f, out / f.name)
    for pat in REQUIRED:
        if not list(out.glob(pat)):
            fail(f"the release candidate has no {pat}")
    if live:
        bad = sorted(f.name for f in out.iterdir() if any(u in f.name for u in UNSIGNED))
        if bad:
            fail(f"unsigned dry-run files in a live release: {' '.join(bad)} (set the signing secrets)")
    return sorted(f.name for f in out.iterdir())


# GitHub refuses a release body over 125,000 characters; the 1.0.0 notes are longer than that.
NOTES_LIMIT = 120_000


def gh(*args, check=True):
    r = subprocess.run([os.environ.get("GH", "gh"), *args], capture_output=True, text=True)
    if check and r.returncode != 0:
        fail(f"gh {' '.join(args[:3])} failed ({r.returncode}): {(r.stderr or r.stdout).strip()[:2000]}")
    return r


def fit_notes(notes, tag):
    """The notes file to give GitHub: the same file, or a copy cut at a line end with a link to the whole list."""
    text = Path(notes).read_text(encoding="utf-8")
    if len(text) <= NOTES_LIMIT:
        return notes
    cut = text[:NOTES_LIMIT]
    cut = cut[: cut.rfind("\n") + 1] or cut
    repo = os.environ.get("GITHUB_REPOSITORY", "blaineam/SnapEye")
    more = f"\n\nThe list continues in the [full changelog](https://github.com/{repo}/blob/{tag}/CHANGELOG.md).\n"
    short = Path(notes).with_name(Path(notes).stem + ".short.md")
    short.write_text(cut.rstrip("\n") + more, encoding="utf-8")
    print(f"::notice title=Release notes shortened::{len(text)} characters is over GitHub's limit; the draft carries the first {len(cut)} and a link to CHANGELOG.md")
    return str(short)


def draft(tag, title, notes, directory, prerelease):
    seen = gh("release", "view", tag, "--json", "isDraft", check=False)
    if seen.returncode == 0:
        if not json.loads(seen.stdout or "{}").get("isDraft"):
            fail(f"{tag} is already a published release: refusing to touch it")
        gh("release", "delete", tag, "--yes")  # a draft left by an earlier attempt
    files = sorted(str(p) for p in Path(directory).iterdir() if p.is_file())
    flags = ["--draft", "--verify-tag", "--title", title, "--notes-file", fit_notes(notes, tag)]
    if prerelease:
        flags.append("--prerelease")
    gh("release", "create", tag, *files, *flags)


def main(argv):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    a = sub.add_parser("assemble")
    a.add_argument("--parts", required=True)
    a.add_argument("--out", required=True)
    a.add_argument("--live", action="store_true")
    d = sub.add_parser("draft")
    d.add_argument("--tag", required=True)
    d.add_argument("--title", required=True)
    d.add_argument("--notes", required=True)
    d.add_argument("--dir", required=True)
    d.add_argument("--prerelease", action="store_true")
    x = ap.parse_args(argv)
    if x.cmd == "assemble":
        for n in assemble(x.parts, x.out, x.live):
            print(n)
    else:
        draft(x.tag, x.title, x.notes, x.dir, x.prerelease)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
