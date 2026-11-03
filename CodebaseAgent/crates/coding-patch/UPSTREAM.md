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
unsupported operations and same-object moves before execution. Multiple files are sequential, not a
transaction. Failed writes can invalidate exact deltas. Tracker coverage is only
provided patch deltas, not shell/external filesystem mutations.

The upstream NOTICE attribution to Ratatui does not apply to these non-UI sources.
No Ratatui source or assets are included in this component.

The tracker additionally validates the continuity of supplied committed preimages:
an old/overwritten image differing from a previously observed current image (or
known absence) invalidates the cumulative diff and releases retained images. This
uses delta contents only, never filesystem reads; changes to paths not yet observed
are outside its detection scope. Source/destination continuity is checked for moves.
