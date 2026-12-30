# Source and modification inventory

This is the delivery source inventory, distinct from the zero-stage candidate analysis in [source-dependencies.md](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/crates/restricted-execution-mxc/docs/source-dependencies.md). A candidate entry there is not evidence that a file was copied.

## Fixed sources

| Source | Revision | Use |
| --- | --- | --- |
| [OpenAI Codex](https://github.com/openai/codex/tree/59cd242d5ea7464c8450b9f50a802ffdba0a7407) | `59cd242d5ea7464c8450b9f50a802ffdba0a7407` | Read-only reference and selected adapter extraction |
| [Microsoft MXC](https://github.com/microsoft/mxc/tree/6cd3d58f05d3447e67109cfb75e042803b843ca4) | `6cd3d58f05d3447e67109cfb75e042803b843ca4` | Fixed Cargo Git dependencies; not SDK v1.0.1 |

Local reference paths are development evidence only and must not enter build or runtime dependencies. At initial inspection, the Codex HEAD matched the fixed revision and the inspected execution-chain files had no Git diff. The source commit, rather than future local HEAD, remains authoritative.

## Exact preserved originals

SHA-256 below hashes original bytes, not rendered Markdown. Codex files were read directly with `git show REV:path`, avoiding checkout line-ending conversion. MXC text was downloaded from its fixed raw URL.

| Delivered file | Original path | SHA-256 | Changes |
| --- | --- | --- | --- |
| `LICENSE` | Codex `LICENSE` | `d17f227e4df5da1600391338865ce0f3055211760a36688f816941d58232d8dc` | None; contains full Apache-2.0 text and upstream copyright appendix |
| `licenses/Codex-NOTICE.original` | Codex `NOTICE` | `9d71575ecfd9a843fc1677b0efb08053c6ba9fd686a0de1a6f5382fd3c220915` | None |
| `licenses/MXC-MIT.txt` | MXC `LICENSE.md` | `d9a1b1e30d633d5732ea18e3cba9538d293ebc53e1a9e4e96ab739e0c5c4f1cb` | None |
| `licenses/MXC-PSEC-provenance.toml` | MXC `external/windows-sdk/ProcessSecurityEnvironment.provenance.toml` | `a3cd5b7011584019f01c465db8673e10d941ed15c57acb02f5fbda49564367a0` | None; source traceability, not an additional license |

The project-level NOTICE is newly assembled attribution, not represented as the unmodified upstream NOTICE.

After the complete MXC checkout became available, its Git HEAD was verified and the downloaded MIT text was byte-compared with `git show REV:LICENSE.md`: exact match. Its committed generated crates are consumed without regeneration. The PSEC schema Git-blob SHA-256 is `7d14b01850a735329da00cde4d4d2e32e463f49026a39708be9059fd64e764d3`, matching upstream provenance; BaseContainerSpecification.fbs is `e1e9ae9217638ee9f702ec1742c560952e3aad30afd41cd12f5f6737c3290059`. The schemas themselves have not been copied into this project's tracked source. The upstream provenance records a validated Windows build, not a public Windows OS source revision; it is not evidence of this machine's runtime compatibility.

## Implementation inventory

This inventory describes the delivered explicit-policy Windows slice. It does not claim that the complete `mxc-sandbox` execution chain, its policy tests, permission algorithms, glob resolver, or process utilities have been migrated.

| Local file | Upstream material | Local changes |
| --- | --- | --- |
| `src/backend.rs` | Codex `codex-rs/mxc-sandbox/src/native.rs:14–17` at the fixed Codex revision | Retains ETW advapi32 import linkage only under helper-backend; metadata functions are new local code |
| `src/request.rs` | Local neutral request/validation boundary informed by the selected Codex policy subset | Independent serializable DTOs; explicit path lists only; rejects unsupported roots/traversal/device paths, duplicate lexical declarations, empty explicit environment and non-ASCII keys; no SDK types or native conversion exposed by host builds |
| `src/helper_backend.rs` | Codex `codex-rs/mxc-sandbox/src/policy.rs` and `src/transport.rs` at the fixed revision; moved from the prior request implementation | Enabled only by helper-backend; preserves the fixed renderer, native policy mapping, host startup-variable ownership, strict fallback, native UI settings and object-conflict normalization; no policy expansion |
| `src/bin/mxc-helper.rs` | Execution sequence informed by Codex `codex-rs/mxc-sandbox/src/native.rs`, `src/windows.rs`, and `src/lib.rs` at the fixed revision | New standalone entry and bounded stdin JSON; private structured control handle, made non-inheritable before workload creation; PSEC/deny gates and fixed native runner; raw spawn failure remains execution-unconfirmed, not an invented not-started fact; no Codex CLI or launcher environment-chunk dependency |
| `src/job.rs` | New local Win32 implementation, behavior compared with Codex `codex-rs/utils/pty/src/win/job.rs` | Anonymous non-inheritable kill-on-close Job; no breakaway or descendant preservation; explicit active-process accounting and bounded reclamation observation |
| `src/launcher.rs` | Local helper glue using the extracted attribute component below | Atomic JOB_LIST assignment at creation plus HANDLE_LIST; suspended start; fail-closed creation/resume; no uncontained retry and no runtime dependency on Codex |
| `src/proc_thread_attr.rs` | Extracted Codex `codex-rs/windows-sandbox-rs/src/proc_thread_attr.rs` at the fixed revision | Removes unused pseudoconsole and desktop-policy imports/constants/field/initialization/methods; adds provenance header; retained method bodies unchanged. Owns attribute backing storage and its release |
| `src/proc_thread_attr_tests.rs` | New local regression tests | Attribute update capacity failure/drop and wrong-object-type Job creation rejection; kept separate from the extracted source |
| `src/execution.rs` | New local execution owner | Owns request encoding and preparation rejection; StartError separates no-helper-created from unconfirmed post-creation errors; owns Job/helper/readers, bounds retained output while draining, observes structured facts independently of reclamation, and retains ownership when observation times out. Adds locally implemented bounded incremental take_output with absolute byte offsets/gaps while preserving legacy head snapshots; no new upstream source copied |
| `src/protocol.rs` | New local private control protocol | Fixed frames, order validation, unknown/incomplete results; business stdout/stderr and helper exit code cannot establish a business result |
| `src/bin/mxc-capabilities.rs` | New local diagnostic entry using the same fixed PSEC APIs referenced by Codex `mxc-sandbox/src/lib.rs` and `src/native.rs` | Explicit capability-only operation; can create/close an empty security environment; starts no workload and is not evidence of full policy enforcement |
| `src/bin/mxc-fixture.rs`, `tests/execution.rs` | New local bounded fixture and integration tests | Controlled echo/write/exit/output/descendant and mock-helper roles; distinguish ordinary Job-wrapper observations from real native execution; test results belong in validation records, not this source inventory |
| `src/lib.rs` | New local composition | Exports independent module APIs and Windows-specific execution components |
| `src/bin/mxc-parent-fixture.rs`, `tests/parent_death.rs` | New local controlled lifecycle fixtures | Exact process-handle observations after mock/native host hard exit; no added production capability |
| `tests/deployment.rs`, `scripts/verify-deployment.ps1` | New local deployment verification | Explicit test-only staged helper path, complete payload hash check and real workload smoke |
| Clew `src/restricted_execution.rs`, `src/tools/execution.rs` managed extension | New application-owned integration | Host-approved immutable request, one result independent of resource ownership, quarantine on unconfirmed startup/panic; application authorization and public tool behavior belong to the Clew permission execution contract |

The helper and lifecycle code are intentionally adapted/new behavior, not a claim to have transplanted the complete Codex execution stack. In particular, the selected implementation does not copy Codex's generic process fallback, preserve-descendants behavior, or entire `utils/pty` crate. No Ratatui/WezTerm utility implementation is listed as copied source in this checkpoint.

The following fixed Codex source hashes are over `git show` blob bytes (LF), so they may differ from earlier checkout-byte hashes:

| Source path | SHA-256 |
| --- | --- |
| `codex-rs/mxc-sandbox/src/native.rs` | `ec97c3bea1a360cc1e05e319a9408cc17fbab6a078a20987a85f8f4031d04e33` |
| `codex-rs/mxc-sandbox/src/policy.rs` | `e684d1e2eb076f814414ce5151158f3db141df674741d098012e4f1121b72010` |
| `codex-rs/mxc-sandbox/src/transport.rs` | `d062884a92b9778caa20529730f3bd9a192b7346851ba28bd4be3af79b91eb20` |
| `codex-rs/mxc-sandbox/src/lib.rs` | `c8f87cb81ce930b2101ec0535bdb8198a3e0ae21b807f92b4266d54260351f4a` |
| `codex-rs/mxc-sandbox/src/windows.rs` | `6fa89bf1639fd36e00dc32108092e528130e36117118e3c80ae192f247cbd93f` |
| `codex-rs/utils/pty/src/win/job.rs` | `df54d9d966509871403c5237412a3c7ff17cbdb9766b9690438f27c3b683bdcf` |
| `codex-rs/windows-sandbox-rs/src/proc_thread_attr.rs` | `183264387d511e1bcd1f0f72cfdf2fc25b33a7326b867ab44a2b7b925ccfbfac` |

### Attribute component update procedure

Read the original blob at the fixed revision and verify the hash above before comparing a new upstream revision. Compare the retained constructor, pointer accessor, handle/job setters, update and Drop bodies; reapply only the listed PTY/desktop removal and provenance header. Retain upstream buffer representation and backing-vector ownership rather than mixing in an untracked local implementation. Record any future behavioral patch explicitly. Run local failure tests plus helper launch, cancellation/output, parent-death and deployment regressions before changing the baseline. The existing Apache LICENSE and preserved Codex NOTICE cover this extraction; no dependency or feature change was made.

The 2026-10-29 review retained the local Job wrapper and fixed control framing: extracting a few equivalent Win32 calls would require adapting upstream ownership/preservation dependencies, while JSON framing would need EOF/limit/error patches and wire/deployment migration without replacing Observer. Their local ownership remains explicit. See [fidelity review](https://github.com/xczl-785/Clew/blob/228b146a382f9a68cb3b2ac57eeac2266e95a046/crates/restricted-execution-mxc/docs/extraction-fidelity-review.md) for scope and revisit conditions.

## Scope of behavioral comparison

P0 update (2026-10-29): `src/volume_snapshot.rs` is a limited Apache-2.0 adaptation of the fixed Codex `policy.rs` and `windows.rs` above. It adds opt-in read-only volume discovery and immediate-child expansion, pre/post object normalization, explicit-vs-generated failure handling, and prevents generated reads from downgrading explicit writes. Unlike upstream's generic profile, the caller supplies all writable/read-only/deny exceptions. Explicit root enumeration failures are fatal; only generated unavailable roots may be omitted. `request.rs` now accepts explicit read-only roots and optional `ReadOnlyVolumeSnapshot`; old JSON remains accepted and old helpers reject the new field. The comparison paragraphs below retain the pre-P0 scope. Current behavior and the measured correction to upstream's dynamic-root comment are recorded in [readonly-volume-snapshot.md](../../../docs/guides/mxc/readonly-volume-snapshot.md). No dependencies, backend pin, license texts, or host feature closure changed.

Before P0, the implemented request slice accepted explicit absolute non-root filesystem paths. It preserves the native request's strict fallback bit, fixed argv renderer, object-conflict normalization, startup-variable ownership, registry-read capability and desktop compatibility settings. The module's tests may establish these mappings and observed fixture enforcement, but do not establish equivalence to all Codex PermissionProfile behavior.

Pre-P0 omissions (volume-root snapshot expansion was subsequently implemented by P0 above): symbolic paths (`:root`, temporary/project roots), deny globs and their walker/scan limits, volume-root snapshot expansion, protected-metadata discovery/carveouts, implicit platform-read grants, the managed proxy product, PTY and background-service preservation. Such features require additional typed inputs and tests; callers must not assume explicit lists synthesize them. Duplicate lexical declarations, dot components, device paths and non-ASCII environment keys are rejected more conservatively than upstream.

P4 fixture evidence for explicit paths must distinguish readonly read-success/write-denial, deny read/write failures, out-of-grant access, child-process inheritance, nested overrides and partial side effects. Basic write tests alone do not validate junctions/hardlinks, alternate path spellings, UNC shares, newly created path aliasing or protected metadata. Loopback observations do not prove non-loopback egress/ingress, DNS blocking or proxy-port isolation. These are coverage boundaries, not claims that those behaviors have failed.

Upstream-derived files carry prominent comments identifying the source path, revision, and local changes. The table above lists actual derived files and their changes. Newly written lifecycle or protocol code is distinguished from mechanically migrated code; additional behavior is not called byte-for-byte or behaviorally identical to upstream.

The original standalone helper checkpoint contained 94 dependencies (95 packages including the adapter). Workspace migration changed that resolved closure; see [the lock migration audit](../licenses/WORKSPACE-MIGRATION.md). The retained [helper inventory](../licenses/dependency-inventory.json) records 101 packages including the adapter against its explicitly recorded shared-lock hash, not a standalone module lock or the full Codex workspace lock. Build artifacts and cached dependency trees are not automatically source vendoring or a redistributable package.

## Consumer-resolved dependency source checkpoint

Clew resolves the host-only adapter with `default-features = false`. The retained Windows-filtered host checkpoint records 21 nodes including the adapter (20 dependencies), with no MXC SDK or TraceLogging nodes. The helper explicitly enables `helper-backend`; its retained workspace inventory records 101 packages including the adapter. These are resolved build snapshots, not binary link maps or measurements of build time. Optional packages in a lockfile alone do not establish active compilation.

[consumer-inventory.json](../licenses/consumer-inventory.json) and [consumer-DEPENDENCIES.md](../licenses/consumer-DEPENDENCIES.md) record the checkpoint shared-lock/metadata hashes, actual features/edges and preserved notice hashes. All retained notice files were rechecked; previously preserved extra originals remain as historical material, not active dependency claims. The former 101-node consumer inventory is available in Git history. No new third-party dependency was introduced.

## Inventory freshness

### Explicit Full Access adaptation (2026-11-06)

Locally authored `execution::Execution::start_unrestricted` and
`launcher::spawn_unrestricted` add an explicitly selected, helper-free launch.
They reuse the existing atomic Job attribute assignment, private kill-on-close
Job, output capture, root-result observation and descendant cleanup owner.
The normal `start(helper, request, limit)` path still uses MXC without an ordinary
execution fallback. The unrestricted entry rejects leftover filesystem/network
restrictions and non-explicit environments instead of silently discarding them.
No additional upstream code or third-party dependency was copied. Native fixture
coverage includes argv quoting/Unicode, environment filtering, isolated writing,
timeouts, same-Job descendant cancellation and Clew long-command continuation.

The retained Windows host/helper inventories are snapshots of shared lock SHA-256
`ea762462f6e63c0038a7d6c8c93087a3f7a6bffd10fc9cf593735ef1fd9b10dc`.
The current shared lock differs. This documentation review did not regenerate Cargo metadata
or accept a new dependency closure. Before distributing a new host/helper bundle, re-resolve
the two feature scopes separately and refresh inventories and preserved notices as required by
[the migration audit](../licenses/WORKSPACE-MIGRATION.md). A lock-hash difference alone does not
prove either that the module closure changed or that it stayed unchanged.
