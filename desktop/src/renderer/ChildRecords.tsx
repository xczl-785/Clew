import { useActivityText } from "./activity-copy";
import { useEffect, useMemo, useRef, useState } from "react";
import { Icon, Message } from "./parts";
import {
  Button,
  Input,
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
} from "./ui";
import { historyItem } from "./session";
import type { ChildCatalog, ChildRecord, ChildView } from "../shared";

const states: Record<string, string> = {
  creating: "创建中",
  running: "运行中",
  idle: "空闲",
  failed: "运行失败",
  closing: "正在关闭",
  restorable: "未加载 · 已保存",
  closed: "已关闭",
  legacy: "旧记录 · 状态未知",
  unavailable: "记录不可用",
};
type Result<T> = {
  value?: T;
  loading: boolean;
  error: boolean;
  refresh: () => void;
};
/** One read in flight per scope. Stale responses can never publish to another
 * parent/session or selection; background polls stop when the surface closes. */
function useRead<T>(
  key: string,
  fetch: () => Promise<T>,
  poll: boolean,
): Result<T> {
  const [state, set] = useState<{
    key: string;
    value?: T;
    loading: boolean;
    error: boolean;
  }>();
  const refresh = useRef(() => {}),
    readRef = useRef(fetch);
  readRef.current = fetch;
  useEffect(() => {
    let alive = true,
      busy = false,
      again = false;
    const read = async () => {
      if (!alive) return;
      if (busy) {
        again = true;
        return;
      }
      busy = true;
      set((old) => ({
        key,
        value: old?.key === key ? old.value : undefined,
        loading: true,
        error: false,
      }));
      try {
        const value = await readRef.current();
        if (alive) set({ key, value, loading: false, error: false });
      } catch {
        if (alive)
          set((old) => ({
            key,
            value: old?.key === key ? old.value : undefined,
            loading: false,
            error: true,
          }));
      } finally {
        busy = false;
        if (again) {
          again = false;
          void read();
        }
      }
    };
    refresh.current = () => void read();
    void read();
    const timer = poll
      ? setInterval(() => {
          if (!busy) void read();
        }, 1200)
      : undefined;
    return () => {
      alive = false;
      refresh.current = () => {};
      if (timer) clearInterval(timer);
    };
  }, [key, poll]);
  return {
    ...(state?.key === key ? state : { loading: true, error: false }),
    refresh: () => refresh.current(),
  };
}
export function useChildCatalog(
  pid: string | undefined,
  parent: string | undefined,
  revision: number,
  sessionId?: string,
  open = false,
): Result<ChildCatalog> {
  const key = JSON.stringify([pid, parent, sessionId]);
  const result = useRead<ChildCatalog>(
    key,
    async () => {
      if (!pid || !parent) return { items: [], truncated: false };
      if (sessionId)
        return (await window.clew.collaborationView(
          sessionId,
          parent,
        )) as ChildCatalog;
      return {
        ...(await window.clew.childAgents(pid, parent)),
        authority: "read_only_snapshot",
      };
    },
    !!(sessionId && open && pid && parent),
  );
  useEffect(() => {
    result.refresh();
  }, [revision]);
  return result;
}
function ReadState({
  error,
  stale,
  retry,
}: {
  error: boolean;
  stale: boolean;
  retry: () => void;
}) {
  const b = useActivityText();
  return (
    <div
      role={error ? "alert" : "status"}
      className="ext-notice ext-state m-0 rounded-[10px] border border-control bg-surface px-[13px] py-6 text-center text-sm text-muted"
    >
      <p>{error ? b("无法读取子代理记录。") : b("正在读取…")}</p>
      {stale && <p>{b("列出的是上次成功读取的记录。")}</p>}
      {error && (
        <Button
          type="button"
          className="link px-0 text-sm underline-offset-4 hover:underline"
          onClick={retry}
        >
          {b("重试")}
        </Button>
      )}
    </div>
  );
}
function Refresh({ action, busy }: { action: () => void; busy: boolean }) {
  const b = useActivityText();
  return (
    <Button
      type="button"
      className="ext-refresh min-h-[31px] gap-[5px] px-2 py-1 text-xs text-muted hover:text-primary"
      onClick={action}
      disabled={busy}
    >
      <Icon n="refresh" size={14} />
      {b("刷新")}
    </Button>
  );
}
function ChildLog({
  pid,
  parent,
  sessionId,
  child,
  back,
}: {
  pid: string;
  parent: string;
  sessionId?: string;
  child: ChildRecord;
  back: () => void;
}) {
  const b = useActivityText();
  const [pages, setPages] = useState<number[]>([]),
    before = pages.at(-1),
    backRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    backRef.current?.focus({ preventScroll: true });
  }, []);
  const res = useRead<ChildView>(
    JSON.stringify([pid, parent, sessionId, child.id, before]),
    async () =>
      sessionId
        ? ((await window.clew.collaborationView(
            sessionId,
            parent,
            child.id,
            before,
          )) as ChildView)
        : await window.clew.childHistory(pid, parent, child.id, before, 16),
    !!sessionId && before === undefined,
  );
  const current = res.value?.child ?? child;
  return (
    <div className="ext-body ext-surface grid min-w-0 gap-3 overflow-visible">
      <div className="ext-toolbar ext-child-toolbar flex items-center justify-between gap-2.5">
        <Button
          type="button"
          ref={backRef}
          className="ext-back min-h-[31px] gap-[5px] px-2 py-1 text-xs text-muted hover:text-primary"
          onClick={back}
        >
          <Icon n="back" size={14} />
          {b("返回列表")}
        </Button>
        <Refresh action={res.refresh} busy={res.loading} />
      </div>
      <h3 className="ext-detail-title m-0 text-[15px] font-[650] wrap-anywhere">
        {current.name}
      </h3>
      <p className="ext-notice m-0 text-sm text-muted wrap-anywhere">
        {b(states[current.state] ?? current.state)}
        {current.model ? " · " + current.model : ""}
      </p>
      <p className="ext-notice m-0 text-sm text-muted wrap-anywhere">
        {sessionId
          ? b("来自当前父会话，只显示已提交活动，不代表业务已完成。")
          : b("已保存的只读快照，不代表子代理正在运行。")}
      </p>
      {current.reason && (
        <p className="ext-notice ext-warning m-0 rounded-lg border border-warn-edge bg-warn-tint px-3 py-2.5 text-sm text-warn wrap-anywhere">
          {b("诊断：")}
          {current.reason}
        </p>
      )}
      {current.task && (
        <Disclosure className="activity rounded-control border border-subtle">
          <DisclosureTrigger>{b("初始任务")}</DisclosureTrigger>
          <DisclosureContent>
            <pre className="m-0 whitespace-pre-wrap font-mono text-xs wrap-anywhere">
              {current.task}
            </pre>
          </DisclosureContent>
        </Disclosure>
      )}
      {(res.error || !res.value) && (
        <ReadState error={res.error} stale={!!res.value} retry={res.refresh} />
      )}
      {res.value && (
        <>
          <ol className="ext-log m-0 list-none p-0 [&>li]:border-t [&>li]:border-control [&>li]:py-2.5 [&>li:first-child]:border-t-0 [&_pre]:mt-[3px] [&_pre]:whitespace-pre-wrap [&_pre]:wrap-anywhere [&_pre]:font-sans [&_pre]:text-sm [&_pre]:leading-[1.55] [&_small]:text-muted [&_small]:tracking-[0.03em]">
            {res.value.entries.map((row) => {
              const item = historyItem(row);
              return item ? (
                <li key={item.id} data-role={item.kind}>
                  <Message item={item} />
                </li>
              ) : null;
            })}
          </ol>
          {!res.value.entries.length && (
            <p className="ext-notice m-0 text-sm text-muted wrap-anywhere">
              {b("没有已保存的消息。")}
            </p>
          )}
          {res.value.compatibilityWarning && (
            <p role="status" className="m-0 text-sm text-warn">
              {b("已跳过部分新版或损坏的历史记录，原始记录仍保留。")}
            </p>
          )}
          {res.value.partialTail && (
            <p className="ext-notice ext-warning m-0 rounded-lg border border-warn-edge bg-warn-tint px-3 py-2.5 text-sm text-warn wrap-anywhere">
              {b("末尾有未完成记录，未将其显示为完成。")}
            </p>
          )}
          {(res.value.before !== null || pages.length > 0) && (
            <div className="ext-pagination flex items-center justify-between gap-2.5 border-t border-control pt-1.5 [&>button]:min-h-[30px]">
              <Button
                type="button"
                disabled={res.value.before === null}
                onClick={() =>
                  res.value?.before != null &&
                  setPages([...pages, res.value.before])
                }
              >
                {b("较早记录")}
              </Button>
              <Button
                type="button"
                disabled={!pages.length}
                onClick={() => setPages(pages.slice(0, -1))}
              >
                {b("较新记录")}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
export function ChildRecords({
  pid,
  parent,
  sessionId,
  catalog,
  close,
}: {
  pid: string;
  parent: string;
  sessionId?: string;
  catalog: Result<ChildCatalog>;
  close: () => void;
}) {
  const b = useActivityText();
  const origin = useRef(document.activeElement as HTMLElement | null);
  const [child, select] = useState<ChildRecord | null>(null),
    [q, query] = useState("");
  const rows = catalog.value?.items ?? [],
    needle = q.trim().toLocaleLowerCase();
  const filtered = rows.filter((row) =>
    (row.name + " " + row.id + " " + (row.task ?? "") + " " + (row.model ?? ""))
      .toLocaleLowerCase()
      .includes(needle),
  );
  const duplicated = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of rows) counts.set(r.name, (counts.get(r.name) ?? 0) + 1);
    return counts;
  }, [rows]);
  const refs = useRef(new Map<string, HTMLButtonElement>()),
    returnFocus = useRef("");
  const back = () => {
    if (child) returnFocus.current = child.id;
    select(null);
  };
  useEffect(() => {
    if (!child && returnFocus.current) {
      refs.current.get(returnFocus.current)?.focus();
      returnFocus.current = "";
    }
  }, [child]);
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent
        className="max-w-[820px]"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (origin.current?.isConnected)
            origin.current.focus({ preventScroll: true });
        }}
        onEscapeKeyDown={(event) => {
          if (child) {
            event.preventDefault();
            back();
          }
        }}
        closeLabel={b("关闭")}
      >
        <DialogTitle>{b("子代理")}</DialogTitle>
        <DialogDescription>
          {b("仅查看当前父会话的直接子代理；查看不会启动或恢复执行。")}
        </DialogDescription>
        {child ? (
          <ChildLog
            key={JSON.stringify([sessionId, child.id])}
            pid={pid}
            parent={parent}
            sessionId={sessionId}
            child={child}
            back={back}
          />
        ) : (
          <div className="ext-body ext-surface grid min-w-0 gap-3 overflow-visible">
            <div className="ext-toolbar flex min-w-0 items-center justify-between gap-2.5 [&>label]:min-w-0 [&>label]:flex-1 [&_strong]:wrap-anywhere">
              <label className="search-box m-0 flex min-h-[34px] min-w-0 items-center gap-2 rounded-control border border-control bg-surface px-2 [&>input]:min-w-0 [&>input]:border-0 [&>input]:bg-transparent [&>input]:px-0">
                <Icon n="search" size={16} />
                <Input
                  data-dialog-focus
                  aria-label={b("查找子代理")}
                  placeholder={b("查找名称、任务或 ID")}
                  value={q}
                  onChange={(e) => query(e.target.value)}
                />
              </label>
              <Refresh action={catalog.refresh} busy={catalog.loading} />
            </div>
            <p className="ext-notice m-0 text-sm text-muted wrap-anywhere">
              {catalog.value?.authority === "parent_runtime_view"
                ? b("当前父会话的驻留状态与已保存记录")
                : b("已保存的只读记录，未连接运行态")}
            </p>
            {(catalog.error || !catalog.value) && (
              <ReadState
                error={catalog.error}
                stale={!!catalog.value}
                retry={catalog.refresh}
              />
            )}
            {catalog.value?.truncated && (
              <p className="ext-notice ext-warning m-0 rounded-lg border border-warn-edge bg-warn-tint px-3 py-2.5 text-sm text-warn wrap-anywhere">
                {b("仅显示前 256 条记录。")}
              </p>
            )}
            <ul className="ext-list ext-agents m-0 list-none p-0 [&>li]:border-t [&>li]:border-control [&>li]:py-[3px] [&>li:first-child]:border-t-0">
              {filtered.map((c) => (
                <li key={c.id}>
                  <Button
                    type="button"
                    className="ext-child flex h-auto w-full min-w-0 items-center justify-between gap-2.5 whitespace-normal rounded-lg bg-surface px-2.5 py-2 text-start text-primary hover:bg-hover [&_strong]:wrap-anywhere [&_small]:block [&_small]:text-xs [&_small]:font-normal [&_small]:text-muted"
                    ref={(el) => {
                      if (el) refs.current.set(c.id, el);
                      else refs.current.delete(c.id);
                    }}
                    onClick={() => select(c)}
                  >
                    <span className="ext-child-copy min-w-0 wrap-anywhere">
                      <strong>{c.name}</strong>
                      {(duplicated.get(c.name) ?? 0) > 1 && (
                        <small title={c.id}>
                          {b("记录 ")}
                          {c.id}
                        </small>
                      )}
                      <small>
                        {b(states[c.state] ?? c.state)}
                        {c.model ? " · " + c.model : ""}
                      </small>
                      {c.task && <small>{c.task.slice(0, 180)}</small>}
                      {c.reason && (
                        <small>
                          {b("记录诊断：")}
                          {c.reason}
                        </small>
                      )}
                    </span>
                    <Icon n="right" size={14} />
                  </Button>
                </li>
              ))}
            </ul>
            {!filtered.length && !catalog.loading && !catalog.error && (
              <p className="ext-notice ext-state m-0 rounded-[10px] border border-control bg-surface px-[13px] py-6 text-center text-sm text-muted">
                {rows.length
                  ? b("没有匹配的子代理。")
                  : b("此会话没有保存子代理记录。")}
              </p>
            )}
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
