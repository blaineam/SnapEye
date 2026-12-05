#!/usr/bin/env python3
"""Switch rows on docs/download from "Soon" to live links, from docs/assets/downloads.json.

Each key may be null (stays "Soon") or {"url": "https://...", "text": "link text (optional)"}.
Run it when a version is really released; the site is mirrored by the portfolio, so commit the result.
Rows already switched are updated again, and a key set back to null returns to "Soon".
"""
import json
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
data = json.loads((root / "docs/assets/downloads.json").read_text(encoding="utf-8"))
page = root / "docs/download/index.html"
html = page.read_text(encoding="utf-8")
default_url = "https://github.com/blaineam/SnapEye/releases"
for key, val in data.items():
    if key.startswith("_"):
        continue
    row = re.search(rf'<tr data-dl="{re.escape(key)}">.*?</tr>', html, re.S)
    if not row:
        print(f"no row for {key}", file=sys.stderr)
        continue
    old = row.group(0)
    new = old
    if val:
        new = re.sub(r'(<a data-dl-link href=")[^"]*(")', lambda m: m.group(1) + val["url"] + m.group(2), new)
        new = re.sub(r'<span class="tag [a-z]+" data-dl-tag>[^<]*</span>', '<span class="tag done" data-dl-tag>Available now</span>', new)
        if val.get("text"):
            new = re.sub(r'(<a data-dl-link href="[^"]*">)[^<]*(</a>)', lambda m: m.group(1) + val["text"] + m.group(2), new, count=1)
    else:
        new = re.sub(r'(<a data-dl-link href=")[^"]*(")', lambda m: m.group(1) + default_url + m.group(2), new)
        new = re.sub(r'<span class="tag [a-z]+" data-dl-tag>[^<]*</span>', '<span class="tag planned" data-dl-tag>Soon</span>', new)
    html = html.replace(old, new)
page.write_text(html, encoding="utf-8", newline="\n")
print("updated", page)
