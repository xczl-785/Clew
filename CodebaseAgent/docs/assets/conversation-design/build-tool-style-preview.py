"""Build a design-only comparison from preserved production cells; never edit fixtures."""
import json
from pathlib import Path

root = Path(__file__).resolve().parent
data = {}
for scene in ("tools-details", "tools-failure", "tool-states"):
    for width in (64, 36):
        key = f"{scene}-{width}"
        data[key] = json.loads((root / "implemented" / f"{key}.json").read_text(encoding="utf-8"))
template = (root / "tool-style-preview.template.html").read_text(encoding="utf-8")
(root / "tool-style-preview.html").write_text(
    template.replace("/* CELLS */", json.dumps(data, ensure_ascii=False)), encoding="utf-8"
)
print("Built design-only tool-style-preview.html; production fixtures unchanged")
