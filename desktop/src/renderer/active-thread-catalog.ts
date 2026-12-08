import { useRef, useState } from "react";
import type { Page } from "../shared";
import {
  appendThreadPages,
  Epochs,
  refreshThreadPages,
  THREAD_PAGE_SIZE,
} from "./thread-catalog";

/** Live sidebar rows only. Project lifecycle, history and archives have separate owners. */
export function useActiveThreadCatalog(
  canReadProject: (id: string) => boolean,
  readPage: (id: string, offset: number, limit: number) => Promise<Page>,
  reportError: (error: unknown) => void,
) {
  const [pages, setPages] = useState<Record<string, Page>>({});
  const [pendingPages, setPendingPages] = useState<Record<string, boolean>>({});
  const pageRefs = useRef<Record<string, Page>>({});
  const listFlights = useRef(new Set<string>());
  const catalogEpoch = useRef(new Epochs());
  const refreshingAt = useRef(new Map<string, number>());

  const updatePages = (
    fn: (old: Record<string, Page>) => Record<string, Page>,
  ) => {
    const next = fn(pageRefs.current);
    pageRefs.current = next;
    setPages(next);
  };
  const invalidateList = (id: string) => {
    catalogEpoch.current.invalidate(id);
    listFlights.current.delete(id);
    refreshingAt.current.delete(id);
    setPendingPages((old) => {
      const next = { ...old };
      delete next[id];
      return next;
    });
  };
  const removeActiveRow = (id: string, tid: string) => {
    // Invalidate pre-mutation replies before removing the stale row. Keeping
    // the rest of the page preserves active entries and pagination depth.
    invalidateList(id);
    updatePages((old) => {
      const data = old[id];
      return data
        ? {
            ...old,
            [id]: {
              ...data,
              threads: data.threads.filter((row) => row.id !== tid),
            },
          }
        : old;
    });
  };
  // The workbench owns only the active list. SettingsArchives owns its
  // separately scoped archive query, including paging and invalidation.
  const page = async (id: string, offset = 0, quiet = false) => {
    if (!canReadProject(id)) return;
    const key = id;
    if (listFlights.current.has(key)) return;
    const current = catalogEpoch.current.begin(key);
    const valid = () => current() && canReadProject(id);
    listFlights.current.add(key);
    refreshingAt.current.set(key, Date.now());
    setPendingPages((ps) => ({ ...ps, [key]: true }));
    try {
      const read = (cursor: number) => readPage(id, cursor, THREAD_PAGE_SIZE);
      const next = offset
        ? await read(offset)
        : await refreshThreadPages(
            pageRefs.current[key]?.threads.length || 0,
            read,
            valid,
          );
      if (valid() && next) {
        updatePages((old) => ({
          ...old,
          [key]: offset ? appendThreadPages(old[key], next) : next,
        }));
        return true;
      }
    } catch (e) {
      if (valid() && !quiet) reportError(e);
    } finally {
      if (current()) {
        listFlights.current.delete(key);
        setPendingPages((ps) => ({ ...ps, [key]: false }));
      }
    }
  };
  const renameThread = (projectId: string, tid: string, title: string) => {
    updatePages((ps) =>
      ps[projectId]
        ? {
            ...ps,
            [projectId]: {
              ...ps[projectId],
              threads: ps[projectId].threads.map((t) =>
                t.id === tid ? { ...t, title } : t,
              ),
            },
          }
        : ps,
    );
  };
  const forgetProject = (id: string) => {
    updatePages((old) => {
      const copy = { ...old };
      delete copy[id];
      return copy;
    });
  };
  return {
    pages,
    pendingPages,
    page,
    invalidateList,
    removeActiveRow,
    renameThread,
    forgetProject,
    findThread: (id: string, threadId: string) =>
      pageRefs.current[id]?.threads.find((row) => row.id === threadId),
    isReading: (id: string) => listFlights.current.has(id),
    lastRefresh: (id: string) => refreshingAt.current.get(id) || 0,
  };
}
