"""Build SVGs from exported production cells and a standalone design comparison.

Run after: cargo test export_conversation_design -- --ignored
No network, model calls, browser screenshots, or production data are involved.
"""
import html
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
examples = json.loads((ROOT / "scenarios.json").read_text(encoding="utf-8"))
manifest = {}
for kind in examples:
    for width in (64, 36):
        name = f"{kind}-{width}"
        source = ROOT / "implemented" / f"{name}.json"
        data = json.loads(source.read_text(encoding="utf-8"))
        assert data["width"] == width
        assert len(data["cells"]) == width * data["height"]
        svg = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{width * 10}" height="{data["height"] * 20}" viewBox="0 0 {width * 10} {data["height"] * 20}">']
        # Wide glyph continuation cells are reset placeholders in Ratatui.
        # A native terminal writes the leading glyph/style across both columns;
        # do not paint those skipped continuation cells as independent spaces.
        for y in range(data["height"]):
            x = 0
            while x < width:
                cell = data["cells"][y * width + x]
                columns = cell["columns"]
                color = ",".join(map(str, cell["bg"]))
                svg.append(f'<rect x="{x * 10}" y="{y * 20}" width="{columns * 10}" height="20" fill="rgb({color})"/>')
                x += columns
        for y in range(data["height"]):
            x = 0
            while x < width:
                cell = data["cells"][y * width + x]
                columns = cell["columns"]
                if cell["text"].strip():
                    color = ",".join(map(str, cell["fg"]))
                    weight = ' font-weight="bold"' if cell["bold"] else ""
                    svg.append(f'<text x="{x * 10}" y="{y * 20 + 16}" font-family="Consolas,Microsoft YaHei,monospace" font-size="16" textLength="{columns * 10}" lengthAdjust="spacingAndGlyphs" fill="rgb({color})"{weight}>{html.escape(cell["text"])}</text>')
                x += columns
        svg.append("</svg>")
        (ROOT / "implemented" / f"{name}.svg").write_text("".join(svg), encoding="utf-8")
        manifest[name] = {"rows": data["rows"], "height": data["height"]}

template = (ROOT / "comparison.template.html").read_text(encoding="utf-8")
template = template.replace("/* EXAMPLES */", json.dumps(examples, ensure_ascii=False))
template = template.replace("/* MANIFEST */", json.dumps(manifest, ensure_ascii=False))
(ROOT / "comparison.html").write_text(template, encoding="utf-8")
print(f"Built {len(manifest)} SVGs and comparison.html from production draw cells")
