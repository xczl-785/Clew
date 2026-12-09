# RestrictedExecutionSeatbelt

Clew's independent macOS Seatbelt backend, extracted from fixed Codex commit
`013972416711fafcc05fee618d42d22d1a4e3c7c`. It depends on neither Codex nor MXC at build
or runtime. Source and necessary changes are recorded in [SOURCES](SOURCES.md).

## Responsibility

The caller owns authorization and passes immutable explicit argv/cwd/environment and filesystem/network
policy. `policy::prepare` lowers the request into `/usr/bin/sandbox-exec -p ... -D... -- argv`.
The execution module owns a direct child and original process group, output and cleanup observation.
No ordinary execution fallback, privilege escalation, automatic retry or inherited environment exists.

Absolute literal read/write/deny paths are supported. A deeper write may override readonly; deny
cannot be reopened. Brackets, braces, quotes and Unicode are literal path characters, not glob syntax. Existing system aliases are handled separately from mutable symlinks; symlinked
writable roots are rejected. Mac readonly rules protect missing paths too, unlike the separately
accepted Windows first-create boundary. Policy aliases are a startup snapshot, not continuous tracking.

Network modes are `Deny` and `Allow`; `HostLoopback`, ProfileDefault, managed proxy, globs, PTY,
interactive input and cross-application background persistence are rejected or outside this API.
`include_platform_defaults` controls system compatibility policy; `include_temp` independently enables
scratch writes lowered through explicit restrictions. Host applications must protect their own paths.

Group signals use killpg only while retaining the leader identity; upstream per-member PID fallback is omitted because getpgid followed by kill cannot atomically bind member identity. EPERM remains an error with unconfirmed cleanup. A leader-only exited group is retired and reaped without redundant signaling.

Stopping an original Unix process group is not a Windows kill-on-close Job. A process that leaves
the group can retain the inherited Seatbelt restrictions yet outlive the command owner. Group/reader
completion must not be described as proof that every descendant process has exited. See the delivery
contract and acceptance record for the exact application-visible cleanup meaning.

## Build and validation

Run from the Clew workspace:

```sh
cargo check --locked -p restricted-execution-seatbelt
cargo test --locked -p restricted-execution-seatbelt
```

Pure request/policy tests do not establish OS enforcement. Mac-native fixture tests run only on macOS,
using new temporary directories and controlled processes. A failing sandbox launch is a failed test,
not an ignored success or permission to retry without sandboxing. Application installation remains
owned by `scripts/package-tui.sh` (staging/packaging) and `scripts/install.sh`
(explicit installation); `.sbpl` assets are embedded at compile time.

Current progress and remaining decisions belong to [Clew STATUS](../../docs/STATUS.md).
The extraction and platform-validation record is retained in
[macOS sandbox delivery](../../docs/archive/2026-11-03-macos-sandbox-extraction.md);
application-visible behavior belongs to the
[permission execution contract](../../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md).
