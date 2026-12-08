import type { LastView } from "./shared.ts";

const PROJECT_ID = /^[a-f0-9]{32}$/;
const THREAD_ID = /^[A-Za-z0-9_][A-Za-z0-9_-]{0,239}$/;
const DRAFT_SUFFIX =
  /^:[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/;

/** A bad optional pointer must not make older state, drafts or preferences unreadable. */
export function checkedLastView(value: unknown): LastView | undefined {
  if (value == null || typeof value !== "object" || Array.isArray(value))
    return;
  const { projectId, threadId, draftKey } = value as Partial<LastView>;
  if (typeof projectId !== "string" || !PROJECT_ID.test(projectId)) return;
  if (
    typeof threadId === "string" &&
    THREAD_ID.test(threadId) &&
    draftKey === undefined
  )
    return { projectId, threadId };
  if (threadId !== undefined) return;

  const base = "new:" + projectId;
  if (
    typeof draftKey === "string" &&
    (draftKey === base ||
      (draftKey.startsWith(base) &&
        DRAFT_SUFFIX.test(draftKey.slice(base.length))))
  )
    return { projectId, draftKey };
  return { projectId };
}
