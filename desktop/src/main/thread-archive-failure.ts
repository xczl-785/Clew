import type { ArchiveState } from "../shared.ts";

/** `owns` uses the scoped header and archive marker, not the transcript. */
export async function observeArchiveState(
  probe: () => Promise<{ exists: boolean }>,
): Promise<ArchiveState> {
  try {
    if ((await probe()).exists === true) return "active";
    throw Error("missing_thread");
  } catch (e) {
    if (e instanceof Error && e.message === "thread_archived")
      return "archived";
    if (e instanceof Error && e.message === "invalid_archive_state")
      return "unavailable";
    throw e;
  }
}

/**
 * `owns` can succeed just before another client archives the thread. Rust
 * still refuses to open its writer. Only upgrade an ambiguous transport
 * failure with an authoritative catalog code; never use arbitrary stderr.
 */
export async function archiveFailureAfterResume(
  error: unknown,
  recheck?: () => Promise<unknown>,
): Promise<unknown> {
  if (
    !recheck ||
    !(error instanceof Error) ||
    ![
      "sidecar_disconnected",
      "sidecar_input_closed",
      "sidecar_timeout",
    ].includes(error.message)
  )
    return error;
  try {
    await recheck();
  } catch (state) {
    if (
      state instanceof Error &&
      ["thread_archived", "invalid_archive_state"].includes(state.message)
    )
      return state;
  }
  return error;
}
