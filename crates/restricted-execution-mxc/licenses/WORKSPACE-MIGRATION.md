# Workspace lock migration audit (2026-10-29)

The module now resolves against CodebaseAgent/Cargo.lock. Its former standalone lock is a historical input, not the active lock. The current helper and host inventories were regenerated offline; all referenced license texts and SHA-256 values were verified. Historical exact-version license directories were retained.

Host closure: 21 packages including the adapter; no MXC backend crates or tracelogging. Helper closure: 101 packages including the adapter; helper-backend explicitly enabled. These Windows metadata closures include build dependencies and workspace feature unification, not a final binary link map.

The helper dependency versions are not identical to the former standalone build. Existing application versions were reused where compatible. The table covers all old lock versions absent in the shared lock, including non-Windows entries; it is not the current helper closure.

| Package | Former standalone | Shared lock version(s) |
| --- | --- | --- |
| bitflags | 2.13.2 | 1.3.2, 2.13.1 |
| cfg-if | 1.0.5 | 1.0.4 |
| icu_collections | 2.4.0 | 2.3.0 |
| icu_locale_core | 2.4.0 | 2.3.0 |
| icu_normalizer | 2.4.0 | 2.3.0 |
| icu_normalizer_data | 2.4.0 | 2.3.0 |
| icu_properties | 2.4.0 | 2.3.0 |
| icu_properties_data | 2.4.0 | 2.3.0 |
| icu_provider | 2.4.0 | 2.3.1 |
| js-sys | 0.3.106 | 0.3.104 |
| libc | 0.2.191 | 0.2.189 |
| rustix | 1.1.6 | 1.1.4 |
| smallvec | 1.16.4 | 1.16.0 |
| syn | 3.0.9 | 2.0.119, 3.0.4 |
| synstructure | 0.14.0 | 0.13.2 |
| tinystr | 0.8.5 | 0.8.4 |
| unicode-ident | 1.0.27 | 1.0.24 |
| uuid | 1.29.0 | 1.26.0 |
| wasm-bindgen | 0.2.129 | 0.2.127 |
| wasm-bindgen-macro | 0.2.129 | 0.2.127 |
| wasm-bindgen-macro-support | 0.2.129 | 0.2.127 |
| wasm-bindgen-shared | 0.2.129 | 0.2.127 |
| yoke | 0.8.4 | 0.8.3 |
| yoke-derive | 0.8.4 | 0.8.2 |
| zerofrom-derive | 0.1.8 | 0.1.7 |
| zerovec | 0.11.9 | 0.11.8 |
| zerovec-derive | 0.11.7 | 0.11.6 |

Source boundaries remain unchanged: fixed MXC git revision 6cd3d58f05d3447e67109cfb75e042803b843ca4; optional helper backend; default-features=false for the application path dependency. Building all workspace members with helper-backend enabled can unify that feature for the same package in that Cargo invocation; a host-only build must not enable it.

No lock, source, build script, dependency version constraint, historical copyright text, or third-party license text was changed by this audit. New exact-version license copies come only from already cached sources. The inventory lock hash must be regenerated if the shared lock changes again.

## Subsequent inventory refresh

The migration audit above retains its original lock snapshot. After the application added a direct Windows dependency on the already-locked dunce 1.0.5 package, the shared lock hash changed without adding or changing package versions. The current inventories and dependency lists now reference lock SHA-256 `ea762462f6e63c0038a7d6c8c93087a3f7a6bffd10fc9cf593735ef1fd9b10dc`. Offline Windows metadata confirms that both module package/version/source closures remain unchanged: host 21 packages, helper 101 packages. Current inventory hashes must not be confused with the historical migration snapshot above.
