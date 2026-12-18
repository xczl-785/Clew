# Offline MCP proxy TLS fixture

Synthetic test-only CA, server certificate and deliberately public private key.
They authorize no real service. Tests explicitly trust this CA in isolated
clients; production still uses platform trust and never reads these files.
The server certificate covers `*.fixture.invalid` and `127.0.0.1` so the same
local fixture can exercise origin TLS and nested HTTPS-proxy TLS. Valid until
December 2036; renew the three fixture files together before then. The CA
signing key is not retained.
