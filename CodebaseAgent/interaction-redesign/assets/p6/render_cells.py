"""Render the P6 Ratatui TestBackend evidence; requires Pillow and Windows fonts."""
import json
import os
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

project = Path(__file__).resolve().parents[3]
fonts = Path(os.environ.get("WINDIR", "C:/Windows")) / "Fonts"
latin = ImageFont.truetype(str(fonts / "consola.ttf"), 16)
cjk = ImageFont.truetype(str(fonts / "msyh.ttc"), 16)
cell_width, cell_height = 10, 24

for name in ["recovery-conversation", "recovery-wide", "recovery-narrow"]:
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
    image.save(Path(__file__).parent / f"{name}.png")
