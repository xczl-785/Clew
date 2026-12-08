"""Generate inert bootstrap data; Python is a development-only dependency."""
import argparse
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parent.parent


def generate(check=False):
    registry = json.loads((ROOT / "locales/manifest.json").read_text(encoding="utf-8"))
    messages = json.loads((ROOT / "locales/installer/messages.json").read_text(encoding="utf-8"))
    locales = [entry["id"] for entry in registry]
    translated = {locale: {} for locale in locales}
    lines = []
    for entry in registry:
        fields = ["locale", entry["id"], entry["language"], entry["script"],
                  ",".join(entry["regions"]) or "-", str(entry["default"]).lower()]
        lines.append("|".join(fields))
    for key, message in messages.items():
        assert re.fullmatch(r"installer-[a-z-]+", key), key
        assert message["context"], key
        assert set(message["translations"]) == set(locales), key
        expected = set(message["args"])
        for locale, value in message["translations"].items():
            assert not any(char in value for char in "\n\r\t|"), key
            assert set(re.findall(r"\{([a-z_]+)\}", value)) == expected, key
            assert not re.search(r"[{}]", re.sub(r"\{[a-z_]+\}", "", value)), key
            translated[locale][key] = value
            lines.append("|".join(["message", locale, key, value]))
    outputs = {
        "installer.json": json.dumps({"locales": registry, "messages": translated}, ensure_ascii=False, indent=2) + "\n",
        "installer.tsv": "\n".join(lines) + "\n",
    }
    folder = ROOT / "scripts/generated"
    folder.mkdir(exist_ok=True)
    for name, content in outputs.items():
        path = folder / name
        if check:
            assert path.read_text(encoding="utf-8") == content, f"Regenerate {path}"
        else:
            path.write_text(content, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    generate(parser.parse_args().check)
