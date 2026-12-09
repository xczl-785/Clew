# Offline OpenAI image-capability facts

Source: [anomalyco/models.dev](https://github.com/anomalyco/models.dev/tree/41ec67059bcf7d8d46b71ea737e03ec8a2645900), commit `41ec67059bcf7d8d46b71ea737e03ec8a2645900`, MIT (see `LICENSE`). This is a third-party catalog, not an OpenAI account entitlement or a claim that every configured model is currently available.

`openai-image-input.json` contains **all 74 exact IDs** under `providers/openai/models/`, including negative/unknown/non-chat records. It projects only input formats, Responses endpoint, type, tool support and text output needed to establish the implemented Agent roles. It does not include cost, descriptions, credentials, `openai-chatgpt`, `openai-codex`, or other gateways. `provenance.json` records the archive SHA-256, each input source SHA-256 and the generated JSON SHA-256.

Reproduce with Python 3.11+ (download only during an explicit maintainer update, never at runtime):

```sh
curl -fL https://codeload.github.com/anomalyco/models.dev/tar.gz/41ec67059bcf7d8d46b71ea737e03ec8a2645900 -o /your/task-temp/models-dev-source.tar.gz
python3 scripts/update-image-capabilities.py /your/task-temp/models-dev-source.tar.gz --check
```

Omit `--check` to reproduce the three checked-in generated files. The generator verifies the pinned archive digest before reading, follows schema-2 `base_model` inheritance, and projects the pinned upstream OpenAI protocol/default-base rules. A future update must review source schema/merge/protocol changes, update commit + raw digest deliberately, regenerate the complete slice, inspect positive AND negative changes, and run resolver/wire tests. No model-name editing is an update process.

Independent audit: the fetched `https://models.dev/api/v2/providers/openai.json` (raw SHA-256 `7dfe3662d60032e7a03965b41e20ba8aa9e5b092dcff50b202b1aa6a5b97af25`) had 74 IDs and matched all five projected fields. This cross-check does **not** prove CDN content is bound to the Git commit; reproducibility relies only on the fixed source archive, not that live CDN URL.

The optional `image_input` fields in `assets/models-dev-v2-snapshot.json` are also projected from this same digest-verified archive: existing exact provider/model IDs only, schema-2 `base_model` inheritance merged as above, and `modalities.input` mapped to PNG/JPEG support. Both positive and negative declarations are preserved; missing source entries remain unknown. The standalone OpenAI slice remains a fallback so older lossy caches and IDs absent from the multi-provider snapshot do not remove previously reviewed OpenAI support.

The application resolves explicit profile overrides before exact-scope persisted catalog declarations and multi-provider reference facts. Negative/invalid/null catalog declarations stay negative; an absent field may fall back. The wire role is checked separately: user attachments require PNG and JPEG; MCP tool output requires PNG and its Responses tool-result encoder. Chat and Gemini support user images, not MCP images. Custom endpoints are not restricted to an official host. No capability changes browser authorization, Guest safety or visibility. The canonical behavior is [user image requests](../../docs/contracts/MODEL_PROTOCOL_CONTRACT.md#用户图片请求).
