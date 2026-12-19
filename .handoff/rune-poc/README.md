# Clew Rune spike evidence

**Status: technical validation, not visual acceptance.** Independent front end
against Clew master 21a69d625f2791a8dc8bcd79081cd530279300fe. The Electron
and TUI source, root Cargo workspace, and release entry points were untouched.
The new Rust workspace browser/review crate is usable by native clients;
Electron still uses its existing implementation.

## macOS Apple M4, Retina 2×

1200 × 800 logical points, 2400 × 1600 pixels. Dev binaries and fixture
histories; real native app processes and Clew Rust CLI, isolated loopback model
only. Rune input uses the native window inspector over its opt-in socket, not
OS-level Chinese IME.

| Scenario | Electron original | Rune native | Rune headless |
| --- | --- | --- | --- |
| Bilingual turn, Markdown, code | electron-m1-conversation.png | rune-native-m1-send.png | rune-headless-conversation.png |
| Reopen durable history | Same conversation baseline | rune-native-m1-history.png | tree-summary.json |
| Search inside an unopened directory | — | rune-native-m2-file-search.png | tree-summary.json |
| Files and actual Git Unified Diff | electron-m2-unified-diff.png | rune-native-m2-review.png | rune-headless-review.png |
| Session search and edit/resend | Existing Electron reference flow | rune-native-m2-search.png, rune-native-m2-edit.png | — |
| Three approvals | Existing Electron reference card | rune-native-m1-approval-once.png, rune-native-m1-approval-deny.png, rune-native-m1-approval-abort.png | — |
| Real subagent catalog and saved transcript | Existing Electron reference flow | rune-native-m2-child-record.png | — |
| 525-row transcript | — | — | rune-headless-long.png |

The compact tree-summary.json is generated from native inspector tree dumps
and synthetic Rune --tree output; the capture scripts can reproduce the raw
files. The long regression checks reachability and virtualization; 22 out
of 525 rows are mounted in the captured viewport. The test evidence includes
native clicks and actual persisted local fixture data but no personal data or
a real provider. See the M2 Fork point picker in rune-native-m2-fork.png.

## Production boundaries exercised separately

- Electron baseline: type checking, renderer/build, 149 shell tests, and
  true-window bilingual conversation, file tree and Git diff.
- Rune: the workspace tests use real folders and Git. Four further tests are
  run explicitly against a fresh isolated loopback fixture and the exact Clew
  CLI. They exercise actual NDJSON hello/start/history, bilingual input, search,
  history-point fork, sent-message edit replacing the old input, context, model
  and permission routing, and Git diff; decisions once, deny and abort (only
  once changes the isolated file); and live preview, parking/reattachment,
  steering and interrupt; and a real subagent backed by the isolated loopback
  provider, re-opened through the native client’s child catalog/history bridge.
- The app-server treats replaceable previews (sequence 0) separately from
  reliable events, and a new connection has no durable thread until a turn
  starts. The bridge preserves both boundaries.
- Workspace reads from the selected tree/worktree without writing to Git
  or sending file contents to a model.

## Launch/memory interpretation

See electron-cold-start-rss.json and rune-native-metrics*.json. Each trial
starts a fresh app process; OS caches are not cleared. Both sample process-tree
RSS after three idle seconds, which can count shared pages more than once.
Electron waits for visible Open Folder and two Chromium animation frames;
Rune waits for the native inspector and that control by presentation frame 2.
These are related first-usable-shell observations, not a renderer microbenchmark,
and do not time provider sign-in or workload execution.

| Prototype build | Fresh process → ready, trials (ms) | Median ready | Median process-tree RSS |
| --- | ---: | ---: | ---: |
| Electron (same master) | 6,137.9 / 726.5 / 860.7 | 860.7 ms | 522.95 MiB |
| Rune | 7,018.8 / 1,029.1 / 1,020.1 | 1,029.1 ms | 131.36 MiB |
Less idle memory was observed in this reduced native client. The first
fresh launch was slower than Electron in these trials; the three runs do not
establish a release-speed claim, and the implementations are not equal in
full app feature coverage.

## Not established by this evidence

- Exact desktop visual and interaction parity is not established. See
  visual-audit.md for differences restricted to the implemented M1/M2 scope.
  Unsupported app surfaces are not represented by placeholder UI text.
- macOS account data/paid provider, OS IME composition, all child-agent history
  forms, external editor integration, and Windows native runtime/IME/HiDPI
  have not been certified. Windows cross-target check does not equal a linked
  distributable or actual startup.
- No changes merged to master; this independent spike branch is available for review.
