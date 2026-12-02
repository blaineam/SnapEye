#!/usr/bin/env python3
"""Syntax-checks the app's web pages: every inline <script> and app.js must parse, every local
file the pages reference must exist, and no page may use a yellow/gold/amber colour.
Needs Node only for the syntax check; skipped (with a note) if it isn't installed."""
import pathlib, re, shutil, subprocess, sys, tempfile

UI = pathlib.Path(__file__).resolve().parent.parent / "crates" / "snapeye-app" / "ui"
errors = []
node = shutil.which("node")
for page in sorted(UI.glob("*.html")):
    text = page.read_text(encoding="utf-8")
    for ref in re.findall(r'(?:src|href)="([^"#?]+)"', text):
        if ref.startswith(("http://", "https://")):
            continue
        if not (UI / ref).exists():
            errors.append(f"{page.name}: references missing file {ref}")
    if re.search(r"\b(gold|amber|yellow)\b|#(?:fbbf24|facc15|eab308)", text, re.I):
        errors.append(f"{page.name}: uses a yellow/gold/amber colour")
    if node:
        for i, code in enumerate(re.findall(r"<script>(.*?)</script>", text, re.S)):
            with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as f:
                f.write(code)
            r = subprocess.run([node, "--check", f.name], capture_output=True, text=True)
            if r.returncode:
                errors.append(f"{page.name} script {i}: {r.stderr.strip().splitlines()[-1] if r.stderr.strip() else 'syntax error'}")
if node:
    r = subprocess.run([node, "--check", str(UI / "app.js")], capture_output=True, text=True)
    if r.returncode:
        errors.append(f"app.js: {r.stderr.strip()}")
else:
    print("note: node not found; skipped the JavaScript syntax check")
css = (UI / "app.css").read_text()
if re.search(r"\b(gold|amber|yellow)\b|#(?:fbbf24|facc15|eab308)", css, re.I):
    errors.append("app.css: uses a yellow/gold/amber colour")
print("\n".join(errors) or f"ok: {len(list(UI.glob('*.html')))} pages")
sys.exit(1 if errors else 0)
