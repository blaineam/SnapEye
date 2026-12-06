#!/usr/bin/env python3
"""Turn the demo studio pack (design/demo-studio/demo-studio.json) into the state the remote server shows
(design/STUDIO-PROTOCOL.md: title, status, live, controls, items), so the store pictures of the Android
Remote tab show the pack's real scenes, titles and mixer. usage: state-from-pack.py PACK.json > state.json"""
import json, sys

pack = json.load(open(sys.argv[1]))
scenes = {s["id"]: s["name"] for s in pack["scenes"]}
program = pack["start"]["program"]
preview = pack["start"].get("preview")
controls = [{"id": "take", "label": f"Take {scenes.get(preview, 'preview')} to air", "primary": True}]
for s in pack["scenes"]:
    controls.append({"id": f"preview:{s['id']}", "label": s["name"], "active": s["id"] == program})
for g in pack.get("graphics", []):
    if g.get("kind") in ("lower_third", "name_strap"):
        who = (g.get("fields") or {}).get("name")
        controls.append({"id": f"title:{g['id']}", "label": f"Title: {who or g['name']}"})
controls.append({"id": "title_off", "label": "Titles out"})
controls.append({"id": "record", "label": "Stop recording", "active": True})
levels = [(-14.0, -9.0), (-17.0, -12.0), (-30.0, -24.0), (-60.0, -50.0)]
items = [
    {"kind": "channel", "id": m["id"], "name": m["name"], "peak_db": levels[i % 4][0], "hold_db": levels[i % 4][1], "mute": False}
    for i, m in enumerate(pack["mixer"])
]
json.dump({
    "title": pack.get("name", "SnapEye Studio"),
    "status": f"Program: {scenes.get(program, program)}   Preview: {scenes.get(preview, '-')}",
    "live": True, "controls": controls, "items": items,
}, sys.stdout, indent=1)
