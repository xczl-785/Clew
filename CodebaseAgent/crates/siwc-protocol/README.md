# SIWC protocol core

This library owns one native Responses stream state. It retains ordered raw
provider facts and checks identities, deltas, finalized items and successful
completion. It has no dependency on CodebaseAgent, accounts, HTTP, UI or `.scratch`.

The default public API consists of `Session` and `Error`:

```rust
use siwc_protocol::Session;
let mut session = Session::new();
// Feed each SSE data payload with session.push(data).
// A successful terminal returns the ordered raw response, including usage.
// session.finish() rejects EOF before completion.
```

An empty terminal output can only use actual done items with contiguous indexes.
Full terminal output must agree with streamed identities, prefixes and finalized
items. A finalized item cannot be reopened by a late added event. Unsupported
output kinds and incomplete/contradictory streams are rejected. Schema support,
account/model scope, tool execution and durable History remain application policy.
Errors never contain provider message text.

Production does not run the Pi convenience reducer, build partial-answer
snapshots, parse partial tool JSON or calculate costs. Native facts are collected
once; the application derives its answer/tool intents after domain admission.

## Source and experimental baseline

The original Pi-compatible Rust port and frozen comparisons remain in the
independent [port experiment](../../.scratch/siwc-port-lab/RESULTS.md). This
production library has no compatibility feature, request converters, callbacks,
UTF-16 JSON layer or partial-JSON repair, and does not depend on that experiment.

Historical source hashes and the pinned upstream revision are recorded in
[SOURCE.json](SOURCE.json). The Pi MIT notice remains in [LICENSES](LICENSES).

Run from the CodebaseAgent directory:

```powershell
cargo test --offline -p siwc-protocol
cargo clippy --offline -p siwc-protocol --all-targets -- -D warnings
```
