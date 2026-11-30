import { useEffect, useRef, useState } from "react";
import type { Page, Project } from "../shared";
import { appendThreadPages, THREAD_PAGE_SIZE } from "./thread-catalog";

export function SettingsArchives({
  projects,
  open,
  restore,
}: {
  projects: Project[];
  open: (project: Project, row: Page["threads"][number]) => void;
  restore: (projectId: string, threadId: string) => Promise<boolean>;
}) {
  const [selected, setSelected] = useState("");
  const project = projects.find((item) => item.id === selected);
  const [page, setPage] = useState<Page | null>(null);
  const [busy, setBusy] = useState(false);
  const [restoring, setRestoring] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const epoch = useRef(0);
  async function load(projectId: string, revision: number, offset = 0) {
    setBusy(true);
    setError("");
    try {
      const result = await window.cba.threads(
        projectId,
        offset,
        THREAD_PAGE_SIZE,
        true,
      );
      if (epoch.current === revision)
        setPage((old) =>
          offset ? appendThreadPages(old ?? undefined, result) : result,
        );
    } catch {
      if (epoch.current === revision)
        setError("未能读取所选工作区的归档，请重试。");
    } finally {
      if (epoch.current === revision) setBusy(false);
    }
  }
  useEffect(() => {
    const revision = ++epoch.current;
    setPage(null);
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
        // Archive mutations invalidate the original offset. Restart from the
        // first real page rather than accidentally skipping the next row.
        await load(projectId, revision);
        if (epoch.current === revision) setNotice("会话已恢复到项目列表。");
      } else if (epoch.current === revision) {
        setError("未能恢复这条会话。如果其他客户端仍在使用，请释放后重试。");
      }
    } finally {
      if (epoch.current === revision) setRestoring(null);
    }
  }
  return (
    <section
      className="cba-settings-area"
      aria-labelledby="cba-settings-archive"
      aria-busy={busy || !!restoring || undefined}
    >
      <h3 id="cba-settings-archive" className="cba-settings-sr">
        归档管理
      </h3>
      <p className="cba-settings-footnote">
        可以只读打开会话，或恢复到原项目继续。不会删除会话。
      </p>
      {!!projects.length && (
        <div className="cba-settings-archive-filter">
          <label htmlFor="settings-archive-project">工作区</label>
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
              setSelected(event.target.value);
            }}
          >
            <option value="">选择工作区…</option>
            {projects.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </select>
        </div>
      )}
      {!projects.length ? (
        <p className="cba-settings-footnote">未登记本机工作区。</p>
      ) : null}
      {busy && <p role="status">正在读取归档…</p>}
      {error && (
        <div className="cba-settings-error" role="alert">
          <p>{error}</p>
          {project && (
            <button
              type="button"
              className="cba-settings-secondary"
              disabled={busy || !!restoring}
              onClick={() => void load(project.id, epoch.current)}
            >
              重新读取
            </button>
          )}
        </div>
      )}
      {notice && <p role="status">{notice}</p>}
      {project &&
        page &&
        (!page.threads.length && !busy ? (
          <p className="cba-settings-footnote">此工作区没有已归档会话。</p>
        ) : (
          <ul
            className="cba-settings-archive-list"
            data-testid="settings-archive-list"
          >
            {page.threads.map((row) => (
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
                    className="cba-settings-secondary"
                    disabled={!!restoring}
                    onClick={() => open(project, row)}
                  >
                    打开
                  </button>
                  <button
                    type="button"
                    data-testid="settings-archive-restore"
                    className="cba-settings-secondary"
                    disabled={busy || !!restoring}
                    onClick={() => void restoreRow(project.id, row.id)}
                  >
                    {restoring === row.id ? "正在恢复…" : "恢复"}
                  </button>
                </div>
              </li>
            ))}
          </ul>
        ))}
      {project && page?.nextOffset != null && (
        <button
          type="button"
          data-testid="settings-archive-next"
          className="cba-settings-secondary"
          disabled={busy || !!restoring}
          onClick={() => void load(project.id, epoch.current, page.nextOffset!)}
        >
          加载更多
        </button>
      )}
    </section>
  );
}
