"""Render exported Ratatui cells for review; these are not native screenshots.

Requires Pillow only for this optional documentation renderer. No product dependency.
Run export_permission_ui_buffers first, then run this script on Windows.
"""
from pathlib import Path
import html
import json
import unicodedata

from PIL import Image, ImageDraw, ImageFont


directory = Path(__file__).resolve().parent / "implemented"
fonts = Path("C:/Windows/Fonts")
latin = ImageFont.truetype(str(fonts / "consola.ttf"), 16)
latin_bold = ImageFont.truetype(str(fonts / "consolab.ttf"), 16)
cjk = ImageFont.truetype(str(fonts / "msyh.ttc"), 16)
cjk_bold = ImageFont.truetype(str(fonts / "msyhbd.ttc"), 16)
sections = []
for source in sorted(directory.glob("*.json")):
    data = json.loads(source.read_text(encoding="utf-8"))
    width, height = data["width"], data["height"]
    assert len(data["cells"]) == width * height
    image = Image.new("RGB", (width * 10, height * 22), (18, 20, 23))
    draw = ImageDraw.Draw(image)
    for y in range(height):
        x = 0
        while x < width:
            cell = data["cells"][y * width + x]
            text = cell["text"]
            columns = max(1, sum(2 if unicodedata.east_asian_width(ch) in ("F", "W") else 1 for ch in text))
            columns = min(columns, width - x)
            # Reset is retained as null by the exporter. Wide-glyph continuation
            # cells are skipped above; remaining empty default cells use the
            # panel backdrop for this illustration, not a claimed terminal RGB.
            draw.rectangle((x * 10, y * 22, (x + columns) * 10 - 1, (y + 1) * 22 - 1), fill=tuple(cell["bg"] or [18, 20, 23]))
            if text.strip():
                wide = any(unicodedata.east_asian_width(ch) in ("F", "W") for ch in text)
                font = (cjk_bold if cell["bold"] else cjk) if wide else (latin_bold if cell["bold"] else latin)
                assert cell["fg"] is not None, "Visible fixture glyph needs an explicit color"
                draw.text((x * 10, y * 22 + 2), text, font=font, fill=tuple(cell["fg"]), anchor="lt")
            x += columns
    name = source.with_suffix(".png").name
    image.save(directory / name)
    label = html.escape(source.stem)
    sections.append(f'<article><h2>{label} · {width}×{height}</h2><img src="{name}" alt="{label}"><p><a href="{source.name}">原始字符缓冲</a></p></article>')
assert sections, "Run export_permission_ui_buffers first"
page = '<!doctype html><meta charset="utf-8"><title>权限界面实际绘制</title><style>body{background:#0c0c0c;color:#d6dfe7;font:16px/1.6 Consolas,Microsoft YaHei,monospace;margin:24px}article{margin:28px 0}h1,h2{font-size:16px}img{max-width:100%;height:auto}a{color:#83d4ed}</style><h1>权限界面实际绘制</h1><p>生产 draw → Ratatui TestBackend → 字符、颜色与背景导出。请求均为离线合成夹具；字体由 Pillow 渲染，不是原生终端截图。</p>' + "".join(sections)
(directory / "index.html").write_text(page, encoding="utf-8")
print(f"Rendered {len(sections)} production buffer samples")
