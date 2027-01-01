# Source and adaptations

Core copied from OpenAI Codex (Apache-2.0), commit
`89461ea6833832b0551ce24ee32205824d5c108d`, `codex-rs/execpolicy/src`:
`decision.rs`, `error.rs`, `executable_name.rs`, `parser.rs`, `policy.rs`, `rule.rs`.
Source: https://github.com/openai/codex/tree/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/execpolicy
LICENSE and NOTICE retained. The reference checkout is not a build/runtime dependency.

Clew includes only the pure parser/matcher; upstream CLI, migration and append IO are
not included. Cargo metadata and public exports adapted. `execpolicy-absolute-path`
contains upstream `utils/absolute-path/src` from the same commit, with only unused
JSON-schema/TypeScript derives removed to avoid unrelated code-generation dependencies.
Starlark semantics, match/not_match validation, host_executable resolution and
strict decision aggregation remain upstream code. Clew owns file isolation, atomic
writes, current-session integration and UI.

Clew adds `Policy::filter_prefix_rules` to apply user disable/revoke state without rewriting authored Starlark. Network-rule evaluation is not wired into command authorization.

Clew normalizes only executable identity (ASCII case and one Windows executable suffix) for rule indexing and prefix matching on Windows, including parser examples. Arguments remain exact. The same helper is exported for host shell/wrapper analysis; source rule spelling is retained.
