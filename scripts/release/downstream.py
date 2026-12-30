#!/usr/bin/env python3
"""Small text transforms the release pipeline needs. Pure functions plus a thin CLI, so they are unit-tested.

  downstream.py notes CHANGELOG.md X.Y.Z               release notes: that version's section of the changelog
  downstream.py checksums DIR                          SHA256SUMS for every file in DIR (also written there)
  downstream.py cask FILE --sha256 H                   put the DMG checksum into the Homebrew cask
  downstream.py pkgbuild FILE --sha256 H               put the source tarball checksum into the AUR PKGBUILD
  downstream.py flathub FILE --tag vX.Y.Z --commit SHA   swap the local source for the tagged git source (Flathub)
  downstream.py site --tag vX.Y.Z [--repo OWNER/NAME]     fill docs/assets/downloads.json for the direct downloads
"""
import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
REPO = "blaineam/SnapEye"


def notes(changelog_text, version):
    m = re.search(rf"(?ms)^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## \[|\Z)", changelog_text)
    return m.group(1).strip() + "\n" if m else ""


def sha256_file(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def checksums(directory):
    d = Path(directory)
    lines = [f"{sha256_file(p)}  {p.name}" for p in sorted(d.iterdir()) if p.is_file() and p.name != "SHA256SUMS"]
    return "\n".join(lines) + "\n"


def cask(text, sha):
    out, n = re.subn(r"(?m)^(\s*)sha256 .*$", rf'\1sha256 "{sha}"', text, count=1)
    if n != 1:
        raise SystemExit("cask: no sha256 line")
    return out


def pkgbuild(text, sha):
    out, n = re.subn(r"(?m)^sha256sums=\(.*\)$", f"sha256sums=('{sha}')", text, count=1)
    if n != 1:
        raise SystemExit("PKGBUILD: no sha256sums line")
    return out


def flathub(text, tag, commit):
    block = re.search(r"(?m)^      - type: dir\n        path: [^\n]*\n(?:        [^\n]*\n)*", text)
    if not block:
        raise SystemExit("flatpak manifest: no dir source to replace")
    git = f"      - type: git\n        url: https://github.com/{REPO}.git\n        tag: {tag}\n        commit: {commit}\n"
    return text.replace(block.group(0), git, 1)


def site_assets(tag, version, repo=REPO):
    base = f"https://github.com/{repo}/releases/download/{tag}"
    page = f"https://github.com/{repo}/releases/tag/{tag}"
    return {
        "windows-zip": {"url": f"{base}/SnapEye-Setup-{version}.exe", "text": "Installer (.exe) or portable zip"},
        "mac-dmg": {"url": f"{base}/SnapEye-{version}.dmg", "text": "Signed disk image (.dmg)"},
        "linux-packages": {"url": page, "text": ".deb, .rpm and AppImage"},
        "flatpak": {"url": f"{base}/SnapEye.flatpak", "text": "Flatpak bundle"},
    }


def main(argv):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    n = sub.add_parser("notes"); n.add_argument("changelog"); n.add_argument("version")
    c = sub.add_parser("checksums"); c.add_argument("dir")
    k = sub.add_parser("cask"); k.add_argument("file"); k.add_argument("--sha256", required=True)
    p = sub.add_parser("pkgbuild"); p.add_argument("file"); p.add_argument("--sha256", required=True)
    f = sub.add_parser("flathub"); f.add_argument("file"); f.add_argument("--tag", required=True); f.add_argument("--commit", required=True)
    s = sub.add_parser("site"); s.add_argument("--tag", required=True); s.add_argument("--repo", default=REPO); s.add_argument("--root", default=str(ROOT))
    a = ap.parse_args(argv)
    if a.cmd == "notes":
        out = notes(Path(a.changelog).read_text(encoding="utf-8"), a.version)
        sys.stdout.write(out or f"SnapEye {a.version}\n")
    elif a.cmd == "checksums":
        text = checksums(a.dir)
        (Path(a.dir) / "SHA256SUMS").write_text(text, encoding="utf-8", newline="\n")
        sys.stdout.write(text)
    elif a.cmd in ("cask", "pkgbuild"):
        path = Path(a.file)
        path.write_text((cask if a.cmd == "cask" else pkgbuild)(path.read_text(encoding="utf-8"), a.sha256), encoding="utf-8", newline="\n")
    elif a.cmd == "flathub":
        path = Path(a.file)
        path.write_text(flathub(path.read_text(encoding="utf-8"), a.tag, a.commit), encoding="utf-8", newline="\n")
    elif a.cmd == "site":
        m = re.match(r"^v(\d+\.\d+\.\d+)$", a.tag)
        if not m:
            raise SystemExit("site links are only set for a final vX.Y.Z tag (betas and release candidates never reach the site)")
        j = Path(a.root) / "docs/assets/downloads.json"
        data = json.loads(j.read_text(encoding="utf-8"))
        data.update(site_assets(a.tag, m.group(1), a.repo))
        j.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
