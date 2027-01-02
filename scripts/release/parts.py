#!/usr/bin/env python3
"""Says whether a version ships a part: parts.py VERSION PART prints true or false.

.github/release-parts.json names what a version leaves out. A candidate (X.Y.Z-rc.N, X.Y.Z-beta.N) follows X.Y.Z.
"""
import json
import pathlib
import sys

PARTS = ("app-store",)
FILE = pathlib.Path(__file__).resolve().parents[2] / ".github" / "release-parts.json"


def ships(version, part, table=None):
    if part not in PARTS:
        raise SystemExit(f"error: unknown part {part!r}; known: {', '.join(PARTS)}")
    table = json.loads(FILE.read_text()) if table is None else table
    without = table.get(version.split("-")[0], {}).get("without", [])
    unknown = [p for p in without if p not in PARTS]
    if unknown:
        raise SystemExit(f"error: {FILE.name} leaves out unknown parts: {', '.join(unknown)}")
    return part not in without


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: parts.py VERSION PART")
    print("true" if ships(sys.argv[1], sys.argv[2]) else "false")
