#!/usr/bin/env python3
"""Checks the marketing site in docs/.

The site is mirrored by another site under a sub-path, so it must work from
any base URL. This fails on:
  * root-relative links (href="/x") and links to local files that don't exist
  * pages missing <title>, a description, a canonical link, or og:image
  * meta descriptions over 160 characters (the host site trims them)
  * images without alt text (empty alt is fine for decoration)
  * duplicate ids within a page
  * yellow/gold/amber colours (a house rule for this project)
Run from anywhere: python3 scripts/check-site.py
"""
import re
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlparse

DOCS = Path(__file__).resolve().parent.parent / "docs"
URL_ATTRS = {"href", "src"}
BANNED_COLOURS = re.compile(r"\b(gold|amber|yellow)\b|#(?:f5b[0-9a-f]{3}|fb[0-9a-f]{4}|ffd[0-9a-f]{3}|eab308|facc15|fbbf24)\b", re.I)


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links, self.ids, self.problems = [], [], []
        self.title = ""
        self.in_title = False
        self.meta, self.canonical = {}, False

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "title":
            self.in_title = True
        if tag == "meta":
            key = a.get("name") or a.get("property")
            if key:
                self.meta[key] = a.get("content", "")
        if tag == "link" and a.get("rel") == "canonical":
            self.canonical = True
        if tag == "img" and "alt" not in a:
            self.problems.append(f"<img src={a.get('src')!r}> has no alt attribute")
        if "id" in a:
            self.ids.append(a["id"])
        for k in URL_ATTRS:
            if k in a and a[k]:
                self.links.append(a[k])

    def handle_endtag(self, tag):
        if tag == "title":
            self.in_title = False

    def handle_data(self, data):
        if self.in_title:
            self.title += data


def main() -> int:
    errors = []
    pages = sorted(DOCS.rglob("*.html"))
    if not pages:
        errors.append("no pages found in docs/")
    for page in pages:
        rel = page.relative_to(DOCS)
        text = page.read_text(encoding="utf-8")
        p = Page()
        p.feed(text)
        for msg in p.problems:
            errors.append(f"{rel}: {msg}")
        if not p.title.strip():
            errors.append(f"{rel}: missing <title>")
        for key in ("description", "og:title", "og:description", "og:image"):
            if not p.meta.get(key):
                errors.append(f"{rel}: missing meta {key}")
        if not p.canonical:
            errors.append(f"{rel}: missing canonical link")
        if len(p.meta.get("description", "")) > 160:
            errors.append(f"{rel}: meta description is {len(p.meta['description'])} characters (max 160)")
        dupes = {i for i in p.ids if p.ids.count(i) > 1}
        if dupes:
            errors.append(f"{rel}: duplicate ids {sorted(dupes)}")
        for link in p.links:
            u = urlparse(link)
            if u.scheme in ("http", "https", "mailto") or link.startswith("#"):
                continue
            if link.startswith("/"):
                errors.append(f"{rel}: root-relative link {link!r} breaks when mirrored under a sub-path")
                continue
            target = (page.parent / unquote(u.path)).resolve()
            if target.is_dir():
                target = target / "index.html"
            if not target.exists():
                errors.append(f"{rel}: broken link {link!r}")
        if BANNED_COLOURS.search(text):
            errors.append(f"{rel}: uses a yellow/gold/amber colour")
    for css in DOCS.rglob("*.css"):
        t = css.read_text(encoding="utf-8")
        if BANNED_COLOURS.search(t):
            errors.append(f"{css.relative_to(DOCS)}: uses a yellow/gold/amber colour")
        if re.search(r"url\(\s*['\"]?/(?!/)", t):
            errors.append(f"{css.relative_to(DOCS)}: root-relative url()")
    for f in ("favicon.png", "favicon.svg", "apple-touch-icon.png", "og-poster.png"):
        if not (DOCS / f).exists():
            errors.append(f"docs/{f} is missing")
    if errors:
        print("\n".join(errors))
        print(f"\n{len(errors)} problem(s) in {len(pages)} page(s)")
        return 1
    print(f"ok: {len(pages)} pages")
    return 0


if __name__ == "__main__":
    sys.exit(main())
