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

The Rust resolver additionally requires the actual OpenAI SDK + Responses + normalized official `https://api.openai.com/v1/` route. No same-name proxy is inferred. Current exact-scope persisted catalog `input_modalities` overrides the shipped input-format field: explicit negative/invalid/null stays negative; absent field falls back. Modalities alone cannot establish text/tool/Responses suitability for a completely new ID, so an ID absent from this release remains unknown even if its directory says `image`. New catalog releases require a reviewed application update. User attachments require PNG and JPEG; tool output requires PNG, with separate typed role encoders. No capability changes browser authorization, Guest safety or visibility.
