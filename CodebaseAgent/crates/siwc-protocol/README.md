# SIWC protocol core

This library promotes the previously verified Rust port of Pi's Responses core.
It has no dependency on CodebaseAgent, account storage, HTTP, UI or `.scratch`.
Source hashes and the pinned upstream revision are in [SOURCE.json](SOURCE.json);
MIT notices are in [LICENSES](LICENSES).

`responses.rs` and `js_json.rs` preserve the frozen port. The only additive change
to `ResponseSession` is `take_events`, allowing the native consumer to release
snapshots as it streams instead of retaining every partial answer.

`native::Session` calls that `ResponseSession` directly and owns strict wire
admission. Its retained raw items serve a different purpose from Pi's normalized
text/tool view: they preserve IDs, phase, namespace, raw arguments and ciphertext
for lossless application history. It accepts empty terminal output only when all
streamed items have actual done events and contiguous indexes. A nonempty terminal
output must agree with streamed identity, prefixes and done items. It never
finishes an incomplete response or manufactures a tool result.

Feed SSE data with `Session::push`; a successful terminal returns the ordered raw
response. `finish` rejects EOF before completion. Errors use fixed diagnostics;
the original reducer's provider messages never leave this native API. Supported
output schemas and domain Call/Output checks remain application policy.

The application currently uses only the response session. Retained Pi request
conversion functions are baseline interfaces, not the production request policy;
the application supplies SIWC-compatible parameters and actual causal history.
Authentication and transport from the laboratory are not promoted here.

Run from the CodebaseAgent directory:

```powershell
cargo test --offline -p siwc-protocol
cargo clippy --offline -p siwc-protocol --all-targets -- -D warnings
```
