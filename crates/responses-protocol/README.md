# Responses protocol core

This application-independent library owns one raw Responses stream state. Its
public API includes `Session`, `Mode`, `Error`, `ContentPreview`, `ProcessPreview`
and `validate_complete_response`. It has
no dependency on Clew, accounts, HTTP, UI, tool execution or `.scratch`.

A caller selects one fixed mode when creating a session:

| Mode | Completion and stream rules |
| --- | --- |
| `ResponsesOff` | Complete terminal output is authoritative; incrementals may omit item IDs; core identity and tool consistency are validated. Reasoning/signatures remain unsupported. |
| `Native` | Output identities are mandatory and consistent; reasoning ciphertext comes from `output_item.done` when present; core identity is consistent, without deep equality of all presentation fields; phase reconciliation preserves known source facts. Ciphertext must be absent, null, or a string. An empty terminal output may use actual done items only when all indexes are contiguous and complete. |

```rust
use responses_protocol::{Mode, Session};
let mut session = Session::new(Mode::ResponsesOff);
// Feed each SSE data payload with session.push(data).
// A successful terminal returns raw response JSON, including usage.
// Explicit incomplete terminal errors retain observed usage via terminal_usage().
// session.finish() rejects EOF before a valid completion.
```

Production Custom Responses and fixed OpenAI adapters select `Native` when the
request carries a native reasoning scope, and `ResponsesOff` otherwise; SIWC uses
`Native`. Preview values project the
session's parsed state and do not authorize tool execution or durable delivery.
For a complete response body already obtained by a caller, use
`validate_complete_response(Mode::ResponsesOff, &body)` directly without
constructing synthetic SSE events. Application transport and acceptance owners
are described in the [model protocol architecture](../../docs/architecture/model-protocols.md).

The core verifies protocol consistency and supported output kinds. It does not
turn raw facts into application answers, execute tools, normalize arguments or
save History. Off answer/tool projection stays in `model::responses`; native
schema, call/answer agreement and durable replay remain in `responses_state`
and `ResponsesReplyState`. Native item lifecycle forbids reopening a done item.
`response.metadata` is ancillary and nonterminal: it creates no output
item and does not enter the returned response. An optional `response_id` must
be valid and consistent. Completed terminal body and presentation fields are authoritative. Independently closed argument values for the same call must agree as parsed JSON (not serialized whitespace or object key order). Unknown non-tool extensions are ignored without
authorizing tools. Explicit incomplete responses are classified separately
from errors for invalid JSON, missing terminal events, conflicting identities,
malformed tool arguments, or duplicate finalization. Observed terminal usage
is available independently of answer admission. Errors never include provider
message text or arbitrary event names.

## Source and experimental baseline

The original Pi-compatible Rust port and frozen comparisons remain in the
independent local experiment at `.scratch/siwc-port-lab/RESULTS.md` when available.
That scratch directory is not a portable repository dependency; the retained
[behavior baseline](../../docs/archive/model-access/siwc-port-behavior.md) records
its scope and provenance. This
production library has no compatibility feature, request converters, callbacks,
UTF-16 JSON layer, partial-JSON repair, answer snapshots or cost calculations.

Historical source hashes and the pinned upstream revision are recorded in
[SOURCE.json](SOURCE.json). The Pi MIT notice remains in [LICENSES/pi.txt](LICENSES/pi.txt).
The shared core was extracted from the native session and the application's
existing Responses-Off stream checks, preserving their distinct dialect rules.

Run from the Clew directory:

```powershell
cargo test --offline -p responses-protocol
cargo clippy --offline -p responses-protocol --all-targets -- -D warnings
```
