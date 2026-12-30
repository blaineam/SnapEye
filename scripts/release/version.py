#!/usr/bin/env python3
"""Read, write and check every place SnapEye's version lives. VERSION (repo root) is the source of truth.

Consumers (CONSUMERS below) are (file, regex with one group around the version, how to render it, kind).
`check` fails on any mismatch, `set` rewrites them. Everything is plain text editing so it runs on any runner.

Derived numbers:
  code      monotonic integer: major*1_000_000 + minor*10_000 + patch*100 + pre, where pre is the beta
            number (1..49) for X.Y.Z-beta.N, 49 plus the candidate number (1..49, so 50..98) for X.Y.Z-rc.N, and 99
            for a final X.Y.Z. So 1.0.0-beta.3 < 1.0.0-rc.1 < 1.0.0 < 1.0.1: a candidate always sorts below its final
            version in TestFlight and Play.
  core      X.Y.Z without any pre-release (Apple marketing versions cannot carry one).
"""
import argparse
import os
import re
import sys
from pathlib import Path

SEMVER = re.compile(r"^(\d+)\.(\d+)\.(\d+)(?:-(beta|rc)\.(\d{1,2}))?$")
ROOT = Path(__file__).resolve().parent.parent.parent


def parse(v):
    m = SEMVER.match(v)
    if not m:
        raise SystemExit(f"not a version (want X.Y.Z, X.Y.Z-beta.N or X.Y.Z-rc.N): {v!r}")
    major, minor, patch, kind, pre = m.groups()
    return int(major), int(minor), int(patch), ((kind, int(pre)) if pre else None)


def core(v):
    a, b, c, _ = parse(v)
    return f"{a}.{b}.{c}"


def code(v):
    a, b, c, pre = parse(v)
    if minor_or_patch_too_big(b, c):
        raise SystemExit("minor and patch must be below 100 for the derived build number")
    n = 99
    if pre is not None:
        kind, num = pre
        if not 1 <= num <= 49:
            raise SystemExit(f"{kind} number must be 1..49")
        n = num if kind == "beta" else 49 + num
    return a * 1_000_000 + b * 10_000 + c * 100 + n


def minor_or_patch_too_big(b, c):
    return b >= 100 or c >= 100


# (path, regex whose group 1 is the version text, render(version) -> text, label)
def render_full(v):
    return v


def render_core(v):
    return core(v)


def render_code(v):
    return str(code(v))


CONSUMERS = [
    ("Cargo.toml", r'(?m)^version = "([^"]+)"', render_full, "Cargo workspace (also the MSIX, zip and Linux packages, which read it)"),
    ("crates/snapeye-app/tauri.conf.json", r'(?m)^\s*"version":\s*"([^"]+)"', render_full, "Tauri config"),
    ("android/app/build.gradle.kts", r'snapeyeVersionName"\)\.orNull \?: "([^"]+)"', render_full, "Android versionName default"),
    ("android/app/build.gradle.kts", r'snapeyeVersionCode"\)\.orNull\?\.toInt\(\) \?: (\d+)', render_code, "Android versionCode default"),
    ("apple/iOS/project.yml", r'MARKETING_VERSION: "([^"]+)"', render_core, "iOS MARKETING_VERSION"),
    ("apple/iOS/project.yml", r'CURRENT_PROJECT_VERSION: "([^"]+)"', render_code, "iOS CURRENT_PROJECT_VERSION"),
    ("apple/macOS/project.yml", r'MARKETING_VERSION: "([^"]+)"', render_core, "macOS MARKETING_VERSION"),
    ("apple/macOS/project.yml", r'CURRENT_PROJECT_VERSION: "([^"]+)"', render_code, "macOS CURRENT_PROJECT_VERSION"),
    ("apple/macOS/CameraExtension/project.yml", r'MARKETING_VERSION: "([^"]+)"', render_core, "camera extension MARKETING_VERSION"),
    ("apple/macOS/CameraExtension/project.yml", r'CURRENT_PROJECT_VERSION: "([^"]+)"', render_code, "camera extension CURRENT_PROJECT_VERSION"),
    ("apple/macOS/Casks/snapeye.rb", r'(?m)^\s*version "([^"]+)"', render_full, "Homebrew cask"),
    ("flake.nix", r'version = "([^"]+)";', render_full, "Nix flake"),
    ("packaging/linux/PKGBUILD", r"(?m)^pkgver=(\S+)", lambda v: v.replace("-", "_"), "AUR PKGBUILD (pkgver cannot hold a hyphen)"),
    ("packaging/linux/io.github.blaineam.SnapEye.metainfo.xml", r'<release version="([^"]+)"', render_full, "AppStream metainfo (newest release)"),
]

# Info.plists must take the build settings so they cannot drift: checked, not written.
PLIST_MUST_USE_SETTINGS = [
    "apple/iOS/Resources/Info.plist",
    "apple/iOS/Resources/Broadcast-Info.plist",
    "apple/macOS/App/Resources/Info.plist",
    "apple/macOS/CameraExtension/Info.plist",
]


def read_version(root):
    v = (root / "VERSION").read_text(encoding="utf-8").strip()
    parse(v)
    return v


def current(root, entry):
    path, rx, _render, _label = entry
    p = root / path
    if not p.exists():
        return None
    m = re.search(rx, p.read_text(encoding="utf-8"))
    return m.group(1) if m else None


def problems(root):
    v = read_version(root)
    out = []
    for entry in CONSUMERS:
        path, _rx, render, label = entry
        got = current(root, entry)
        want = render(v)
        if got is None:
            out.append(f"{path}: cannot find the version ({label})")
        elif got != want:
            out.append(f"{path}: {label} is {got}, VERSION wants {want}")
    for path in PLIST_MUST_USE_SETTINGS:
        p = root / path
        if not p.exists():
            continue
        text = p.read_text(encoding="utf-8")
        for key, setting in (("CFBundleShortVersionString", "MARKETING_VERSION"), ("CFBundleVersion", "CURRENT_PROJECT_VERSION")):
            m = re.search(rf"<key>{key}</key>\s*<string>([^<]*)</string>", text)
            if m and m.group(1) != f"$({setting})":
                out.append(f"{path}: {key} is {m.group(1)!r}, it must be $({setting})")
    lock = root / "Cargo.lock"
    if lock.exists():
        stale = set()
        for name, ver in re.findall(r'(?m)^name = "((?:snapeye|studio)-[^"]+)"\nversion = "([^"]+)"', lock.read_text(encoding="utf-8")):
            if ver != v:
                stale.add(f"{name} {ver}")
        if stale:
            out.append(f"Cargo.lock: workspace crates at the wrong version ({', '.join(sorted(stale)[:3])}...); run cargo update --workspace --offline")
    return out


def set_version(root, v):
    parse(v)
    (root / "VERSION").write_text(v + "\n", encoding="utf-8", newline="\n")
    for path, rx, render, _ in CONSUMERS:
        p = root / path
        if not p.exists():
            continue
        text = p.read_text(encoding="utf-8")
        new, n = re.subn(rx, lambda m: m.group(0).replace(m.group(1), render(v)), text, count=1)
        if n == 0:
            raise SystemExit(f"{path}: pattern not found, cannot set the version")
        p.write_text(new, encoding="utf-8", newline="\n")
    lock = root / "Cargo.lock"
    if lock.exists():
        t = lock.read_text(encoding="utf-8")
        t = re.sub(r'(?m)^(name = "(?:snapeye|studio)-[^"]+"\nversion = ")[^"]+(")', lambda m: m.group(1) + v + m.group(2), t)
        lock.write_text(t, encoding="utf-8", newline="\n")


def bump(v, level):
    a, b, c, _ = parse(v)
    return {"major": f"{a + 1}.0.0", "minor": f"{a}.{b + 1}.0", "patch": f"{a}.{b}.{c + 1}"}[level]


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=str(ROOT))
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("get", "code", "core", "build", "check"):
        sub.add_parser(name)
    sub.add_parser("set").add_argument("version")
    sub.add_parser("bump").add_argument("level", choices=["major", "minor", "patch"])
    a = ap.parse_args(argv)
    root = Path(a.root)
    if a.cmd == "get":
        print(read_version(root))
    elif a.cmd == "code":
        print(code(read_version(root)))
    elif a.cmd == "core":
        print(core(read_version(root)))
    elif a.cmd == "build":
        # The App Store build number: <code>.<run + 100>. Every upload of one version needs a higher one; the offset keeps
        # CI above the builds uploaded by hand before the first tag run (1000099.1, 1000099.2).
        print(f"{code(read_version(root))}.{int(os.environ.get('GITHUB_RUN_NUMBER') or 0) + 100}")
    elif a.cmd == "set":
        set_version(root, a.version)
        print(f"VERSION and {len(CONSUMERS)} consumers set to {a.version}")
    elif a.cmd == "bump":
        v = bump(read_version(root), a.level)
        set_version(root, v)
        print(v)
    elif a.cmd == "check":
        bad = problems(root)
        for line in bad:
            print("MISMATCH", line, file=sys.stderr)
        if bad:
            return 1
        print(f"all {len(CONSUMERS)} consumers match VERSION {read_version(root)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
