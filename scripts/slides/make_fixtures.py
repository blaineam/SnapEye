#!/usr/bin/env python3
"""Generate PPTX fixture decks with python-pptx (MIT) plus expectations.json describing what the
importer must find. Usage: make_fixtures.py OUTDIR. Used by CI and for the checked-in decks."""
import io, json, sys
from pathlib import Path
from pptx import Presentation
from pptx.util import Emu, Pt, Inches
from pptx.dml.color import RGBColor
from pptx.enum.shapes import MSO_SHAPE
from pptx.enum.text import PP_ALIGN
from PIL import Image

out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
exp = {}

def png(color, size=(64, 48)):
    b = io.BytesIO(); Image.new("RGB", size, color).save(b, "PNG"); return b.getvalue()

# 1. basic: layouts, placeholders, notes
p = Presentation()
s = p.slides.add_slide(p.slide_layouts[0])
s.shapes.title.text = "Welcome Home"
s.placeholders[1].text = "Sunday service"
s.notes_slide.notes_text_frame.text = "Greet everyone"
s = p.slides.add_slide(p.slide_layouts[1])
s.shapes.title.text = "Announcements"
tf = s.placeholders[1].text_frame
tf.text = "Potluck after service"
tf.add_paragraph().text = "Youth night Friday"
s.notes_slide.notes_text_frame.text = "Mention the sign-up sheet"
p.save(out / "basic.pptx")
exp["basic.pptx"] = {"slides": 2, "aspect": 4 / 3,
    "texts": [["Welcome Home", "Sunday service"], ["Announcements", "Potluck after service", "Youth night Friday"]],
    "notes": ["Greet everyone", "Mention the sign-up sheet"], "warnings": 0}

# 2. styled: runs, colours, shapes, picture, background, 16:9
p = Presentation(); p.slide_width = Inches(13.333); p.slide_height = Inches(7.5)
s = p.slides.add_slide(p.slide_layouts[6])
s.background.fill.solid(); s.background.fill.fore_color.rgb = RGBColor(0x10, 0x20, 0x60)
tb = s.shapes.add_textbox(Inches(1), Inches(1), Inches(11), Inches(2))
para = tb.text_frame.paragraphs[0]; para.alignment = PP_ALIGN.CENTER
for text, bold, ital, col, sz in [("Plain ", False, False, "FFFFFF", 40), ("Bold ", True, False, "FFFFFF", 40),
                                  ("Red italic", False, True, "FF0000", 40)]:
    r = para.add_run(); r.text = text; r.font.bold = bold; r.font.italic = ital
    r.font.size = Pt(sz); r.font.color.rgb = RGBColor.from_string(col)
sh = s.shapes.add_shape(MSO_SHAPE.OVAL, Inches(1), Inches(4), Inches(3), Inches(2))
sh.fill.solid(); sh.fill.fore_color.rgb = RGBColor(0, 0xC8, 0)
sh2 = s.shapes.add_shape(MSO_SHAPE.RECTANGLE, Inches(5), Inches(4), Inches(3), Inches(2))
sh2.fill.solid(); sh2.fill.fore_color.rgb = RGBColor(0, 0, 0xC8)
sh2.text_frame.text = "In a box"
s.shapes.add_picture(io.BytesIO(png((200, 0, 200))), Inches(9), Inches(4), Inches(3), Inches(2))
p.save(out / "styled.pptx")
exp["styled.pptx"] = {"slides": 1, "aspect": 16 / 9, "texts": [["Plain Bold Red italic", "In a box"]], "notes": [""],
    "background": [0x10, 0x20, 0x60], "red_run": "Red italic", "bold_run": "Bold ", "pictures": 1,
    "ellipse_fill": [0, 0xC8, 0], "rect_fill": [0, 0, 0xC8], "warnings": 0}

# 3. many slides in order
p = Presentation()
for i in range(12):
    s = p.slides.add_slide(p.slide_layouts[5]); s.shapes.title.text = f"Slide {i + 1}"
p.save(out / "many.pptx")
exp["many.pptx"] = {"slides": 12, "aspect": 4 / 3, "texts": [[f"Slide {i + 1}"] for i in range(12)],
    "notes": [""] * 12, "warnings": 0}

# 4. a table: not drawn by the parser, must be reported
p = Presentation()
s = p.slides.add_slide(p.slide_layouts[5]); s.shapes.title.text = "Schedule"
s.shapes.add_table(2, 2, Inches(1), Inches(2), Inches(6), Inches(1)).table.cell(0, 0).text = "9am"
p.save(out / "table.pptx")
exp["table.pptx"] = {"slides": 1, "aspect": 4 / 3, "texts": [["Schedule", "9am"]], "notes": [""], "warnings": 0}

# 5. a hand-written two-page text PDF (standard Helvetica), 16:9 pages
def make_pdf(pages):
    objs = []
    def add(b): objs.append(b); return len(objs)
    add(b"<< /Type /Catalog /Pages 2 0 R >>")
    kids = " ".join(f"{3 + 2 * i} 0 R" for i in range(len(pages)))
    add(f"<< /Type /Pages /Kids [{kids}] /Count {len(pages)} >>".encode())
    font_id = 3 + 2 * len(pages)
    for i, text in enumerate(pages):
        add(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 960 540] /Contents {4 + 2 * i} 0 R /Resources << /Font << /F1 {font_id} 0 R >> >> >>".encode())
        stream = f"BT /F1 72 Tf 100 250 Td ({text}) Tj ET".encode()
        add(b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream")
    add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    out = b"%PDF-1.4\n"; offs = []
    for i, o in enumerate(objs):
        offs.append(len(out)); out += f"{i + 1} 0 obj\n".encode() + o + b"\nendobj\n"
    x = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
    for o in offs: out += f"{o:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n".encode()
    return out
(out / "text.pdf").write_bytes(make_pdf(["Hello Church", "Page Two"]))

(out / "expectations.json").write_text(json.dumps(exp, indent=1))
print("wrote", out)
