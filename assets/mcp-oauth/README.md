# Clew MCP OAuth client metadata

The [template](client-metadata.template.json) describes a native public client;
it does not publish a client ID or contain credentials. For release:
publish a copy as JSON at a stable public HTTPS document URL, with `client_id`
equal to that exact URL, and build with `CLEW_MCP_CIMD_URL` set to the same URL.
Leave it unset until the document is published. Clew does not register or
fetch this document from a per-plugin URL.

The native listener uses the registered IPv4 loopback path with an ephemeral
port as allowed by [RFC 8252 §7.3](https://www.rfc-editor.org/rfc/rfc8252.html#section-7.3).
Use the template path unchanged. Clew uses this shared path only with issuers
that advertise [RFC 9207 issuer validation](https://www.rfc-editor.org/rfc/rfc9207.html);
older issuers use the existing issuer-specific callback path and DCR when
offered. Explicit issuer-bound client IDs are kept. A default build has no
published CIMD and uses DCR where offered.
