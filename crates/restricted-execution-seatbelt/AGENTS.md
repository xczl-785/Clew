# RestrictedExecutionSeatbelt maintenance

Follow [Clew AGENTS](../../AGENTS.md) and [workspace workflow](../../../WORKFLOW.md).
Current scope and delivery evidence belong to [Clew STATUS](../../docs/STATUS.md).

- Fixed Codex origin and local differences belong to [SOURCES](SOURCES.md); never depend on a local Codex checkout or installation.
- Host owns authorization. No automatic privilege expansion, ordinary execution fallback, retries or environment inheritance.
- Preserve explicit read/readonly/deny restrictions against platform defaults and temporary access. Unsupported requests reject before spawn.
- Distinguish launch, direct-child exit, original-group completion, output drain and all-descendant claims. Do not claim Windows Job equivalence.
- Native tests use bounded controlled processes and new temporary directories; no user data, ACL mutation or system-facility installation.
- Changes to imported algorithms/assets update source/modification inventory and applicable license/notice attribution.
