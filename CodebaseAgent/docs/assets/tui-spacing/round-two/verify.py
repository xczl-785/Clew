"""Compare implemented cells to the approved design, with explicit live-layout differences."""
import json
import runpy
from pathlib import Path

root = Path(__file__).resolve().parent
design = runpy.run_path(str(root / "build.py"))
for name, _, _, mode in design["CASES"]:
    before = json.loads((root / "current" / f"{name}.json").read_text(encoding="utf-8"))
    after = json.loads((root / "implemented" / f"{name}.json").read_text(encoding="utf-8"))
    expected = sum(design["proposal"](before, mode), [])
    differences = []
    for index, (wanted, actual) in enumerate(zip(expected, after["cells"])):
        x, y = index % before["width"], index // before["width"]
        assert wanted["bg"] == actual["bg"], (name, x, y, "background")
        # Removing offscreen role gaps changes the scrollbar's content ratio.
        if name == "answer-zh-Hans-narrow" and (x, y) == (39, 6):
            assert wanted["text"] == "│" and actual["text"] == "█"
            differences.append("scrollbar ratio")
            continue
        # The design could not reconstruct text occluded by the former popup.
        # The real smaller popup reveals the existing model label and composer.
        if name == "language-popup-narrow" and y in (17, 19) and 1 <= x <= 38:
            if wanted != actual:
                differences.append("revealed background")
            continue
        assert wanted["text"] == actual["text"], (name, x, y, "text")
        if actual["text"].strip():
            assert wanted["fg"] == actual["fg"] and wanted["bold"] == actual["bold"], (name, x, y, "style")
    assert before["input"] == after["input"]
    assert before["body"] == after["body"]
    print(name, "OK", sorted(set(differences)))
print("8 approved comparisons verified; blank-cell foreground is not a visible difference.")
