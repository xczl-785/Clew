import { tr, useI18n } from "./i18n";
import { useEffect, useRef, useState } from "react";
import type { Page, Project } from "../shared";
import { SettingsFilter } from "./SettingsFilter";
import { filterArchiveTitles, settingsQuery } from "./settings-search";
import { appendThreadPages, THREAD_PAGE_SIZE } from "./thread-catalog";

export function SettingsArchives({
  projects,
  open,
  restore,
  onDeleted,
}: {
  projects: Project[];
  open: (project: Project, row: Page["threads"][number]) => void;
  restore: (projectId: string, threadId: string) => Promise<boolean>;
  onDeleted?: (projectId: string, threadId: string) => void;
}) {
  const t = useI18n();
  const [selected, setSelected] = useState("");
  const project = projects.find((item) => item.id === selected);
  const [page, setPage] = useState<Page | null>(null);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const [restoring, setRestoring] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const epoch = useRef(0);
  const loadedPages = useRef(0);
  const readPlan = useRef({ offset: 0, maxPages: 1, omit: "" });
  const input = useRef<HTMLInputElement>(null);
  const filtering = !!settingsQuery(query);
  const rows = filterArchiveTitles(page?.threads ?? [], query);
  async function load(
    projectId: string,
    revision: number,
    plan = { offset: 0, maxPages: 1, omit: "" },
  ) {
    if (epoch.current !== revision) return;
    readPlan.current = plan;
    setBusy(true);
    setError("");
    try {
      let cursor = plan.offset;
      let pages = 0;
      let result: Page | undefined;
      // Normal reads are one page. A restore may re-read, but never expand,
      // the number of pages the user had already loaded.
      while (pages < plan.maxPages && epoch.current === revision) {
        const next = await window.cba.threads(
          projectId,
          cursor,
          THREAD_PAGE_SIZE,
          true,
        );
        if (epoch.current !== revision) return;
        const nextOffset =
          next.nextOffset != null && next.nextOffset > cursor
            ? next.nextOffset
            : null;
        result = appendThreadPages(result, {
          threads: plan.omit
            ? next.threads.filter((row) => row.id !== plan.omit)
            : next.threads,
          nextOffset,
        });
        pages++;
        if (nextOffset == null) break;
        cursor = nextOffset;
      }
      if (result && epoch.current === revision) {
        const next = result;
        loadedPages.current = (plan.offset ? loadedPages.current : 0) + pages;
        setPage((old) =>
          plan.offset ? appendThreadPages(old ?? undefined, next) : next,
        );
      }
    } catch {
      if (epoch.current === revision)
        setError("未能读取所选工作区的归档，请重试。");
    } finally {
      if (epoch.current === revision) setBusy(false);
    }
  }
  useEffect(() => {
    const revision = ++epoch.current;
    loadedPages.current = 0;
    readPlan.current = { offset: 0, maxPages: 1, omit: "" };
    setPage(null);
    setQuery("");
    setRestoring(null);
    setNotice("");
    setError("");
    setBusy(false);
    if (selected && project?.id) void load(project.id, revision);
    return () => {
      epoch.current++;
    };
  }, [selected, project?.id]);
  async function restoreRow(projectId: string, threadId: string) {
    const revision = epoch.current;
    setRestoring(threadId);
    setNotice("");
    setError("");
    try {
      if (await restore(projectId, threadId)) {
        if (epoch.current !== revision) return;
        // The restored ID is no longer in this list, even if reloading fails.
        // Clear the invalidated cursor and restart from the first real page.
        setPage((old) =>
          old
            ? {
                threads: old.threads.filter((row) => row.id !== threadId),
                nextOffset: null,
              }
            : old,
        );
        setNotice("会话已恢复到项目列表。");
        await load(projectId, revision, {
          offset: 0,
          maxPages: Math.max(1, loadedPages.current),
          omit: threadId,
        });
      } else if (epoch.current === revision) {
        setError("未能恢复这条会话。如果其他客户端仍在使用，请释放后重试。");
      }
    } catch {
      if (epoch.current === revision) setError("未能恢复这条会话，请重试。");
    } finally {
      if (epoch.current === revision) {
        setRestoring(null);
        // The original button can disappear after restore or be disabled
        // during the refresh. Do not steal focus if the user moved it.
        if (document.activeElement === document.body) input.current?.focus();
      }
    }
  }
  async function deleteRow(projectId: string, threadId: string) {
    const revision = epoch.current;
    setRestoring(threadId);
    setNotice("");
    setError("");
    try {
      const result = await window.cba.deleteArchivedThread(projectId, threadId);
      if (!result.deleted) return;
      onDeleted?.(projectId, threadId);
      if (revision !== epoch.current) return;
      setPage((old) =>
        old
          ? {
              ...old,
              threads: old.threads.filter((row) => row.id !== threadId),
              nextOffset: null,
            }
          : old,
      );
      setNotice(
        result.cleanupWarning
          ? "会话已删除，但部分附属记录未能清理。不会恢复已删除的会话。"
          : "会话已永久删除。",
      );
      await load(projectId, revision, {
        offset: 0,
        maxPages: Math.max(1, loadedPages.current),
        omit: threadId,
      });
    } catch {
      if (revision === epoch.current)
        setError(
          "未能删除。会话可能已恢复、正由另一客户端使用，或归档状态不可确认。请重新读取。",
        );
    } finally {
      if (revision === epoch.current) {
        setRestoring(null);
        if (document.activeElement === document.body) input.current?.focus();
      }
    }
  }
  return (
    <section
      className="cba-settings-area cba-settings-archives"
      aria-labelledby="cba-settings-archive"
      aria-busy={busy || !!restoring || undefined}
    >
      <h3 id="cba-settings-archive" className="cba-settings-sr">
        {tr("归档管理")}
      </h3>
      <div className="cba-settings-card cba-settings-archive-panel">
        {projects.length > 0 && (
          <div className="cba-settings-archive-toolbar">
            <SettingsFilter
              id="settings-archive-search"
              label={tr("筛选归档标题")}
              placeholder={
                project ? tr("搜索归档标题") : tr("选择工作区后可搜索")
              }
              value={query}
              onChange={setQuery}
              describedBy={project ? "settings-archive-scope" : undefined}
              disabled={!project}
              inputRef={input}
            />
            <label
              className="cba-settings-sr"
              htmlFor="settings-archive-project"
            >
              {tr("工作区")}
            </label>
            <select
              id="settings-archive-project"
              className="cba-settings-select"
              data-testid="settings-archive-project"
              value={project?.id ?? ""}
              disabled={!!restoring}
              onChange={(event) => {
                // Invalidate immediately, including completions before the next effect.
                epoch.current++;
                setPage(null);
                setQuery("");
                setSelected(event.target.value);
              }}
            >
              <option value="">{tr("选择工作区…")}</option>
              {projects.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name}
                </option>
              ))}
            </select>
          </div>
        )}
        <div className="cba-settings-archive-body">
          {!project && (
            <p className="cba-settings-empty">
              {projects.length
                ? tr("选择工作区后查看归档。")
                : tr("未登记本机工作区。")}
            </p>
          )}
          {busy && <p role="status">{tr("正在读取归档…")}</p>}
          {error && (
            <div className="cba-settings-error" role="alert">
              <p>{tr(error)}</p>
              {project && (
                <button
                  type="button"
                  className="cba-settings-secondary"
                  disabled={busy || !!restoring}
                  onClick={() =>
                    void load(project.id, epoch.current, readPlan.current)
                  }
                >
                  {tr("重新读取")}
                </button>
              )}
            </div>
          )}
          {notice && <p role="status">{tr(notice)}</p>}
          {project &&
            page &&
            !page.threads.length &&
            !busy &&
            !error &&
            page.nextOffset == null && (
              <p className="cba-settings-empty" role="status">
                {tr("此工作区没有已归档会话。")}
              </p>
            )}
          {project &&
            page &&
            filtering &&
            !busy &&
            !error &&
            (page.threads.length > 0 || page.nextOffset != null) && (
              <p
                className={
                  rows.length
                    ? "cba-settings-footnote cba-settings-result-count"
                    : "cba-settings-empty"
                }
                role="status"
                data-testid="settings-archive-match"
              >
                {rows.length
                  ? t(
                      `已加载标题中有 ${rows.length} 条匹配。`,
                      `${rows.length} matching loaded titles.`,
                      `已載入標題中有 ${rows.length} 則符合。`,
                    )
                  : tr("已加载的归档中没有匹配标题。")}
              </p>
            )}
          {project && rows.length > 0 && (
            <ul
              className="cba-settings-archive-list"
              data-testid="settings-archive-list"
            >
              {rows.map((row) => (
                <li key={row.id}>
                  <div>
                    <strong>{row.title || row.id}</strong>
                    {Number.isFinite(row.updatedAt) && row.updatedAt > 0 && (
                      <small>{new Date(row.updatedAt).toLocaleString()}</small>
                    )}
                  </div>
                  <div className="cba-settings-archive-actions">
                    <button
                      type="button"
                      data-testid="settings-archive-open"
                      className="cba-settings-secondary cba-settings-archive-open"
                      disabled={!!restoring}
                      onClick={() => open(project, row)}
                    >
                      {tr("打开")}
                    </button>
                    <button
                      type="button"
                      data-testid="settings-archive-restore"
                      className="cba-settings-secondary"
                      disabled={busy || !!restoring}
                      onClick={() => void restoreRow(project.id, row.id)}
                    >
                      {restoring === row.id ? tr("正在恢复…") : tr("恢复")}
                    </button>
                    <button
                      type="button"
                      data-testid="settings-archive-delete"
                      className="cba-settings-secondary"
                      disabled={busy || !!restoring}
                      onClick={() => void deleteRow(project.id, row.id)}
                    >
                      {tr("永久删除…")}
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          )}
          {project && page?.nextOffset != null && (
            <button
              type="button"
              data-testid="settings-archive-next"
              className="cba-settings-secondary"
              disabled={busy || !!restoring}
              onClick={() => {
                if (page.nextOffset != null)
                  void load(project.id, epoch.current, {
                    offset: page.nextOffset,
                    maxPages: 1,
                    omit: "",
                  });
              }}
            >
              {tr("加载更多")}
            </button>
          )}
        </div>
      </div>
      {project && (
        <p className="cba-settings-footnote" id="settings-archive-scope">
          {tr(
            "只筛选此工作区已加载的标题，不自动读取更多归档。可只读打开、恢复；永久删除需要再次确认，且不能删除正在使用的会话。",
          )}
        </p>
      )}
    </section>
  );
}
