# Third-party notices

This inventory accompanies the independent extraction. It does not claim that every candidate source file has been copied. The exact migrated-file inventory is [SOURCES.md](docs/SOURCES.md), and the resolved Windows dependency declarations and preserved texts are listed in [DEPENDENCIES.md](licenses/DEPENDENCIES.md).

| Component | Fixed source | Declared license | Material preserved |
| --- | --- | --- | --- |
| OpenAI Codex | `59cd242d5ea7464c8450b9f50a802ffdba0a7407` | Apache-2.0 for the inspected workspace and extraction candidates; individual files must retain any additional notices | Complete original [LICENSE](LICENSE), applicable attribution in [NOTICE](NOTICE), complete unmodified [upstream NOTICE](licenses/Codex-NOTICE.original) |
| Microsoft MXC | `6cd3d58f05d3447e67109cfb75e042803b843ca4` | MIT at the repository root | Complete original [MIT text](licenses/MXC-MIT.txt), Microsoft attribution in NOTICE |

The upstream Codex NOTICE also mentions Ratatui. The original is retained as provenance; this does not assert that Ratatui or Codex TUI code has been copied into this module. If future extracted code includes additional third-party portions (for example the separately licensed process utilities), their notices must be added before distribution.

The current local launcher, Job owner, control protocol, execution owner and fixtures are independently written for this module, with behavior comparisons recorded in [SOURCES.md](docs/SOURCES.md). They do not vendor Codex's generic `utils/pty` implementation or its separately attributed terminal code. The native policy mapping and ETW linkage retain explicit Codex source attribution; the helper's native-runner sequence is recorded as an adaptation with a new control and transport contract.

MXC is a fixed Cargo Git dependency, not presently vendored into this repository. Its complete checkout was obtained and HEAD verified at the revision above. The selected eight MXC crates (`appcontainer_common`, `wxc_common`, `learning_mode_windows`, `learning_mode_core`, `mxc_config_contract`, `mxc_telemetry`, `sandbox_spec`, `process_security_environment_spec`) each declare `license.workspace = true`; `src/Cargo.toml` declares MIT. A targeted scan of those crates found no separately declared license overriding that declaration. This is not an audit of unselected MXC backends or every future feature.

The generated `process_security_environment_spec` schema explicitly carries Microsoft copyright and MIT notices. The `sandbox_spec` source schema carries `Copyright (c) Microsoft Corporation. All rights reserved.`; its generated crate declares workspace MIT. That copyright notice is preserved here without asserting a separate license for SDK assets outside the fixed repository. Both generated crates remain unmodified Git dependencies. The fixed PSEC regeneration provenance is preserved in [MXC-PSEC-provenance.toml](licenses/MXC-PSEC-provenance.toml); no Windows SDK files were copied from an installed SDK into this project.

## Current inventory boundary

As of 2026-10-28, root license originals are preserved and checked against fixed Git blobs, and the selected MXC source declarations and generated-schema provenance have been inspected. Locked offline Cargo metadata filtered for `x86_64-pc-windows-msvc` contains 94 dependency packages (excluding this project), including build dependencies. Their declared license expressions and preserved license/notice texts are recorded in [the human-readable inventory](licenses/DEPENDENCIES.md) and [the hashed machine-readable inventory](licenses/dependency-inventory.json). Expressions include MIT, Apache-2.0, Unicode-3.0 and Unlicense alternatives; original combined expressions are preserved rather than silently choosing one side.

FlatBuffers and the two TraceLogging crates omit license files from their published crate roots. Their original license texts were obtained from official repository commits identified by the packages' `.cargo_vcs_info.json`; exact URLs and hashes are in the machine-readable inventory. Other registry texts were copied byte-for-byte from fetched crate packages. MXC dependency entries refer to the shared fixed original MIT text.

The inventory is a source/notice collection for the resolved Windows build, not a claim that every Cargo.lock package is linked into a binary. Non-Windows package trees, unselected features and future dependencies are outside this checkpoint. Recheck the inventory when Cargo.lock or enabled features change, and include these materials with any distribution containing the corresponding dependencies.

References: [Codex fixed source](https://github.com/openai/codex/tree/59cd242d5ea7464c8450b9f50a802ffdba0a7407), [MXC fixed license](https://raw.githubusercontent.com/microsoft/mxc/6cd3d58f05d3447e67109cfb75e042803b843ca4/LICENSE.md).

## CodebaseAgent consumer inventory

The Windows consumer resolves its own Cargo.lock. Its MXC dependency closure is separately recorded in [consumer-DEPENDENCIES.md](licenses/consumer-DEPENDENCIES.md) and [consumer-inventory.json](licenses/consumer-inventory.json): 101 packages including this adapter (100 dependencies), with 26 dependency package/version pairs differing from the standalone inventory above. This is the closure rooted at `restricted-execution-mxc`, including consumer-unified features and build dependencies, not an inventory of all CodebaseAgent dependencies or a binary link map.

Consumer-selected license/notice originals are preserved under `licenses/consumer-dependencies/`, with 170 file entries and SHA-256 hashes. Every package has preserved text; no missing license file was filled by guessing. Registry package originals were read from the consumer's local source cache. The fixed MXC MIT bytes match the already preserved source. FlatBuffers and the two TraceLogging packages reuse the previously collected official texts only after matching the consumer crate's `.cargo_vcs_info.json` commit to the recorded original URL. Compound license expressions remain unchanged; the consumer closure additionally includes Zlib-declared code.

The consumer inventory records its Cargo.lock and metadata hashes independently. Preserve both inventories when deploying the standalone helper with the consuming application, and refresh the corresponding inventory whenever either lock or its resolved feature set changes. No new online legal interpretation was performed for this local source/notice collection.
