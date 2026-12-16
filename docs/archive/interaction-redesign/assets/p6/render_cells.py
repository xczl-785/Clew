"""Render Ratatui TestBackend evidence (P6 by default); needs Pillow and Windows fonts."""
import json
import os
import argparse
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

project = Path(__file__).resolve().parents[3]
fonts = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts"
latin = ImageFont.truetype(str(fonts / "consola.ttf"), 16)
cjk = ImageFont.truetype(str(fonts / "msyh.ttc"), 16)
cell_width, cell_height = 10, 24
arguments = argparse.ArgumentParser()
arguments.add_argument("names", nargs="*", default=["recovery-conversation", "recovery-wide", "recovery-narrow"])
arguments.add_argument("--output-dir", default="docs/archive/interaction-redesign/assets/p6")
options = arguments.parse_args()
output_dir = project / options.output_dir
output_dir.mkdir(parents=True, exist_ok=True)

for name in options.names:
    data = json.loads((project / "tmp/interaction-reference/p4a" / f"{name}.json").read_text(encoding="utf-8"))
    image = Image.new("RGB", (data["width"] * cell_width, data["height"] * cell_height))
    draw = ImageDraw.Draw(image)
    for index, cell in enumerate(data["cells"]):
        x = index % data["width"] * cell_width
        y = index // data["width"] * cell_height
        draw.rectangle((x, y, x + cell_width - 1, y + cell_height - 1), fill=tuple(cell["bg"]))
    # Backgrounds first, so the second cell of a wide glyph cannot erase it.
    for index, cell in enumerate(data["cells"]):
        x = index % data["width"] * cell_width
        y = index // data["width"] * cell_height
        text = cell["text"]
        font = cjk if any(ord(char) >= 0x2E80 for char in text) else latin
        draw.text((x, y + 2), text, font=font, fill=tuple(cell["fg"]))
    image.save(output_dir / f"{name}.png")
