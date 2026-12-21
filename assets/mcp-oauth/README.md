# Clew MCP OAuth client metadata

The [published client identity](https://xczl-785.github.io/Clew/oauth/client-metadata.json)
is a public JSON document. The [Pages workflow](../../.github/workflows/oauth-pages.yml)
publishes only [client-metadata.json](client-metadata.json) from `master` at
`oauth/client-metadata.json` when the document or workflow changes. To republish
the current version, run **Publish OAuth client metadata** from Actions on
`master`. Keep Pages set to GitHub Actions and restrict the `github-pages`
environment to `master`. Never include credentials or local settings.
After any change, verify a direct HTTPS 200 response, JSON content type,
identical bytes and a `client_id` equal to the exact document URL.

[Cargo configuration](../../.cargo/config.toml) sets `CLEW_MCP_CIMD_URL` for
both development and release builds. A distributor can override it at build
time with its own published identity or set it to an empty string to disable CIMD.
Plugin packages cannot change this identity.

The native listener uses the registered IPv4 loopback path with an ephemeral
port as allowed by [RFC 8252 §7.3](https://www.rfc-editor.org/rfc/rfc8252.html#section-7.3).
Keep the published callback path unchanged. Clew uses this shared path only with issuers
that advertise [RFC 9207 issuer validation](https://www.rfc-editor.org/rfc/rfc9207.html);
older issuers use the existing issuer-specific callback path and DCR when
offered. Explicit issuer-bound client IDs are kept.
