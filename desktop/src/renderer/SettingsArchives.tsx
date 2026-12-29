import {
  Button,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
} from "./ui";
import { tr, useI18n } from "./i18n";
import { useEffect, useRef, useState } from "react";
import type {
  ArchiveCursor,
  ArchivePage,
  ArchiveRow,
  Page,
  Project,
} from "../shared";
import { SettingsFilter } from "./SettingsFilter";

type Catalog = ArchivePage & { key: string; depth: number };
const archiveKey = ({ projectId, id }: { projectId: string; id: string }) =>
  projectId + ":" + id;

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
  useI18n();
  const [selected, setSelected] = useState("");
  const [query, setQuery] = useState("");
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [request, setRequest] = useState({ key: "", busy: true });
  const [readError, setReadError] = useState(false);
  const [actionError, setActionError] = useState("");
  const [notice, setNotice] = useState("");
  const [action, setAction] = useState<{ key: string; restoring: boolean }>();
  const input = useRef<HTMLInputElement>(null);
  const restoreFocus = useRef(false);
  const epoch = useRef(0);
  const mounted = useRef(false);
  const [reload, setReload] = useState(0);
  const reread = useRef<{ key: string; depth: number } | null>(null);
  const project = projects.find((item) => item.id === selected);
  const ids = project ? [project.id] : projects.map((item) => item.id).sort();
  const title = query.trim();
  const key = JSON.stringify([ids, title]);
  const current = catalog?.key === key ? catalog : null;
  const busy = request.key !== key || request.busy;
  const byId = new Map(projects.map((p) => [p.id, p]));
  const groups = new Map<Project, ArchiveRow[]>();
  for (const row of current?.rows ?? []) {
    const p = byId.get(row.projectId);
    if (!p) continue;
    // The catalog is newest first across projects. First occurrence orders
    // the groups by their newest match and keeps later pages in that order.
    if (!groups.has(p)) groups.set(p, []);
    groups.get(p)!.push(row);
  }

  async function read(
    revision: number,
    after: ArchiveCursor | null,
    depth: number,
    previous?: Catalog,
  ) {
    if (epoch.current !== revision) return;
    setRequest({ key, busy: true });
    setReadError(false);
    try {
      let page: ArchivePage = { rows: [], next: after, incomplete: false };
      let count = 0;
      const rows = previous?.rows.slice() ?? [];
      const seen = new Set(rows.map(archiveKey));
      while (ids.length > 0 && count < depth) {
        const next = await window.clew.archiveCatalog(ids, title, page.next);
        if (epoch.current !== revision) return;
        for (const row of next.rows) {
          const identity = archiveKey(row);
          if (seen.has(identity)) continue;
          seen.add(identity);
          rows.push(row);
        }
        page = { ...next, incomplete: page.incomplete || next.incomplete };
        count++;
        if (!page.next) break;
      }
      setCatalog({
        ...page,
        key,
        rows,
        incomplete: page.incomplete || !!previous?.incomplete,
        depth: count + (previous?.depth ?? 0),
      });
    } catch {
      if (epoch.current === revision) setReadError(true);
    } finally {
      if (epoch.current === revision) setRequest({ key, busy: false });
    }
  }

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    const revision = ++epoch.current;
    const depth = reread.current?.key === key ? reread.current.depth : 1;
    reread.current = null;
    setRequest({ key, busy: true });
    setReadError(false);
    const timer = setTimeout(
      () => void read(revision, null, depth),
      title ? 160 : 0,
    );
    return () => {
      clearTimeout(timer);
      epoch.current++;
    };
  }, [key, reload]);
  useEffect(() => {
    if (busy || action || !restoreFocus.current) return;
    restoreFocus.current = false;
    // A successful operation can remove the focused row. Never take focus
    // back from a user who already moved to the filter or other settings.
    if (document.activeElement === document.body) input.current?.focus();
  }, [busy, action]);

  function refresh(depth = 1) {
    epoch.current++;
    reread.current = { key, depth: Math.max(1, depth) };
    setReload((count) => count + 1);
  }

  async function changeArchive(row: ArchiveRow, restoring: boolean) {
    if (action) return;
    const identity = archiveKey(row);
    const depth = current?.depth ?? 1;
    setAction({ key: identity, restoring });
    setNotice("");
    setActionError("");
    restoreFocus.current = false;
    try {
      if (restoring) {
        if (!(await restore(row.projectId, row.id))) {
          if (mounted.current)
            setActionError(
              "未能恢复这条会话。如果其他客户端仍在使用，请释放后重试。",
            );
          return;
        }
        if (mounted.current) setNotice("会话已恢复到项目列表。");
      } else {
        const result = await window.clew.deleteArchivedThread(
          row.projectId,
          row.id,
        );
        if (!result.deleted) return;
        onDeleted?.(row.projectId, row.id);
        if (mounted.current)
          setNotice(
            result.cleanupWarning
              ? "会话已删除，但部分附属记录未能清理。不会恢复已删除的会话。"
              : "会话已永久删除。",
          );
      }
      if (!mounted.current) return;
      setCatalog((old) =>
        old
          ? {
              ...old,
              rows: old.rows.filter((item) => archiveKey(item) !== identity),
              next: null,
            }
          : old,
      );
      refresh(depth);
    } catch {
      if (mounted.current)
        setActionError(
          restoring
            ? "未能恢复这条会话，请重试。"
            : "未能删除。会话可能已恢复、正由另一客户端使用，或归档状态不可确认。请重新读取。",
        );
    } finally {
      if (mounted.current) {
        restoreFocus.current = true;
        setAction(undefined);
      }
    }
  }

  return (
    <section
      className="cba-settings-area cba-settings-archives @container/cba-settings-archives"
      aria-labelledby="cba-settings-archive"
      aria-busy={busy || !!action || undefined}
    >
      <h3 id="cba-settings-archive" className="cba-settings-sr sr-only">
        {tr("归档管理")}
      </h3>
      <div className="cba-settings-card cba-settings-group cba-settings-archive-panel">
        <div className="cba-settings-archive-toolbar grid min-w-0 grid-cols-[minmax(0,1fr)_minmax(114px,34%)] items-center gap-2 border-0 border-b border-solid border-subtle px-3 py-[11px] @max-[405px]/cba-settings-archives:grid-cols-1">
          <SettingsFilter
            id="settings-archive-search"
            label={tr("搜索归档标题")}
            placeholder={tr("搜索归档标题")}
            value={query}
            maxLength={256}
            disabled={!!action}
            onChange={setQuery}
            inputRef={input}
          />
          <label
            className="cba-settings-sr sr-only"
            htmlFor="settings-archive-project"
          >
            {tr("筛选工作区")}
          </label>
          <Select
            value={project ? `project:${project.id}` : "all"}
            disabled={!!action}
            onValueChange={(value) =>
              setSelected(value === "all" ? "" : value.slice("project:".length))
            }
          >
            <SelectTrigger
              id="settings-archive-project"
              className="cba-settings-select min-h-[34px] w-full"
              data-testid="settings-archive-project"
              data-value={project?.id ?? ""}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all" data-value="">
                {tr("所有工作区")}
              </SelectItem>
              {projects.map((item) => (
                <SelectItem
                  key={item.id}
                  value={`project:${item.id}`}
                  data-value={item.id}
                >
                  {item.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="cba-settings-archive-body grid min-w-0 gap-2 px-3 pt-2.5 pb-3">
          {busy && <p role="status">{tr("正在读取归档…")}</p>}
          {actionError && (
            <p className="cba-settings-error" role="alert">
              {tr(actionError)}
            </p>
          )}
          {!busy && (readError || current?.incomplete) && (
            <div className="cba-settings-error" role="alert">
              <p>
                {tr(
                  readError
                    ? "未能读取归档，请重试。"
                    : "部分归档无法读取，结果可能不完整。",
                )}
              </p>
              <Button
                type="button"
                className="cba-settings-secondary"
                disabled={!!action}
                onClick={() => refresh()}
              >
                {tr("重新读取")}
              </Button>
            </div>
          )}
          {notice && <p role="status">{tr(notice)}</p>}
          {!busy &&
            current &&
            !groups.size &&
            !readError &&
            !current.incomplete && (
              <p
                className="cba-settings-empty"
                role="status"
                data-testid="settings-archive-match"
              >
                {tr(
                  title
                    ? "没有匹配的归档标题。"
                    : project
                      ? "此工作区没有已归档会话。"
                      : "没有已归档会话。",
                )}
              </p>
            )}
          {groups.size > 0 && (
            <div
              className="cba-settings-archive-groups grid min-w-0 gap-3.5 [&_h4]:mt-0.5 [&_h4]:mb-2 [&_h4]:text-base [&_h4]:font-semibold [&_h4]:text-primary [&_h4]:wrap-anywhere"
              data-testid="settings-archive-list"
            >
              {[...groups].map(([p, rows]) => (
                <section
                  key={p.id}
                  aria-labelledby={"settings-archive-group-" + p.id}
                >
                  <h4 id={"settings-archive-group-" + p.id}>{p.name}</h4>
                  <ul className="cba-settings-archive-list m-0 grid list-none gap-2 p-0 [&_li]:grid [&_li]:min-w-0 [&_li]:grid-cols-[minmax(0,1fr)_auto] [&_li]:items-center [&_li]:gap-2.5 [&_li]:rounded-panel [&_li]:border [&_li]:border-solid [&_li]:border-subtle [&_li]:px-4 [&_li]:py-2 [&_strong]:block [&_strong]:text-base [&_strong]:font-[550] [&_strong]:wrap-anywhere [&_small]:block [&_small]:text-xs [&_small]:text-muted @max-[405px]/cba-settings-archives:[&_li]:grid-cols-1">
                    {rows.map((row) => (
                      <li key={row.id}>
                        <div>
                          <strong>{row.title || row.id}</strong>
                          {Number.isFinite(row.updatedAt) &&
                            row.updatedAt > 0 && (
                              <small>
                                <time
                                  title={tr("最近更新")}
                                  dateTime={new Date(
                                    row.updatedAt,
                                  ).toISOString()}
                                >
                                  {new Date(row.updatedAt).toLocaleString()}
                                </time>
                              </small>
                            )}
                        </div>
                        <div className="cba-settings-archive-actions flex items-center gap-[7px] [&_button.cba-settings-secondary]:min-h-7 [&_button.cba-settings-secondary]:rounded-lg [&_button.cba-settings-secondary]:border-transparent @max-[405px]/cba-settings-archives:flex-wrap">
                          <Button
                            type="button"
                            data-testid="settings-archive-open"
                            variant="ghost"
                            className="cba-settings-secondary cba-settings-archive-open bg-transparent hover:bg-surface"
                            disabled={!!action}
                            onClick={() => open(p, row)}
                          >
                            {tr("打开")}
                          </Button>
                          <Button
                            type="button"
                            data-testid="settings-archive-restore"
                            className="cba-settings-secondary"
                            disabled={busy || !!action}
                            onClick={() => void changeArchive(row, true)}
                          >
                            {action?.key === archiveKey(row) && action.restoring
                              ? tr("正在恢复…")
                              : tr("恢复")}
                          </Button>
                          <Button
                            type="button"
                            data-testid="settings-archive-delete"
                            className="cba-settings-secondary"
                            disabled={busy || !!action}
                            onClick={() => void changeArchive(row, false)}
                          >
                            {tr("永久删除…")}
                          </Button>
                        </div>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          )}
          {current?.next && (
            <Button
              type="button"
              data-testid="settings-archive-next"
              className="cba-settings-secondary"
              disabled={busy || !!action}
              onClick={() =>
                void read(++epoch.current, current.next, 1, current)
              }
            >
              {tr("加载更多")}
            </Button>
          )}
        </div>
      </div>
    </section>
  );
}
