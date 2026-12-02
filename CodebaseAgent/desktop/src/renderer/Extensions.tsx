import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Dialog, Icon } from "./parts";
import type { History } from "../shared";
import "./extensions.css";
import { tr, useI18n } from "./i18n";

type Skill = {
  name: string;
  description: string;
  source: string;
  enabled: boolean;
  implicit: boolean;
};
type Child = { id: string; name: string; state: string; model: string | null };
type Catalog = { items: Skill[]; complete: boolean; diagnosticCount: number };
type Agents = { items: Child[]; truncated: boolean };
type Load<T> = { value: T } | { loading: true } | { error: true };
const sources: Record<string, string> = {
  system: "系统内置",
  application: "应用",
  project: "项目",
  user: "用户",
  extra: "额外目录",
};
export const skillSourceLabel = (source: string) =>
  Object.hasOwn(sources, source) ? tr(sources[source]!) : source;
const states: Record<string, string> = {
  restorable: "已保存 · 可恢复",
  closed: "已关闭",
  legacy: "历史记录",
  unavailable: "记录不可用",
};
function useLoad<T>(
  fetch: () => Promise<T>,
  deps: (string | number)[],
): Load<T> {
  const key = JSON.stringify(deps);
  const [s, set] = useState<{ key: string; result: Load<T> }>();
  useEffect(() => {
    let current = true;
    fetch().then(
      (value) => {
        if (current) set({ key, result: { value } });
      },
      () => {
        if (current) set({ key, result: { error: true } });
      },
    );
    return () => {
      current = false;
    };
  }, [key]);
  return s?.key === key ? s.result : { loading: true };
}
function Pending({
  error,
  retry,
  topic,
  stale,
}: {
  error: boolean;
  retry: () => void;
  topic: string;
  stale?: boolean;
}) {
  const t = useI18n();
  return error ? (
    <div role="alert" className="ext-notice ext-state ext-error">
      <p>
        {t(
          `无法读取${topic}。`,
          `Could not load ${tr(topic)}.`,
          `無法讀取${tr(topic)}。`,
        )}
      </p>
      {stale && <p>{tr("列出的是上次成功读取的记录。")}</p>}
      <button className="link" type="button" onClick={retry}>
        {tr("重试")}
      </button>
    </div>
  ) : (
    <p className="ext-notice ext-state" role="status">
      {t(`正在读取${topic}…`, `Loading ${tr(topic)}…`, `正在讀取${tr(topic)}…`)}
    </p>
  );
}
function Refresh({ busy, action }: { busy: boolean; action: () => void }) {
  useI18n();
  return (
    <button
      type="button"
      className="ext-refresh"
      disabled={busy}
      onClick={action}
    >
      <Icon n="refresh" size={14} />
      {tr("刷新")}
    </button>
  );
}
function Skills({
  pid,
  insert,
}: {
  pid: string;
  insert?: (text: string) => boolean;
}) {
  const [epoch, refresh] = useState(0),
    [q, query] = useState(""),
    [insertProblem, setInsertProblem] = useState(false);
  const retry = () => refresh((n) => n + 1),
    res = useLoad<Catalog>(() => window.cba.skills(pid), [pid, epoch]);
  const data = "value" in res ? res.value : null,
    needle = q.trim().toLocaleLowerCase(),
    rows =
      data?.items.filter((s) =>
        (s.name + " " + s.description).toLocaleLowerCase().includes(needle),
      ) ?? [];
  // Use the full result, not the search subset. A projected 180-character
  // name may have been truncated by desktop-data, so it cannot be inserted.
  const nameCounts = new Map<string, number>();
  if (data?.complete && data.diagnosticCount === 0)
    for (const skill of data.items)
      nameCounts.set(skill.name, (nameCounts.get(skill.name) ?? 0) + 1);
  const canInsert = (skill: Skill) =>
    !!insert &&
    skill.enabled &&
    skill.name.length < 180 &&
    skill.name === skill.name.trim() &&
    /^[A-Za-z][A-Za-z0-9_-]*$/.test(skill.name) &&
    nameCounts.get(skill.name) === 1;
  return (
    <div className="ext-body ext-surface">
      <div className="ext-toolbar">
        <label className="search-box">
          <Icon n="search" size={16} />
          <input
            data-dialog-focus
            placeholder="查找技能"
            aria-label="查找技能"
            value={q}
            onChange={(e) => query(e.target.value)}
          />
        </label>
        <Refresh busy={"loading" in res} action={retry} />
      </div>
      {insertProblem && (
        <p className="ext-notice ext-state" role="status">
          草稿已变化，请重新打开技能目录后再插入。
        </p>
      )}
      {!data ? (
        <Pending error={"error" in res} retry={retry} topic="技能" />
      ) : (
        <>
          {(!data.complete || data.diagnosticCount > 0) && (
            <p className="ext-notice ext-warning">
              部分技能无法读取
              {data.diagnosticCount > 0
                ? "（" + data.diagnosticCount + " 条诊断）"
                : ""}
              。
            </p>
          )}
          {rows.length === 0 ? (
            <p className="ext-notice ext-state">
              {data.items.length
                ? "没有匹配的技能。"
                : "没有发现已配置的技能。"}
            </p>
          ) : (
            <ul className="ext-list">
              {rows.map((s, i) => (
                <li key={i}>
                  <div className="ext-item">
                    <strong>{s.name}</strong>
                    <div className="ext-tags">
                      <span>{skillSourceLabel(s.source)}</span>
                      <span>
                        {!s.enabled
                          ? "已禁用"
                          : s.implicit
                            ? "允许自动使用"
                            : "仅显式调用"}
                      </span>
                      {canInsert(s) && (
                        <button
                          className="link ext-skill-insert"
                          type="button"
                          aria-label={"插入 $" + s.name}
                          onClick={() =>
                            setInsertProblem(!insert?.("$" + s.name))
                          }
                        >
                          插入
                        </button>
                      )}
                    </div>
                  </div>
                  {s.description && <p>{s.description}</p>}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
function ChildLog({
  pid,
  parent,
  child,
  back,
}: {
  pid: string;
  parent: string;
  child: Child & { viewIdentity?: string };
  back: () => void;
}) {
  const backRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    backRef.current?.focus({ preventScroll: true });
  }, []);
  const [step, move] = useState<number[]>([]),
    [epoch, refresh] = useState(0),
    retry = () => refresh((n) => n + 1);
  const before = step.at(-1);
  const res = useLoad<History>(
    () => window.cba.childHistory(pid, parent, child.id, before, 16),
    [pid, parent, child.id, before ?? -1, epoch],
  );
  return (
    <div className="ext-body ext-surface">
      <div className="ext-toolbar ext-child-toolbar">
        <button type="button" className="ext-back" ref={backRef} onClick={back}>
          <Icon n="back" size={14} />
          返回列表
        </button>
        <Refresh busy={"loading" in res} action={retry} />
      </div>
      <h3 className="ext-detail-title">
        {child.name}
        {child.viewIdentity && " · 记录 " + child.viewIdentity}
      </h3>
      {!("value" in res) ? (
        <Pending error={"error" in res} retry={retry} topic="子代理详情" />
      ) : (
        <>
          <ol className="ext-log">
            {res.value.entries.map((e) => (
              <li key={e.id} data-role={e.kind}>
                <small>
                  {
                    {
                      user: "用户",
                      assistant: "助手",
                      tool: "工具",
                      status: "状态",
                    }[e.kind]
                  }
                </small>
                <pre>{e.text}</pre>
              </li>
            ))}
          </ol>
          {!res.value.entries.length && (
            <p className="ext-notice ext-state">这条记录没有已保存的消息。</p>
          )}
          {(res.value.before !== null || step.length > 0) && (
            <div className="ext-pagination">
              <button
                type="button"
                disabled={res.value.before === null}
                onClick={() => {
                  if (res.value.before !== null)
                    move([...step, res.value.before]);
                }}
              >
                较早记录
              </button>
              <button
                type="button"
                disabled={!step.length}
                onClick={() => move(step.slice(0, -1))}
              >
                较新记录
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
type ChildCatalog = {
  value?: Agents;
  loading: boolean;
  error: boolean;
};
const unread: ChildCatalog = { loading: true, error: false };

/** Scoped saved records, not a live scheduler. Never probe a blank draft.
 * A real collaboration fact can invalidate an in-flight read once; do not
 * accumulate a query per stream frame or let an old parent update this one. */
export function useChildCatalog(
  pid: string | undefined,
  parent: string | undefined,
  revision: number,
): ChildCatalog & { refresh: () => void } {
  const [view, save] = useState<{
    pid: string;
    parent: string;
    catalog: ChildCatalog;
  }>();
  const query = useRef<() => void>(() => {});

  useEffect(() => {
    if (!pid || !parent) return;
    let open = true,
      reading = false,
      again = false;
    const publish = (update: (old?: Agents) => ChildCatalog) => {
      if (open)
        save((last) => ({
          pid,
          parent,
          catalog: update(
            last?.pid === pid && last.parent === parent
              ? last.catalog.value
              : undefined,
          ),
        }));
    };
    const read = async () => {
      if (!open) return;
      if (reading) {
        again = true;
        return;
      }
      reading = true;
      publish((value) => ({ value, loading: true, error: false }));
      try {
        const value = await window.cba.childAgents(pid, parent);
        publish(() => ({ value, loading: false, error: false }));
      } catch {
        publish((value) => ({ value, loading: false, error: true }));
      } finally {
        reading = false;
        if (again) {
          again = false;
          void read();
        }
      }
    };
    query.current = () => void read();
    return () => {
      open = false;
      query.current = () => {};
    };
  }, [pid, parent]);
  useEffect(() => {
    query.current();
  }, [pid, parent, revision]);

  const current =
    view?.pid === pid && view?.parent === parent ? view?.catalog : undefined;
  return { ...(current ?? unread), refresh: () => query.current() };
}

/** Disambiguate display only; every request still uses the unmodified ID. */
function duplicateChildLabels(rows: Child[]) {
  const groups = new Map<string, Child[]>(),
    labels = new Map<string, string>();
  for (const row of rows) {
    const group = groups.get(row.name);
    if (group) group.push(row);
    else groups.set(row.name, [row]);
  }
  for (const group of groups.values()) {
    if (group.length < 2) continue;
    const suffixes = new Set<string>(),
      collisions = new Set<string>();
    for (const row of group) {
      const suffix = row.id.slice(-8);
      if (suffixes.has(suffix)) collisions.add(suffix);
      suffixes.add(suffix);
    }
    for (const row of group) {
      const suffix = row.id.slice(-8);
      labels.set(
        row.id,
        row.id.length > 8 && !collisions.has(suffix) ? "…" + suffix : row.id,
      );
    }
  }
  return labels;
}

export function ChildRecords({
  pid,
  parent,
  catalog,
  close,
}: {
  pid: string;
  parent: string;
  catalog: ReturnType<typeof useChildCatalog>;
  close: () => void;
}) {
  const [child, select] = useState<(Child & { viewIdentity?: string }) | null>(
    null,
  );
  const labels = useMemo(
    () => duplicateChildLabels(catalog.value?.items ?? []),
    [catalog.value],
  );
  const rowRefs = useRef(new Map<string, HTMLButtonElement>());
  const returnFocus = useRef("");
  const back = () => {
    if (child) returnFocus.current = child.id;
    select(null);
  };
  useEffect(() => {
    if (!child && returnFocus.current) {
      rowRefs.current.get(returnFocus.current)?.focus();
      returnFocus.current = "";
    }
  }, [child]);
  return (
    <Dialog
      label="子代理"
      size="wide"
      close={close}
      onEscape={child ? back : undefined}
      description="浏览当前会话保存的子代理记录。"
    >
      {child ? (
        <ChildLog
          key={child.id}
          pid={pid}
          parent={parent}
          child={child}
          back={back}
        />
      ) : (
        <div className="ext-body ext-surface">
          <div className="ext-toolbar">
            <span>已保存的记录</span>
            <Refresh busy={catalog.loading} action={catalog.refresh} />
          </div>
          {(catalog.error || !catalog.value) && (
            <Pending
              error={catalog.error}
              retry={catalog.refresh}
              topic="子代理记录"
              stale={!!catalog.value?.items.length}
            />
          )}
          {catalog.value && (
            <>
              {catalog.value.truncated && (
                <p className="ext-notice ext-warning">仅显示前 256 条记录。</p>
              )}
              {catalog.value.items.length ? (
                <ul className="ext-list ext-agents">
                  {catalog.value.items.map((c) => (
                    <li key={c.id}>
                      <button
                        type="button"
                        className="ext-child"
                        ref={(el) => {
                          if (el) rowRefs.current.set(c.id, el);
                          else rowRefs.current.delete(c.id);
                        }}
                        disabled={c.state === "unavailable"}
                        onClick={() =>
                          select({ ...c, viewIdentity: labels.get(c.id) })
                        }
                      >
                        <span className="ext-child-copy">
                          <strong>{c.name}</strong>
                          {labels.has(c.id) && (
                            <small>记录 {labels.get(c.id)}</small>
                          )}
                          <small>
                            {states[c.state] ?? c.state}
                            {c.model ? " · " + c.model : ""}
                          </small>
                        </span>
                        <Icon n="right" size={14} />
                      </button>
                    </li>
                  ))}
                </ul>
              ) : !catalog.loading && !catalog.error ? (
                <p className="ext-notice ext-state">
                  此会话没有保存子代理记录。
                </p>
              ) : null}
            </>
          )}
        </div>
      )}
    </Dialog>
  );
}
export function SkillsCatalog({
  projectId,
  close,
  insert,
}: {
  projectId: string;
  close: () => void;
  insert?: (text: string) => boolean;
}) {
  useI18n();
  return (
    <Dialog
      label={tr("技能")}
      size="wide"
      close={close}
      description={
        insert
          ? tr("查看当前项目的技能。插入只将 $名称 放入草稿，不会发送。")
          : tr("查看当前项目发现的技能及其启用状态。")
      }
    >
      <Skills key={projectId} pid={projectId} insert={insert} />
    </Dialog>
  );
}
/** Path-only presentation, not a blob attachment. The subsequent tool read still needs authorization. */
export function formatReference(path: string): string {
  if (
    !path ||
    /[\u0000-\u001f\u007f]/u.test(path) ||
    /^(?:\/|\\\\|[a-z]:[\\/])/iu.test(path) ||
    path.split(/[\\/]/u).some((p) => p === ".." || p === ".git")
  )
    throw new Error("不是项目内的可引用路径");
  return /[\s"\\]/u.test(path) ? JSON.stringify(path) : path;
}
type FileHit = { path: string; isDirectory: boolean };
type QueryResult = { status: string; items: FileHit[] };
type InputRef = { current: HTMLTextAreaElement | null };
/** Existing TUI semantics: a single whitespace-delimited @ token at the cursor. */
function tokenAt(text: string, caret: number) {
  const left = text.slice(0, caret).match(/(?:^|\s)(@[^\s]*)$/u);
  if (!left) return null;
  const start = caret - left[1].length,
    tail = text.slice(caret).match(/^\S*/u)?.[0] ?? "";
  return { start, end: caret + tail.length, query: left[1].slice(1) };
}
export function InlineReferences({
  projectId,
  sessionId,
  inputRef,
  draft,
  onChange,
}: {
  projectId: string;
  sessionId?: string;
  inputRef: InputRef;
  draft: string;
  onChange: (text: string, edit?: { start: number; end: number }) => void;
}) {
  const listId = useId();
  const list = useRef<HTMLUListElement>(null);
  const [caret, setCaret] = useState(0),
    [focused, focus] = useState(false),
    [dismissed, dismiss] = useState(""),
    [include, includeIgnored] = useState(false),
    [selection, setSelection] = useState(0);
  const [out, setOut] = useState<{ key: string; res: QueryResult }>({
    key: "",
    res: { status: "empty", items: [] },
  });
  const t = tokenAt(draft, caret),
    signature = t
      ? [projectId, sessionId ?? "", t.start, t.end, t.query].join(":")
      : "";
  const query = t?.query ?? "",
    show = !!t && focused && signature !== dismissed,
    requestKey = signature + (include ? ":all" : ":skip");
  const res = !query
      ? { status: "empty", items: [] }
      : out.key === requestKey
        ? out.res
        : { status: "searching", items: [] },
    idx = Math.min(selection, res.items.length - 1);
  const hasOptions = show && res.items.length > 0;
  const optionId = hasOptions && idx >= 0 ? listId + "-" + idx : "";
  useEffect(() => {
    const el = inputRef.current;
    if (!el || !hasOptions) return;
    el.setAttribute("aria-autocomplete", "list");
    el.setAttribute("aria-controls", listId);
    if (optionId) el.setAttribute("aria-activedescendant", optionId);
    return () => {
      el.removeAttribute("aria-autocomplete");
      el.removeAttribute("aria-controls");
      el.removeAttribute("aria-activedescendant");
    };
  }, [inputRef, hasOptions, listId, optionId]);
  useEffect(() => {
    const box = list.current;
    const option = optionId && document.getElementById(optionId);
    if (!box || !option) return;
    const outer = box.getBoundingClientRect(),
      inner = option.getBoundingClientRect();
    if (inner.top < outer.top) box.scrollTop -= outer.top - inner.top;
    else if (inner.bottom > outer.bottom)
      box.scrollTop += inner.bottom - outer.bottom;
  }, [optionId, out]);
  useEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    const sync = () => {
      setCaret(el.selectionStart);
      focus(
        document.activeElement === el && el.selectionStart === el.selectionEnd,
      );
    };
    sync();
    for (const ev of ["input", "click", "select", "keyup", "focus", "blur"])
      el.addEventListener(ev, sync);
    document.addEventListener("selectionchange", sync);
    return () => {
      for (const ev of ["input", "click", "select", "keyup", "focus", "blur"])
        el.removeEventListener(ev, sync);
      document.removeEventListener("selectionchange", sync);
    };
  }, [inputRef]);
  useEffect(() => {
    if (!show) {
      includeIgnored(false);
      return;
    }
    setSelection(0);
  }, [requestKey, show]);
  useEffect(() => {
    if (!focused || !t) dismiss("");
  }, [focused, !!t]);
  useEffect(() => {
    const search = (q: string, ignored?: boolean) =>
      sessionId
        ? window.cba.fileCandidates(sessionId, q, ignored)
        : window.cba.projectFileCandidates(projectId, q, ignored);
    if (!show || !query) {
      void Promise.resolve()
        .then(() => search(""))
        .catch(() => {});
      setOut({ key: "", res: { status: "empty", items: [] } });
      return;
    }
    let alive = true,
      timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      try {
        const data = await search(query, include);
        if (!alive) return;
        setOut({ key: requestKey, res: data });
        if (data.status === "searching" || data.status === "deferred")
          timer = setTimeout(refresh, data.status === "searching" ? 110 : 750);
      } catch {
        if (alive)
          setOut({ key: requestKey, res: { status: "failed", items: [] } });
      }
    };
    if ([...query].length > 256) {
      setOut({ key: requestKey, res: { status: "limited", items: [] } });
      return;
    }
    timer = setTimeout(refresh, 90);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [projectId, sessionId, show, query, include, requestKey]);
  useEffect(
    () => () => {
      if (sessionId)
        void window.cba.fileCandidates(sessionId, "").catch(() => {});
      else if (window.cba.projectFileCandidates)
        void window.cba.projectFileCandidates(projectId, "").catch(() => {});
    },
    [projectId, sessionId],
  );
  const pick = (row: FileHit) => {
    const el = inputRef.current;
    if (
      !el ||
      !t ||
      el.value !== draft ||
      el.selectionStart !== caret ||
      el.selectionEnd !== caret
    )
      return;
    const fragment = formatReference(row.path),
      endSpace =
        t.end === draft.length || !/^\s/u.test(draft.slice(t.end)) ? " " : "",
      next = t.start + fragment.length + endSpace.length;
    onChange(
      draft.slice(0, t.start) + fragment + endSpace + draft.slice(t.end),
      { start: t.start, end: t.end },
    );
    dismiss(signature);
    requestAnimationFrame(() => {
      if (el.isConnected) {
        el.focus();
        el.setSelectionRange(next, next);
      }
    });
  };
  useEffect(() => {
    const el = inputRef.current;
    if (!el || !show) return;
    const pressed = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        dismiss(signature);
        return;
      }
      if (e.key === "F9" && query) {
        e.preventDefault();
        e.stopImmediatePropagation();
        includeIgnored((b) => !b);
        return;
      }
      if (!res.items.length) return;
      let n = 0;
      if (e.key === "ArrowDown" || (e.ctrlKey && e.key === "n")) n = 1;
      else if (e.key === "ArrowUp" || (e.ctrlKey && e.key === "p")) n = -1;
      if (n) {
        e.preventDefault();
        e.stopImmediatePropagation();
        setSelection(
          (Math.max(0, idx) + n + res.items.length) % res.items.length,
        );
      } else if (
        (e.key === "Enter" || e.key === "Tab") &&
        !e.altKey &&
        !e.metaKey &&
        !e.shiftKey &&
        !e.ctrlKey
      ) {
        e.preventDefault();
        e.stopImmediatePropagation();
        pick(res.items[Math.max(0, idx)]);
      }
    };
    el.addEventListener("keydown", pressed, true);
    return () => el.removeEventListener("keydown", pressed, true);
  }, [inputRef, show, signature, query, draft, res, idx]);
  if (!show) return null;
  const note = (
    {
      empty: "输入文件名或相对路径开始搜索。",
      searching: "正在查找路径…",
      deferred: "正在处理会话，稍后查找。",
      failed: "路径查找失败，可改用文件按钮。",
      limited: "结果范围受限。",
      restricted: "当前权限不允许搜索项目路径。",
      ready: res.items.length ? "" : "没有匹配的路径。",
    } as Record<string, string>
  )[res.status];
  return (
    <div className="ext-completion ext-candidate-card">
      <div className="ext-toolbar">
        <small>项目路径</small>
        {query && (
          <button
            type="button"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => includeIgnored((b) => !b)}
            aria-pressed={include}
            title="包含忽略项（F9）"
          >
            包含忽略项
          </button>
        )}
      </div>
      {note && (
        <div role="status" className="ext-notice">
          {note}
        </div>
      )}
      {hasOptions && (
        <ul role="listbox" id={listId} ref={list} aria-label="项目路径候选">
          {res.items.map((r, i) => {
            // Rust supplies slash-separated paths relative to this project.
            const split = r.path.lastIndexOf("/");
            return (
              <li
                key={r.path}
                role="option"
                className="ext-candidate-option"
                id={listId + "-" + i}
                aria-label={r.path}
                aria-selected={i === idx}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(r)}
              >
                <Icon n={r.isDirectory ? "folder" : "file"} size={14} />
                <span className="ext-candidate-copy">
                  <strong>{r.path.slice(split + 1)}</strong>
                  {split >= 0 && <small>{r.path.slice(0, split)}</small>}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
