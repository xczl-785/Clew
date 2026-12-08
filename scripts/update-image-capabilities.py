#!/usr/bin/env python3
"""Offline, reviewed projection of a pinned models.dev source archive (Python 3.11+).

No runtime fetch and no model-name selection. See third_party/models-dev/README.md.
"""
import argparse
import copy
import hashlib
import io
import json
from pathlib import Path
import re
import tarfile
import tomllib

COMMIT = "41ec67059bcf7d8d46b71ea737e03ec8a2645900"
ARCHIVE_SHA256 = "2fb455ec85491b9f77ab5315b3b1789234bd7a66445281a165f58ebcd9352608"


def generate(archive):
    raw = archive.read_bytes()
    if hashlib.sha256(raw).hexdigest() != ARCHIVE_SHA256:
        raise ValueError("source archive digest differs from the reviewed revision")
    prefix = "models.dev-" + COMMIT + "/"
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as tar:
        def text(path):
            member = tar.getmember(prefix + path)
            if not member.isfile():
                raise ValueError("not a regular source file: " + path)
            return tar.extractfile(member).read().decode("utf-8")

        sources = {}

        def read(path):
            data = text(path)
            sources[path] = hashlib.sha256(data.encode()).hexdigest()
            return data

        def merge(base, overlay):
            result = copy.deepcopy(base)
            for k, v in overlay.items():
                result[k] = merge(result[k], v) if isinstance(v, dict) and isinstance(result.get(k), dict) else v
            return result

        def model(path, stack=()):
            if path in stack:
                raise ValueError("cyclic model inheritance")
            value = tomllib.loads(read(path))
            if value.get("schema") != 2:
                raise ValueError("unreviewed source schema")
            base = value.get("base_model")
            if base:
                if base.startswith("/") or ".." in base.split("/"):
                    raise ValueError("invalid base reference")
                value = merge(model("models/" + base + ".toml", (*stack, path)), value)
            return value

        provider = tomllib.loads(read("providers/openai/provider.toml"))
        generator = read("packages/core/src/generate-v2.ts")
        # Use the pinned upstream default, not a duplicated per-model route table.
        defaults = generator.split("const DEFAULT_NPM_BASE_URLS:", 1)[1].split("};", 1)[0]
        npm_defaults = dict(re.findall(r'"([^"\n]+)":\s*"([^"\n]+)"', defaults))
        entries = {}
        for path in sorted(m.name.removeprefix(prefix) for m in tar.getmembers()
                           if m.isfile() and m.name.startswith(prefix + "providers/openai/models/") and m.name.endswith(".toml")):
            value = model(path)
            model_id = path.removeprefix("providers/openai/models/").removesuffix(".toml")
            apis = value.get("api")
            if apis is None:
                # Pinned generate-v2.ts::resolveProtocol for this single provider.
                legacy = value.get("provider", {})
                npm = legacy.get("npm", provider["npm"])
                if npm != "@ai-sdk/openai":
                    raise ValueError("new implicit transport requires review")
                apis = {"chat-completions" if legacy.get("shape") == "completions" else "responses": {
                    "base_url": legacy.get("api", provider.get("api", npm_defaults[npm]))}}
            response = apis.get("responses")
            route = None
            if response is not None:
                npm = response.get("sdk", {}).get("aisdk", provider["npm"])
                route = response.get("base_url", provider.get("api", npm_defaults.get(npm, ""))).rstrip("/")
                # Nonstandard paths are recorded as unavailable for Clew's serializer.
                if response.get("path") not in (None, "/responses"):
                    route = None
            modalities = value.get("modalities", {}).get("input")
            if modalities is not None and (not isinstance(modalities, list) or not all(isinstance(v, str) for v in modalities)):
                raise ValueError("invalid upstream modalities")
            entries[model_id] = {"responses_endpoint": route, "input": modalities,
                                 "type": value.get("type", "chat"),
                                 "tools": value.get("capabilities", {}).get("tools", {}).get("supported"),
                                 "text_output": "text" in value.get("modalities", {}).get("output", [])}
        result = {"version": 1, "provider": "openai", "models": entries}
        encoded = (json.dumps(result, ensure_ascii=False, indent=2, sort_keys=True) + "\n").encode()
        license_text = read("LICENSE")
        manifest = {"upstream_commit": COMMIT, "archive_sha256": ARCHIVE_SHA256,
                    "generated_sha256": hashlib.sha256(encoded).hexdigest(), "sources": dict(sorted(sources.items()))}
        return encoded, (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode(), license_text.encode()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    out = Path(__file__).resolve().parent.parent / "third_party/models-dev"
    out.mkdir(parents=True, exist_ok=True)
    for name, data in zip(("openai-image-input.json", "provenance.json", "LICENSE"), generate(args.archive)):
        if args.check:
            if (out / name).read_bytes() != data:
                raise SystemExit(name + " is not the reproducible source projection")
        else:
            (out / name).write_bytes(data)
