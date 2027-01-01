# Upstream source

Derived from https://github.com/openai/codex at revision
`59cd242d5ea7464c8450b9f50a802ffdba0a7407` (Apache-2.0).

Sources: codex-rs/apply-patch/src/{lib.rs,parser.rs,streaming_parser.rs,
file_update.rs,seek_sequence.rs,text_file.rs} and
codex-rs/core/src/turn_diff_tracker.rs.

Modifications: omit standalone/shell invocation and remote environment entrypoints;
replace asynchronous executor I/O with an injected synchronous PatchFileSystem;
replace PathUri with std paths; preserve typed matching errors and OS I/O codes; retain patch parsing, matching, line-ending,
committed-delta and cumulative-diff algorithms. SHA1 blob OIDs use existing ring.
Parser tests use deterministic absolute paths instead of upstream temp helpers;
application/delta/tracker integration tests use an in-memory filesystem.

This component has no default host filesystem implementation. The caller must
provide authorization, path resolution/alias checks, cancellation, file bounds
and actual write semantics. Delete/Move remain available; the application must reject
unsupported operations before execution. The engine first resolves, reads, validates
and computes the entire patch against an ordered in-memory overlay, then commits
in order. Predictable preflight errors leave all files untouched; actual commit
I/O failures still report a real committed prefix and are not a rollback transaction.
Host preflight hooks validate writable targets and deletable sources without mutation.
Same-object moves become in-place updates (original case spelling retained); host
identity checks cover case-insensitive aliases. Failed writes can invalidate exact deltas. Tracker coverage is only
provided patch deltas, not shell/external filesystem mutations.

The upstream NOTICE attribution to Ratatui does not apply to these non-UI sources.
No Ratatui source or assets are included in this component.

The tracker additionally validates the continuity of supplied committed preimages:
an old/overwritten image differing from a previously observed current image (or
known absence) invalidates the cumulative diff and releases retained images. This
uses delta contents only, never filesystem reads; changes to paths not yet observed
are outside its detection scope. Source/destination continuity is checked for moves.

Block3 local repairs: streaming increments return borrowed hunk views (owned
snapshots only on demand/finish); pure renames and final CR are supported. Parsing
accepts Markdown/strip-tab heredoc wrappers, unified range headers (old source positions and counts retained,
including context-free insertions) and section separators. Anchor-only insertion, single-blank matching, EOF fallback and UTF-8
BOM preservation have deterministic regressions.

The ordered preflight overlay records implicit parent directories, so a later
file operation cannot treat a staged directory as absent. Same-spelling
case variants are only unified after host identity confirmation, including
ordinary updates rather than only moves.
