"""Compare captured production output against the approved spacing change."""
import json
from pathlib import Path

root = Path(__file__).resolve().parent
count = 0
for path in root.glob("*.json"):
    before = json.loads(path.read_text(encoding="utf-8"))
    after = json.loads((root / "implemented" / path.name).read_text(encoding="utf-8"))
    width, height = before["width"], before["height"]
    bottom = before["input"]["y"] + before["input"]["height"] - 1
    bottom_blank = all(not c["text"].strip() for c in before["cells"][bottom*width:(bottom+1)*width])
    merged = height >= 16 and before["fixture"] != "language-popup" and bottom_blank
    delta = int(merged)
    assert after["help_rows"] == before["help_rows"] - delta, path.name
    assert after["body"]["height"] == before["body"]["height"] + delta, path.name
    assert after["input"]["height"] == before["input"]["height"], path.name
    assert after["input"]["y"] == before["input"]["y"] + delta, path.name
    dock = before["body"]["y"] + before["body"]["height"]
    end = before["input"]["y"] + before["input"]["height"]
    assert before["cells"][dock*width:end*width] == after["cells"][(dock+delta)*width:(end+delta)*width], f"{path.name}: dock/input content changed"
    assert before["cells"][(height-2)*width:] == after["cells"][(height-2)*width:], f"{path.name}: help content changed"
    count += 1
print(f"PASS: {count} production snapshots match approved geometry; dock/input/help cells preserved.")
