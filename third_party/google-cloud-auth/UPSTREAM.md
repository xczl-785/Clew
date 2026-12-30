# Official Google Cloud Rust authentication source

This is **Google's published google-cloud-auth 1.19.0**, not an independent credential implementation or another runtime. Clew retains its existing ADC dependency version, transitive lock, discovery precedence, token construction/cache/refresh/retry, quota and credential types. The only SDK additions are the owned HTTP transport seam and official redirect/metadata security backports.

- Registry crate: https://crates.io/crates/google-cloud-auth/1.19.0
- Published archive SHA-256: `76c32ec5fc751fadaad12f9d135ac1e2672d28fa84190319d654c99075699b22`.
- Source: https://github.com/googleapis/google-cloud-rust/tree/e24ad834c5625ad15769f16f47c2f8a148848366/src/auth (same `.cargo_vcs_info.json`).
- Apache-2.0 original LICENSE retained, upstream root LICENSE SHA-256 `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`. There is no upstream root NOTICE at this revision; every modified upstream source file has a prominent change notice. Existing distribution attribution in `licenses/google-cloud-auth/` retains all dependency licenses and registry checksums.
- Official 1.20.0 backports: https://github.com/googleapis/google-cloud-rust/tree/1b8920d5a65557416e80ffb7778dfa94185c6857/src/auth. Published archive SHA-256 `1ef43ddb4282a429a9fc5b7da70f24448325577cc3e4c69a1e629c656178d9ea`. Specifically reuse its shared nonredirecting HTTP-client constructor, direct metadata constructor, and safe 3xx failure handling.
- The local source replaces the registry crate through Cargo's existing patch mechanism. Source/test files from 1.19.0 are preserved, apart from the listed files; package CI files and the standalone upstream Cargo.lock are not used by Clew. The workspace-level Cargo.lock is authoritative and retains all dependency versions. Keep the local package out of the Clew workspace members.

## Local changes

The injected sender is explicitly owned by the originating credential and passed to nested builders and cached providers. It receives a built reqwest Request (full URL, method, headers, body and explicit SDK timeout if any). Clew supplies its existing route-aware host HttpClient with redirects and transport-level retries disabled. No new auth implementation, process environment rewriting, thread-local override, fallback network request, credential store or token refresh scheduler.

Default library behavior without injection still uses Google's reqwest-based auth transport, with upstream 1.20 redirect protection. Error classification remains SDK-owned; an injected transport supplies its existing CredentialsError retry certainty. For GAX consumers, default reqwest I/O classification is unchanged and injected failures preserve their retry certainty as authentication errors.

Modified source files (all other source and original test files are unchanged):

- `src/access_boundary.rs`
- `src/credentials/external_account.rs`
- `src/credentials/external_account_authorized_user.rs`
- `src/credentials/external_account_sources/aws_sourced.rs`
- `src/credentials/external_account_sources/url_sourced.rs`
- `src/credentials/impersonated.rs`
- `src/credentials/internal/sts_exchange.rs`
- `src/credentials/mds.rs`
- `src/credentials/service_account.rs`
- `src/credentials/user_account.rs`
- `src/credentials.rs`
- `src/errors.rs`
- `src/http_client.rs`
- `src/lib.rs`
- `src/mds/client.rs`

## Reachability from Clew's two actual ADC builders

| ADC source / operation | Actual SDK owner | Route |
|---|---|---|
| Captured `authorized_user` and discovered user ADC | `credentials/user_account.rs` | injected sender for every token refresh, including background refresh |
| `external_account_authorized_user` | `credentials/external_account_authorized_user.rs` | injected sender; official rotated refresh-token handling retained |
| `external_account` URL source | `credentials/external_account_sources/url_sourced.rs` | injected sender with the same 10-second request timeout, complete URL/query |
| File/executable source | `file_sourced.rs` / `executable_sourced.rs` | unchanged local file/process, then STS uses injected sender. An explicitly enabled external executable's own network is not SDK-owned and is not intercepted. |
| `external_account` STS exchange | `credentials/internal/sts_exchange.rs` | injected sender, request encoded by official library |
| External-account impersonation and `impersonated_service_account` | `credentials/impersonated.rs` | injected sender for IAM request and recursive source ADC; original GAX retry/deadline policy |
| `service_account` | `credentials/service_account.rs` | official locally signed JWT, no HTTP token endpoint |
| GCE metadata fallback and AWS IMDS | `mds/client.rs`, `external_account_sources/aws_sourced.rs` | direct-only, no system/env proxy, no redirects, per upstream security semantics; AWS GetCallerIdentity is signed and encoded as the STS subject token, not sent as a separate AWS call; Google STS request enters injected sender |
| Experimental access boundary refresh (upstream default off) | `access_boundary.rs` | same credential-owned sender for IAM lookup; metadata part remains direct |
| Standalone signer, ID token/JWK or GDCH API | `signer/`, `credentials/idtoken/`, `credentials/internal/jwk_client.rs`, `credentials/gdch.rs` | not reached by Clew's ADC access-token builders; ID token/GDCH features disabled and GDCH type rejected by standard Builder, as upstream. Those separate APIs are not advertised as host-routed. |

Known special HTTP configuration in this selected ADC chain: URL source 10-second whole-request timeout preserved through RequestOptions; impersonation existing per-attempt GAX timeout and retry unchanged; GCE and AWS metadata direct. The optional GDCH custom CA path exists only in the non-ADC GDCH API, which retains its default SDK client. No standard ADC branch configures an X.509 client identity or custom trust root.

## Upgrade / validation

Verify a future upstream release for an equivalent public transport interface before retaining this vendoring. If available, remove the patch and use that API. Otherwise rebase the listed changes to the released source, check every ADC HTTP send and re-run the isolated SDK and Clew default consumer tests. `tests/vertex_adc_sdk_transport.rs` at the Clew root exercises the actual ADC builder and mocked SDK sender without real credentials; the Clew model tests verify the real host HTTP/proxy paths. These tests are not cloud-provider live validation.
