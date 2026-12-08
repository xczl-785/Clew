# Resolved Mac dependency attribution

`dependency-inventory.json` records the recursive locked Cargo resolve-node closure rooted at
`restricted-execution-seatbelt`, filtered for `aarch64-apple-darwin`. It includes the root crate,
normal/build/proc-macro dependencies, and workspace-unified features. In particular, the workspace
application enables additional serde_json features, so this is not the smallest standalone-default
crate graph. It is neither the entire application dependency list nor a binary linkage claim.

`consumer-extra-inventory.json` separately records `unicode-normalization` and its dependencies,
used by the Mac host permission layer for filesystem-name aliases. They are not dependencies of
the Seatbelt crate itself. Windows does not gain these dependencies through this record.

Each package row retains name/version/source, SPDX expression, resolved features and dependency
edges, the cached manifest hash, registry package checksum from the locked Cargo.lock registry entry, preserved
notice paths and file hashes. The crate .gitattributes preserves upstream attribution bytes, including original CRLF and final blank lines; whitespace checks stay enabled for authored code and inventories. Registry manifests are Cargo's cached normalized `Cargo.toml` files;
the registry package checksum identifies the downloaded package, not a reconstructed source tree.
The local root crate's source/notice hashes are kept at its existing owners instead of duplicating
its source into this directory.

The root crate's `LICENSE` and `NOTICE` hashes in this inventory match their committed Git blob
bytes. On Windows, checkout line-ending conversion can produce CRLF working-tree copies with
different byte hashes; verify these two entries against `git show HEAD:<repository-relative-path>`
when that conversion applies. This does not change the recorded source bytes or license text.

`dependencies/` and `consumer-extra/` contain package-level LICENSE/NOTICE/COPYRIGHT/COPYING
artifacts from the exact cached packages, including every Unicode license required by composite
SPDX expressions. No source code, tokens, runtime configuration, AppleDouble `._*` files, or
irrelevant test-fixture licenses are included.

To refresh, run the recorded metadata command from the CodebaseAgent root after finalizing the
lockfile, identify the root package's resolve node and recursively traverse `deps[].pkg`, then
collect package-level attribution from each resolved package's `manifest_path` directory. Check
all preserved hashes and re-run the target graph boundary check before replacing these records.
Metadata hashes identify the exact local command bytes; path-sensitive metadata hashes may differ
between machines even with the same packages. Source/runtime guarantees are outside this inventory.
