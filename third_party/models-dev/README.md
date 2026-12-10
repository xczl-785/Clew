# Bundled models.dev reference

Clew bundles one [models.dev snapshot](../../assets/models-dev-v2-snapshot.json)
for reference model capabilities, including text, tools, reasoning, context and
image input. It is not evidence of a particular account's access, quota or
transport support. The MIT terms are in [LICENSE](LICENSE); the bundled bytes
and image-input source revision are recorded in [provenance.json](provenance.json).

The bundled image-input facts were projected from the digest-verified
[models.dev source revision](https://github.com/anomalyco/models.dev/tree/41ec67059bcf7d8d46b71ea737e03ec8a2645900),
using exact provider/model IDs and the source's schema-2 base-model inheritance.
Only PNG/JPEG capability is projected. Negative declarations stay distinct from
missing declarations. The retired OpenAI-only projection and its generator can
be reviewed in repository history; they are not separate inputs to update.

The application uses an explicit `enabled`/`disabled` profile override before
the exact-scope accepted catalog and the existing models.dev cache. An absent
field can fall back to the bundled snapshot; an explicit negative cannot. A
standalone model built without application evidence reads the same bundled
snapshot for its existing exact OpenAI default. The library reads no config or
catalog over the network to resolve that default. Role encoders still decide
which user and tool image forms can be sent. See the
[wire contract](../../docs/contracts/MODEL_PROTOCOL_CONTRACT.md#用户图片请求).

Maintain a single bundled snapshot. On a reviewed update, check the upstream
revision and license, preserve the provider/model and missing-versus-negative
semantics of the application parser, review the changed fields, record the new
snapshot checksum and image projection source, then run the reference and
image-wire regressions. Do not regenerate a second provider-specific image
table.
