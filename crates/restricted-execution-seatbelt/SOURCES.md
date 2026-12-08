# Source and modification inventory

This crate follows the Windows extraction method: fix a source revision, identify the
necessary behavior and dependencies, extract neutral components, verify module and
application separately, and preserve provenance. Its current delivery/acceptance state
belongs to [Clew STATUS](../../docs/STATUS.md), not this source inventory.

## Fixed source

OpenAI Codex commit `013972416711fafcc05fee618d42d22d1a4e3c7c`.
Upstream is a read-only development reference; no Codex source directory, installation,
workspace, CLI, or runtime is required by the crate. No MXC dependency is introduced.

The following SHA-256 values hash `git show REV:path` bytes, not working-tree files:

| Upstream file | SHA-256 |
| --- | --- |
| `LICENSE` | `d17f227e4df5da1600391338865ce0f3055211760a36688f816941d58232d8dc` |
| `NOTICE` | `9d71575ecfd9a843fc1677b0efb08053c6ba9fd686a0de1a6f5382fd3c220915` |
| `codex-rs/sandboxing/src/seatbelt.rs` | `ebd230e96ce456d95466406137995dc055cc8116ec32879b3ff4e8ddff5c65a3` |
| `codex-rs/sandboxing/src/seatbelt_base_policy.sbpl` | `5103332ddb8885ee5e1926de6c0ef23a61f4e55e31297506ae05fa4e0b24ba74` |
| `codex-rs/sandboxing/src/seatbelt_network_policy.sbpl` | `eb2bf67e7a697d954f05fbd563e5888402fde3a279ecf383832473d44831ad0a` |
| `codex-rs/sandboxing/src/seatbelt_preferences_policy.sbpl` | `bfbbe3f051112c7c24dc3a61e09b54cee7e0ea33a420ff7fa9aa4dace03d52aa` |
| `codex-rs/sandboxing/src/seatbelt_read_only_platform_defaults.sbpl` | `6c5c0ae4361e738053f172b635f4e1ab6287087f3d9b6e5882b0bc06922a7199` |
| `codex-rs/utils/absolute-path/src/system_aliases.rs` | `f059187768473ff49b909f5dea007c5e8bdeb8b3bec6702529f13850a603c6cc` |
| `codex-rs/utils/pty/src/posix_child.rs` | `920ddf7e9bb061dba055d2841c3f39bbe0ba954117b74e387e5a2392cf976bc6` |
| `codex-rs/utils/pty/src/process_group.rs` | `26668450452dd42b4a9a5a61b873e336a2cfe72be33410b9352d72f31e5bcf22` |
| `codex-rs/utils/pty/src/process.rs` | `f6dca08eec90266e43c7bebe9d1e651611d8d074614bae9df707c11c1c64d71c` |
| `codex-rs/sandboxing/src/seatbelt_tests.rs` | `d6b02fb971ea289f04e142c20340c6ca42a5ee7118d5489d2fcb033a5279a05e` |
| `codex-rs/sandboxing/src/seatbelt_scratch.rs` | `25c78cdb8bf248bcdb402c680430a7975a6acf72cf36d24f2badf1b944bf1388` |
| `codex-rs/sandboxing/src/seatbelt_daemon.rs` | `d7ed03c0029330b47449c470ece70675ee4dae128d4d76e958ad186a40395ee3` |

## Delivered mapping and local differences

| Local file | Origin | Adaptation |
| --- | --- | --- |
| `src/policy.rs` | `sandboxing/src/seatbelt.rs` | Preserves access-policy lowerer, literal-vs-subtree write roots, symlinked-writer rejection, logical/resolved exclusions, writable-root and protected-ancestor unlink protection, metadata regex helper, final fcntl and XPC restrictions. Replaces Codex permission/path types with explicit host DTO and std paths. |
| `src/policy.rs` alias function | `utils/absolute-path/src/system_aliases.rs` | Same top-level-only system alias resolution; uses std canonicalize on Mac instead of cross-platform dunce. |
| `src/*.sbpl` | Same-named `sandboxing/src` policy assets | Copied byte-for-byte, including existing source comments. No claim that every optional grant is active. |
| `src/request.rs` | Local explicit request boundary | Absolute program/path inputs, no globs, no inherited environment, no ProfileDefault, no HostLoopback or managed network mode. Invalid/unsupported requests fail before spawn. |
| `src/policy.rs` request assembly | `seatbelt.rs`, scratch policy behavior | Host-owned read/write/deny lists replace Codex policy expansion and metadata discovery. Additional final restrictions stop platform defaults reopening explicit deny/readonly. Native red/green showed wildcard deny alone loses to a more specific baseline grant; final deny therefore names file-write-data, file-read-data and file-read-metadata explicitly. A strictly deeper explicit write may override readonly; deny cannot be reopened. Missing readonly paths remain protected on Mac. |
| `src/policy.rs` path resolution | `seatbelt.rs` normalize function | Resolve the existing ancestor of missing paths as well; upstream's whole-path canonicalization fallback otherwise leaves a missing symbolic alias unresolved. Relative, star/question-mark pattern, and parent traversal inputs are rejected; brackets/braces/quotes/Unicode remain literal path characters. |
| `src/process.rs` | `utils/pty/src/{posix_child,process_group,process}.rs` | Finite Mac posix_spawn/setsid/CLOEXEC/file-actions/RAII/reap and signal-group extraction. Removes PATH lookup, Tokio fallback, PTY, preservation options and Linux setup helper. Local lifecycle correction uses waitid(WNOWAIT) to retain the leader PID/PGID identity until the original group has no other live members; permanently retires the group before waitpid reaps the leader, and never signals that PGID after reap. This differs from upstream NativeChild early-waitpid ordering and prevents later PID/PGID reuse from targeting unrelated processes. Root exit first checks whether the original group has no other live members; an empty leader-only group is retired/reaped without unnecessary signal. Reader completion is observed separately. Signals use killpg only while the leader identity is retained; EPERM remains an error and does not claim termination. |
| `src/execution.rs` | Local execution owner; output capture adapted from existing Clew MXC execution | Owns direct child, original group and reader threads; reports process facts separately from original-group/readers completion. It is not Windows Job or all-descendant cleanup equivalence. |
| `src/protocol.rs` | Existing Clew execution fact vocabulary | No helper transport protocol; fixed system sandbox-exec is the direct child executable. |
| `tests/policy.rs` | Local fixture tests covering upstream policy scenarios | Includes writable-root replacement/ancestor rename, symlink denial, first-time readonly protection, nested read/write precedence and descendant inheritance. Not a wholesale migration of upstream tests. |

## Intentionally omitted branches

- Codex legacy/symbolic permission model, glob compiler, full protocol crate and global configuration.
- `allow_symlinked_codex_home` exception and hard-coded Codex home semantics.
- `codex_uds` privileged daemon socket location. Clew passes its own protected paths;
  explicit denied socket paths also deny outbound Unix socket access.
- Managed proxy/environment-proxy inference, proxy-only loopback, host filters and extra Unix socket lists.
  `Deny` opens no IP or general Unix socket access; `Allow` uses upstream's unproxied full-network branch.
- PTY/stdin interaction, background-service preservation, Linux helper, and Windows utilities.
- Upstream per-member PID signaling fallback: checking getpgid and then signaling a member PID cannot atomically retain that member identity, so PID reuse could target an unrelated process. Only leader-owned killpg is retained; permission errors remain unknown rather than triggering per-PID fallback.

Filesystem deny describes content access; it is not an execution-policy deny. Upstream process-exec remains enabled, so successful execution of an already-cached system executable does not prove that its file content was readable.

Platform scratch follows the same exclusion lowerer and is enabled only by `include_temp`.
Platform compatibility policies are enabled only by `include_platform_defaults` and are followed
by explicit deny/readonly restrictions. These controls are not model parameters.

## Evidence and update discipline

### Explicit Full Access adaptation (2026-11-06)

Locally authored `execution::Execution::start_unrestricted` supplies a host-selected
absolute executable to the same `process::Process` owner used by Seatbelt execution.
`process.rs` now checks an absolute executable rather than requiring sandbox-exec
at that low-level boundary; the restricted `Execution::start` entry still requires
the fixed `/usr/bin/sandbox-exec` and lowers the policy before launch. Both paths
share the original-session/group identity, output readers, cancellation, delayed
leader reap and no-PGID-reuse handling. Unrestricted requests reject leftover
resource restrictions. This is explicit selection, never sandbox-error fallback.
No additional upstream code was copied. Added native tests require macOS;
Windows syntax/format checks are not evidence of Mac process behavior.

Keep source-derived conclusions, deterministic tests, Mac native fixture observations,
Windows regression and user acceptance separate. Native tests use new temporary paths and
controlled commands; no ACL mutation, privileged installation, ordinary execution fallback,
or output-keyword inference is allowed. See README for validation commands.

For updates, compare the fixed upstream blobs and delivered mapping first. Reapply only
recorded local changes; run policy, file/symlink, network and lifecycle fixtures plus Clew
integration before changing the fixed revision. No unrelated Codex update is implied.

## Resolved dependency attribution

The locked Mac consumer graph and retained third-party attribution are in
[licenses/dependency-inventory.json](licenses/dependency-inventory.json), with the separately
scoped Mac host `unicode-normalization` closure in
[licenses/consumer-extra-inventory.json](licenses/consumer-extra-inventory.json).
See [license inventory scope](licenses/README.md) for feature unification, checksums and update rules.
The copied notices cover the actually resolved package graph; this is not a promise that all Clew
application dependencies, every upstream optional branch or binary contents were inventoried.
