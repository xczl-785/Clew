# CodebaseAgent MXC dependency closure

This separate inventory preserves the consumer-resolved Windows closure. It does not replace the standalone helper inventory in [DEPENDENCIES.md](DEPENDENCIES.md). Includes the local adapter and its runtime/build dependency nodes, not the whole application and not a binary link map.

Consumer Cargo.lock SHA-256: `0bbbc070c8bdf07dfa0ff68cebbc225f942672e9ab5e24dbd6ba0d460bc1e541`.
Windows-filtered metadata SHA-256: `a2e386e6127bd26ce6498bffe5bc64b8b83dba77d79447d1a992c4509f2eb5ae`.

101 packages including the adapter (100 dependencies); 26 dependency package/version pairs differ from the standalone inventory. Original bytes were copied from each consumer-selected local crate; MXC text matched the preserved fixed MIT source. The three packages without packaged license files reuse the prior official text only after matching their local crate VCS commit. No new network retrieval or license interpretation was performed.

Missing notice packages: none. Declared compound license expressions are retained unchanged. Additional consumer features bring in declarations including Zlib; the standalone list must not be substituted.

## Version differences

| Package | Consumer version | Standalone versions |
| --- | --- | --- |
| allocator-api2 | 0.2.21 | not in standalone closure |
| bitflags | 2.13.1 | 2.13.2 |
| cfg-if | 1.0.4 | 1.0.5 |
| equivalent | 1.0.2 | not in standalone closure |
| foldhash | 0.2.0 | not in standalone closure |
| hashbrown | 0.17.1 | not in standalone closure |
| icu_collections | 2.3.0 | 2.4.0 |
| icu_locale_core | 2.3.0 | 2.4.0 |
| icu_normalizer | 2.3.0 | 2.4.0 |
| icu_normalizer_data | 2.3.0 | 2.4.0 |
| icu_properties | 2.3.0 | 2.4.0 |
| icu_properties_data | 2.3.0 | 2.4.0 |
| icu_provider | 2.3.1 | 2.4.0 |
| indexmap | 2.14.1 | not in standalone closure |
| rand_core | 0.10.1 | not in standalone closure |
| smallvec | 1.16.0 | 1.16.4 |
| syn | 3.0.4 | 2.0.119, 3.0.9 |
| synstructure | 0.13.2 | 0.14.0 |
| tinystr | 0.8.4 | 0.8.5 |
| unicode-ident | 1.0.24 | 1.0.27 |
| uuid | 1.26.0 | 1.29.0 |
| yoke | 0.8.3 | 0.8.4 |
| yoke-derive | 0.8.2 | 0.8.4 |
| zerofrom-derive | 0.1.7 | 0.1.8 |
| zerovec | 0.11.8 | 0.11.9 |
| zerovec-derive | 0.11.6 | 0.11.7 |

## Preserved texts

| Package | Version | Declared license | Original texts |
| --- | --- | --- | --- |
| allocator-api2 | 0.2.21 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/allocator-api2-0.2.21/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/allocator-api2-0.2.21/LICENSE-MIT) |
| appcontainer_common | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/appcontainer_common-0.8.0/LICENSE.md) |
| base64 | 0.22.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/base64-0.22.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/base64-0.22.1/LICENSE-MIT) |
| bitflags | 2.13.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/bitflags-2.13.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/bitflags-2.13.1/LICENSE-MIT) |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/block-buffer-0.10.4/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/block-buffer-0.10.4/LICENSE-MIT) |
| cfg-if | 1.0.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/cfg-if-1.0.4/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/cfg-if-1.0.4/LICENSE-MIT) |
| cidr | 0.3.2 | MIT | [LICENSE](consumer-dependencies/cidr-0.3.2/LICENSE) |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/cpufeatures-0.2.17/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/cpufeatures-0.2.17/LICENSE-MIT) |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/crypto-common-0.1.7/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/crypto-common-0.1.7/LICENSE-MIT) |
| digest | 0.10.7 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/digest-0.10.7/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/digest-0.10.7/LICENSE-MIT) |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/displaydoc-0.2.7/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/displaydoc-0.2.7/LICENSE-MIT) |
| equivalent | 1.0.2 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/equivalent-1.0.2/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/equivalent-1.0.2/LICENSE-MIT) |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/fastrand-2.5.0/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/fastrand-2.5.0/LICENSE-MIT) |
| flatbuffers | 25.12.19 | Apache-2.0 | [LICENSE](consumer-dependencies/flatbuffers-25.12.19/LICENSE) |
| foldhash | 0.2.0 | Zlib | [LICENSE](consumer-dependencies/foldhash-0.2.0/LICENSE) |
| form_urlencoded | 1.2.2 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/form_urlencoded-1.2.2/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/form_urlencoded-1.2.2/LICENSE-MIT) |
| generic-array | 0.14.7 | MIT | [LICENSE](consumer-dependencies/generic-array-0.14.7/LICENSE) |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/getrandom-0.2.17/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/getrandom-0.2.17/LICENSE-MIT) |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/getrandom-0.4.3/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/getrandom-0.4.3/LICENSE-MIT) |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/hashbrown-0.17.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/hashbrown-0.17.1/LICENSE-MIT) |
| icu_collections | 2.3.0 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_collections-2.3.0/LICENSE) |
| icu_locale_core | 2.3.0 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_locale_core-2.3.0/LICENSE) |
| icu_normalizer | 2.3.0 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_normalizer-2.3.0/LICENSE) |
| icu_normalizer_data | 2.3.0 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_normalizer_data-2.3.0/LICENSE) |
| icu_properties | 2.3.0 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_properties-2.3.0/LICENSE) |
| icu_properties_data | 2.3.0 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_properties_data-2.3.0/LICENSE) |
| icu_provider | 2.3.1 | Unicode-3.0 | [LICENSE](consumer-dependencies/icu_provider-2.3.1/LICENSE) |
| idna | 1.1.0 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/idna-1.1.0/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/idna-1.1.0/LICENSE-MIT) |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/idna_adapter-1.2.2/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/idna_adapter-1.2.2/LICENSE-MIT) |
| indexmap | 2.14.1 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/indexmap-2.14.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/indexmap-2.14.1/LICENSE-MIT) |
| itoa | 1.0.18 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/itoa-1.0.18/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/itoa-1.0.18/LICENSE-MIT) |
| learning_mode_core | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/learning_mode_core-0.8.0/LICENSE.md) |
| learning_mode_windows | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/learning_mode_windows-0.8.0/LICENSE.md) |
| litemap | 0.8.3 | Unicode-3.0 | [LICENSE](consumer-dependencies/litemap-0.8.3/LICENSE) |
| memchr | 2.8.3 | Unlicense OR MIT | [COPYING](consumer-dependencies/memchr-2.8.3/COPYING), [LICENSE-MIT](consumer-dependencies/memchr-2.8.3/LICENSE-MIT) |
| mxc_config_contract | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/mxc_config_contract-0.8.0/LICENSE.md) |
| mxc_telemetry | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/mxc_telemetry-0.8.0/LICENSE.md) |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/once_cell-1.21.4/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/once_cell-1.21.4/LICENSE-MIT) |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/percent-encoding-2.3.2/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/percent-encoding-2.3.2/LICENSE-MIT) |
| potential_utf | 0.1.6 | Unicode-3.0 | [LICENSE](consumer-dependencies/potential_utf-0.1.6/LICENSE) |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/proc-macro2-1.0.107/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/proc-macro2-1.0.107/LICENSE-MIT) |
| process_security_environment_spec | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/process_security_environment_spec-0.8.0/LICENSE.md) |
| quote | 1.0.47 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/quote-1.0.47/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/quote-1.0.47/LICENSE-MIT) |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | [COPYRIGHT](consumer-dependencies/rand_core-0.10.1/COPYRIGHT), [LICENSE-APACHE](consumer-dependencies/rand_core-0.10.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/rand_core-0.10.1/LICENSE-MIT) |
| restricted-execution-mxc | 0.1.0 | Apache-2.0 | [LICENSE](consumer-dependencies/restricted-execution-mxc-0.1.0/LICENSE), [NOTICE](consumer-dependencies/restricted-execution-mxc-0.1.0/NOTICE) |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/rustc_version-0.4.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/rustc_version-0.4.1/LICENSE-MIT) |
| same-file | 1.0.6 | Unlicense/MIT | [COPYING](consumer-dependencies/same-file-1.0.6/COPYING), [LICENSE-MIT](consumer-dependencies/same-file-1.0.6/LICENSE-MIT) |
| sandbox_spec | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/sandbox_spec-0.8.0/LICENSE.md) |
| semver | 1.0.28 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/semver-1.0.28/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/semver-1.0.28/LICENSE-MIT) |
| serde | 1.0.229 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde-1.0.229/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde-1.0.229/LICENSE-MIT) |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_core-1.0.229/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_core-1.0.229/LICENSE-MIT) |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_derive-1.0.229/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_derive-1.0.229/LICENSE-MIT) |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_json-1.0.154/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_json-1.0.154/LICENSE-MIT) |
| serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/serde_path_to_error-0.1.20/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/serde_path_to_error-0.1.20/LICENSE-MIT) |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/sha2-0.10.9/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/sha2-0.10.9/LICENSE-MIT) |
| smallvec | 1.16.0 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/smallvec-1.16.0/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/smallvec-1.16.0/LICENSE-MIT) |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/stable_deref_trait-1.2.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/stable_deref_trait-1.2.1/LICENSE-MIT) |
| syn | 2.0.119 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/syn-2.0.119/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/syn-2.0.119/LICENSE-MIT) |
| syn | 3.0.4 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/syn-3.0.4/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/syn-3.0.4/LICENSE-MIT) |
| synstructure | 0.13.2 | MIT | [LICENSE](consumer-dependencies/synstructure-0.13.2/LICENSE) |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/tempfile-3.27.0/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/tempfile-3.27.0/LICENSE-MIT) |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/thiserror-2.0.21/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/thiserror-2.0.21/LICENSE-MIT) |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/thiserror-impl-2.0.21/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/thiserror-impl-2.0.21/LICENSE-MIT) |
| tinystr | 0.8.4 | Unicode-3.0 | [LICENSE](consumer-dependencies/tinystr-0.8.4/LICENSE) |
| tracelogging | 1.2.3 | MIT | [LICENSE](consumer-dependencies/tracelogging-1.2.3/LICENSE) |
| tracelogging_macros | 1.2.3 | MIT | [LICENSE](consumer-dependencies/tracelogging_macros-1.2.3/LICENSE) |
| typenum | 1.20.1 | MIT OR Apache-2.0 | [LICENSE](consumer-dependencies/typenum-1.20.1/LICENSE), [LICENSE-APACHE](consumer-dependencies/typenum-1.20.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/typenum-1.20.1/LICENSE-MIT) |
| unicode-general-category | 1.1.0 | Apache-2.0 | [LICENSE](consumer-dependencies/unicode-general-category-1.1.0/LICENSE) |
| unicode-ident | 1.0.24 | (MIT OR Apache-2.0) AND Unicode-3.0 | [LICENSE-APACHE](consumer-dependencies/unicode-ident-1.0.24/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/unicode-ident-1.0.24/LICENSE-MIT), [LICENSE-UNICODE](consumer-dependencies/unicode-ident-1.0.24/LICENSE-UNICODE) |
| url | 2.5.8 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/url-2.5.8/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/url-2.5.8/LICENSE-MIT) |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT | [COPYRIGHT](consumer-dependencies/utf8_iter-1.0.4/COPYRIGHT), [LICENSE-APACHE](consumer-dependencies/utf8_iter-1.0.4/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/utf8_iter-1.0.4/LICENSE-MIT) |
| uuid | 1.26.0 | Apache-2.0 OR MIT | [LICENSE-APACHE](consumer-dependencies/uuid-1.26.0/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/uuid-1.26.0/LICENSE-MIT) |
| version_check | 0.9.5 | MIT/Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/version_check-0.9.5/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/version_check-0.9.5/LICENSE-MIT) |
| widestring | 1.2.1 | MIT OR Apache-2.0 | [LICENSE-APACHE](consumer-dependencies/widestring-1.2.1/LICENSE-APACHE), [LICENSE-MIT](consumer-dependencies/widestring-1.2.1/LICENSE-MIT) |
| winapi-util | 0.1.11 | Unlicense OR MIT | [COPYING](consumer-dependencies/winapi-util-0.1.11/COPYING), [LICENSE-MIT](consumer-dependencies/winapi-util-0.1.11/LICENSE-MIT) |
| windows | 0.62.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-0.62.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-0.62.2/license-mit) |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-collections-0.3.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-collections-0.3.2/license-mit) |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-core-0.62.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-core-0.62.2/license-mit) |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-future-0.3.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-future-0.3.2/license-mit) |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-implement-0.60.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-implement-0.60.2/license-mit) |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-interface-0.59.3/license-apache-2.0), [license-mit](consumer-dependencies/windows-interface-0.59.3/license-mit) |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-link-0.2.1/license-apache-2.0), [license-mit](consumer-dependencies/windows-link-0.2.1/license-mit) |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-numerics-0.3.1/license-apache-2.0), [license-mit](consumer-dependencies/windows-numerics-0.3.1/license-mit) |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-result-0.4.1/license-apache-2.0), [license-mit](consumer-dependencies/windows-result-0.4.1/license-mit) |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-strings-0.5.1/license-apache-2.0), [license-mit](consumer-dependencies/windows-strings-0.5.1/license-mit) |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-sys-0.59.0/license-apache-2.0), [license-mit](consumer-dependencies/windows-sys-0.59.0/license-mit) |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-sys-0.61.2/license-apache-2.0), [license-mit](consumer-dependencies/windows-sys-0.61.2/license-mit) |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-targets-0.52.6/license-apache-2.0), [license-mit](consumer-dependencies/windows-targets-0.52.6/license-mit) |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows-threading-0.2.1/license-apache-2.0), [license-mit](consumer-dependencies/windows-threading-0.2.1/license-mit) |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | [license-apache-2.0](consumer-dependencies/windows_x86_64_msvc-0.52.6/license-apache-2.0), [license-mit](consumer-dependencies/windows_x86_64_msvc-0.52.6/license-mit) |
| winreg | 0.55.0 | MIT | [LICENSE](consumer-dependencies/winreg-0.55.0/LICENSE) |
| writeable | 0.6.4 | Unicode-3.0 | [LICENSE](consumer-dependencies/writeable-0.6.4/LICENSE) |
| wxc_common | 0.8.0 | MIT | [LICENSE.md](consumer-dependencies/wxc_common-0.8.0/LICENSE.md) |
| yoke | 0.8.3 | Unicode-3.0 | [LICENSE](consumer-dependencies/yoke-0.8.3/LICENSE) |
| yoke-derive | 0.8.2 | Unicode-3.0 | [LICENSE](consumer-dependencies/yoke-derive-0.8.2/LICENSE) |
| zerofrom | 0.1.8 | Unicode-3.0 | [LICENSE](consumer-dependencies/zerofrom-0.1.8/LICENSE) |
| zerofrom-derive | 0.1.7 | Unicode-3.0 | [LICENSE](consumer-dependencies/zerofrom-derive-0.1.7/LICENSE) |
| zerotrie | 0.2.5 | Unicode-3.0 | [LICENSE](consumer-dependencies/zerotrie-0.2.5/LICENSE) |
| zerovec | 0.11.8 | Unicode-3.0 | [LICENSE](consumer-dependencies/zerovec-0.11.8/LICENSE) |
| zerovec-derive | 0.11.6 | Unicode-3.0 | [LICENSE](consumer-dependencies/zerovec-derive-0.11.6/LICENSE) |
| zmij | 1.0.23 | MIT | [LICENSE-MIT](consumer-dependencies/zmij-1.0.23/LICENSE-MIT) |

The machine-readable [consumer-inventory.json](consumer-inventory.json) records resolved features, dependency edges, original-text hashes and previous official retrieval URLs where applicable. Regenerate when the consumer lock or resolved features change. Installer copying the entire licenses tree carries both independent-helper and consumer inventories.
