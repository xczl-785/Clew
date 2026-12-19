#!/usr/bin/env python3
"""Create an audit summary from Rune's raw --tree and live socket tree dumps."""
import argparse
import hashlib
import json
from pathlib import Path
import re

MARKERS = {
    "rune-headless-conversation": ("projects", "conversation", "workspace", "transcript", "composer-input"),
    "rune-headless-long": ("projects", "transcript", "fixture-thread:524"),
    "rune-headless-review": ("workspace", "unified-diff", "review-horizontal-scroll"),
    "rune-native-m1-history": ("projects", "conversation", "transcript", "composer-input"),
    "rune-native-m1-send": ("transcript", "copy-code-0", "composer-input"),
    "rune-native-m2-file-search": ("find-files", "file-result:0"),
    "rune-native-m2-review": ("workspace", "review-horizontal-scroll", "unified-diff"),
    "rune-native-m2-search": ("session-search-input", "session-search-dialog"),
    "rune-native-m2-edit": ("edit-inline", "edit-sent-input", "submit-edit"),
    "rune-native-m2-fork": ("create-fork",),
    "rune-native-m2-child-record": ("workspace-scroll", "subagent-records"),
}
for choice in ("once", "deny", "abort"):
    MARKERS[f"rune-native-m1-approval-{choice}"] = ("composer-dock", "composer-input")
CONTENT = {
    "rune-native-m1-send": "The project is ready to review.",
    "rune-native-m2-review": "+fn main() {}",
    "rune-native-m2-file-search": "main.rs",
    "rune-native-m2-child-record": "The child examined the fixture.",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, help="directory of raw Rune trees")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    records = {}
    for name, markers in MARKERS.items():
        infile = args.input / (name + (".tree.txt" if name.startswith("rune-headless") else ".tree.json"))
        raw = json.loads(infile.read_text())
        data = raw["tree"] if "tree" in raw else raw
        elements = data["elements"]
        rects = {}
        for key in markers:
            node = next((e for e in elements if e.get("key") == key), None)
            assert node is not None, f"{name}: missing key {key}"
            rects[key] = node["rect"]
        if name in CONTENT:
            text = " ".join((e.get("text") or "") for e in elements)
            assert CONTENT[name].replace(" ", "") in text.replace(" ", ""), name
        if "-approval-" in name:
            expected = name.rsplit("-", 1)[1]
            action = next((e for e in elements if re.fullmatch(
                r"approval:\d+:" + expected, e.get("key") or "")), None)
            assert action is not None, f"{name}: missing live {expected} action"
            rects[expected] = action["rect"]
        records[name] = {"viewport": data["viewport"], "scale": data["scale"],
                         "elements_seen": len(elements), "anchor_rects": rects,
                         "raw_tree_sha256": hashlib.sha256(infile.read_bytes()).hexdigest()}
    long = json.loads((args.input / "rune-headless-long.tree.txt").read_text())
    mounted = {e["key"] for e in long["elements"] if re.fullmatch(r"fixture-thread:\d+", e.get("key") or "")}
    assert 1 <= len(mounted) < 525
    records["rune-headless-long"]["mounted_of_525"] = len(mounted)
    args.output.write_text(json.dumps(records, indent=2) + "\n")


if __name__ == "__main__":
    main()
