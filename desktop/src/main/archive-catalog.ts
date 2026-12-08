import type { ArchiveCursor, ArchivePage, ArchiveRow, Page } from "../shared";

const ARCHIVE_PAGE_SIZE = 45;
type ProjectCursor = Omit<ArchiveCursor, "projectId"> & {
  includeEqual: boolean;
};
type ReadPage = (
  projectId: string,
  cursor: ProjectCursor | null,
  limit: number,
) => Promise<{ threads: Page["threads"]; hasMore: boolean }>;

const cmp = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
const newest = (a: ArchiveRow, b: ArchiveRow) =>
  b.updatedAt - a.updatedAt || cmp(a.id, b.id) || cmp(a.projectId, b.projectId);

/** Merge bounded per-project title pages. One stale/unavailable project is
 * reported as incomplete, not confused with a successful empty catalog. */
export async function readArchiveCatalog(
  ids: readonly string[],
  cursor: ArchiveCursor | null,
  read: ReadPage,
  signal: AbortSignal,
): Promise<ArchivePage> {
  const projects = [...new Set(ids)];
  let best: ArchiveRow[] = [];
  let more = false;
  let incomplete = false;
  for (let i = 0; i < projects.length; i += 4) {
    signal.throwIfAborted();
    const pages = await Promise.all(
      projects.slice(i, i + 4).map(async (projectId) => {
        try {
          const after = cursor && {
            updatedAt: cursor.updatedAt,
            id: cursor.id,
            // A same-time, same-thread row from a different project is a
            // distinct identity; place it on the globally correct side.
            includeEqual: projectId > cursor.projectId,
          };
          const page = await read(projectId, after, ARCHIVE_PAGE_SIZE);
          more ||= page.hasMore;
          return page.threads.map((row) => ({ ...row, projectId }));
        } catch {
          incomplete = true;
          return [];
        }
      }),
    );
    signal.throwIfAborted();
    best = best.concat(...pages).sort(newest);
    more ||= best.length > ARCHIVE_PAGE_SIZE;
    best = best.slice(0, ARCHIVE_PAGE_SIZE);
  }
  signal.throwIfAborted();
  const last = best.at(-1);
  return {
    rows: best,
    next:
      more && last
        ? { id: last.id, updatedAt: last.updatedAt, projectId: last.projectId }
        : null,
    incomplete,
  };
}
