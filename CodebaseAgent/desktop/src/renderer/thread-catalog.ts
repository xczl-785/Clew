import type { Page } from "../shared";

export const THREAD_PAGE_SIZE = 45;
export const catalogKey = (projectId: string, archived: boolean) =>
  archived ? "archive:" + projectId : projectId;

export function appendThreadPages(current: Page | undefined, next: Page): Page {
  const previous = current?.threads ?? [];
  const seen = new Set(previous.map((t) => t.id));
  return {
    threads: [
      ...previous,
      ...next.threads.filter((t) => {
        if (seen.has(t.id)) return false;
        seen.add(t.id);
        return true;
      }),
    ],
    nextOffset: next.nextOffset,
  };
}

/** Re-read the depth the user expanded, rather than retaining stale entries or collapsing to page 1. */
export async function refreshThreadPages(
  depth: number,
  read: (offset: number) => Promise<Page>,
  valid: () => boolean,
): Promise<Page | null> {
  let nextOffset = 0,
    count = 0;
  let merge: Page | undefined;
  const maxPages = Math.max(1, Math.ceil(depth / THREAD_PAGE_SIZE) + 1);
  while (valid() && count < maxPages) {
    const cursor = nextOffset;
    const latest = await read(cursor);
    if (!valid()) return null;
    merge = appendThreadPages(merge, latest);
    count++;
    if (latest.nextOffset === null || latest.nextOffset <= cursor)
      return { ...merge, nextOffset: null };
    if (merge.threads.length >= Math.max(THREAD_PAGE_SIZE, depth)) return merge;
    nextOffset = latest.nextOffset;
  }
  return valid() ? merge || null : null;
}

/** Guard a project/list lifecycle against a stale native promise that returns out of order. */
export class Epochs {
  private current = new Map<string, number>();
  private next = 0;
  begin(key: string) {
    const value = ++this.next;
    this.current.set(key, value);
    return () => this.current.get(key) === value;
  }
  invalidate(key: string) {
    this.current.delete(key);
  }
}
