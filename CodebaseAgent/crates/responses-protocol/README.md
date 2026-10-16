# Responses protocol core

This application-independent library owns one raw Responses stream state. Its
public API is `Session`, `Mode`, `Error` and `validate_complete_response`. It has
no dependency on CodebaseAgent, accounts, HTTP, UI, tool execution or `.scratch`.

A caller selects one fixed mode when creating a session:

| Mode | Completion and stream rules |
| --- | --- |
| `ResponsesOff` | Complete terminal output is authoritative; incrementals may omit item IDs; finalized items use the existing selected-field comparison. Reasoning/signatures and native-only events remain unsupported. |
| `Native` | Output identities are mandatory and consistent; finalized items are compared in full, including ciphertext and phase. An empty terminal output may use actual done items only when all indexes are contiguous and complete. |

```rust
use responses_protocol::{Mode, Session};
let mut session = Session::new(Mode::ResponsesOff);
// Feed each SSE data payload with session.push(data).
// A successful terminal returns raw response JSON, including usage.
// session.finish() rejects EOF before completion.
```

The SDK continues to return a complete, non-streaming body. Call
`validate_complete_response(Mode::ResponsesOff, &body)` directly; no synthetic
SSE event or change in SDK transport is needed.

The core verifies protocol consistency and supported output kinds. It does not
turn raw facts into application answers, execute tools, normalize arguments or
save History. Off answer/tool projection stays in `model::responses`; native
schema, call/answer agreement and durable replay remain in `responses_state`
and `ResponsesReplyState`. Native item lifecycle forbids reopening a done item.
Native `response.metadata` is ancillary and nonterminal: it creates no output
item and does not enter the returned response. An optional `response_id` must
be valid and consistent. ResponsesOff does not accept this native event.
A completed envelope with failure details, EOF, contradiction, duplicate
finalization or unknown event fails the turn;
errors never include provider message text or arbitrary event names.

## Source and experimental baseline

The original Pi-compatible Rust port and frozen comparisons remain in the
independent [port experiment](../../.scratch/siwc-port-lab/RESULTS.md). This
production library has no compatibility feature, request converters, callbacks,
UTF-16 JSON layer, partial-JSON repair, answer snapshots or cost calculations.

Historical source hashes and the pinned upstream revision are recorded in
[SOURCE.json](SOURCE.json). The Pi MIT notice remains in [LICENSES](LICENSES).
The shared core was extracted from the native session and the application's
existing Responses-Off stream checks, preserving their distinct dialect rules.

Run from the CodebaseAgent directory:

```powershell
cargo test --offline -p responses-protocol
cargo clippy --offline -p responses-protocol --all-targets -- -D warnings
```
