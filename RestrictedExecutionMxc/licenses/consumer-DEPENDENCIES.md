# CodebaseAgent host adapter dependency closure

Host-only Windows resolution; helper-backend is disabled. This is the closure rooted at the adapter, not the whole application or a binary link map. The independently built helper retains its separate [inventory](DEPENDENCIES.md).

Consumer Cargo.lock SHA-256: `35ad9c38bbbca5fe201859249633d2d7c60e86154a4a1f10dec32562f147fac7`.
Windows-filtered metadata SHA-256: `e870e3e4e11a0c2154fd4481db7040300edabea848d72caddaf90f97a9e88db3`.

21 packages including adapter (20 dependencies); no MXC SDK or TraceLogging nodes. 7 package/version pairs differ from the helper inventory. Features and dependency edges are in consumer-inventory.json.

All listed notice hashes were rechecked. Previously preserved extra consumer license texts remain as historical originals; their presence does not imply current dependency use.

| Package | Version | Declared license | Preserved notices |
| --- | --- | --- | --- |
| allocator-api2 | 0.2.21 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/allocator-api2-0.2.21/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/allocator-api2-0.2.21/LICENSE-MIT) |
| equivalent | 1.0.2 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/equivalent-1.0.2/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/equivalent-1.0.2/LICENSE-MIT) |
| foldhash | 0.2.0 | Zlib | [LICENSE](consumer-dependencies/foldhash-0.2.0/LICENSE) |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/hashbrown-0.17.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/hashbrown-0.17.1/LICENSE-MIT) |
| indexmap | 2.14.1 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/indexmap-2.14.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/indexmap-2.14.1/LICENSE-MIT) |
| itoa | 1.0.18 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/itoa-1.0.18/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/itoa-1.0.18/LICENSE-MIT) |
| memchr | 2.8.3 | Unlicense OR MIT | [COPYING](consumer-dependencies/memchr-2.8.3/COPYING), [LICENSE-MIT](consumer-dependencies/memchr-2.8.3/LICENSE-MIT) |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/proc-macro2-1.0.107/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/proc-macro2-1.0.107/LICENSE-MIT) |
| quote | 1.0.47 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/quote-1.0.47/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/quote-1.0.47/LICENSE-MIT) |
| restricted-execution-mxc | 0.1.0 | Apache-2.0 | [LICENSE](consumer-dependencies/restricted-execution-mxc-0.1.0/LICENSE), [NOTICE](consumer-dependencies/restricted-execution-mxc-0.1.0/NOTICE) |
| serde | 1.0.229 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde-1.0.229/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde-1.0.229/LICENSE-MIT) |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_core-1.0.229/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_core-1.0.229/LICENSE-MIT) |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_derive-1.0.229/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_derive-1.0.229/LICENSE-MIT) |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_json-1.0.154/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_json-1.0.154/LICENSE-MIT) |
| syn | 3.0.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/syn-3.0.4/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/syn-3.0.4/LICENSE-MIT) |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/thiserror-2.0.21/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/thiserror-2.0.21/LICENSE-MIT) |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/thiserror-impl-2.0.21/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/thiserror-impl-2.0.21/LICENSE-MIT) |
| unicode-ident | 1.0.24 | (MIT OR Apache-2.0) AND Unicode-3.0 | [LICENSE-APACHE](consumer-dependencies/unicode-ident-1.0.24/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/unicode-ident-1.0.24/LICENSE-MIT), [LICENSE-UNICODE](consumer-dependencies/unicode-ident-1.0.24/LICENSE-UNICODE) |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-link-0.2.1/license-apache-2.0), [license-mit](consumer-dependencies/windows-link-0.2.1/license-mit) |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-sys-0.61.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-sys-0.61.2/license-mit) |
| zmij | 1.0.23 | MIT | [LICENSE-MIT](consumer-dependencies/zmij-1.0.23/LICENSE-MIT) |
