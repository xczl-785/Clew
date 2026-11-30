import { useEffect, useState } from "react";
import { Dialog, Icon } from "./parts";
import type { History } from "../shared";
import "./extensions.css";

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
  application: "应用",
  project: "项目",
  user: "用户",
  extra: "额外目录",
};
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
  const [s, set] = useState<Load<T>>({ loading: true });
  useEffect(() => {
    let current = true;
    set({ loading: true });
    fetch().then(
      (value) => {
        if (current) set({ value });
      },
      () => {
        if (current) set({ error: true });
      },
    );
    return () => {
      current = false;
    };
  }, deps);
  return s;
}
function Pending({ error, retry }: { error: boolean; retry: () => void }) {
  return error ? (
    <div role="alert" className="ext-notice">
      无法读取当前项目的记录。
      <button className="link" onClick={retry}>
        重试
      </button>
    </div>
  ) : (
    <p className="ext-notice" role="status">
      正在读取…
    </p>
  );
}
function Skills({ pid }: { pid: string }) {
  const [epoch, refresh] = useState(0),
    [q, query] = useState("");
  const retry = () => refresh((n) => n + 1),
    res = useLoad<Catalog>(() => window.cba.skills(pid), [pid, epoch]);
  if (!("value" in res))
    return <Pending error={"error" in res} retry={retry} />;
  const data = res.value,
    needle = q.trim().toLocaleLowerCase(),
    rows = data.items.filter((s) =>
      (s.name + " " + s.description).toLocaleLowerCase().includes(needle),
    );
  return (
    <div className="ext-body">
      <div className="ext-toolbar">
        <label className="search-box">
          <Icon n="search" />
          <input
            autoFocus
            placeholder="查找技能"
            aria-label="查找技能"
            value={q}
            onChange={(e) => query(e.target.value)}
          />
        </label>
        <button onClick={retry}>刷新</button>
      </div>
      {(!data.complete || data.diagnosticCount > 0) && (
        <p className="ext-notice">
          部分技能无法读取
          {data.diagnosticCount > 0
            ? "（" + data.diagnosticCount + " 条诊断）"
            : ""}
          。
        </p>
      )}
      {rows.length === 0 && (
        <p className="ext-notice">
          {data.items.length ? "没有匹配的技能。" : "没有发现已配置的技能。"}
        </p>
      )}
      <ul className="ext-list">
        {rows.map((s, i) => (
          <li key={i}>
            <div className="ext-item">
              <strong>{s.name}</strong>
              <span>
                {sources[s.source] ?? s.source} ·{" "}
                {!s.enabled
                  ? "已禁用"
                  : s.implicit
                    ? "允许自动使用"
                    : "仅显式调用"}
              </span>
            </div>
            {s.description && <p>{s.description}</p>}
          </li>
        ))}
      </ul>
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
  child: Child;
  back: () => void;
}) {
  const [step, move] = useState<number[]>([]),
    [epoch, refresh] = useState(0),
    retry = () => refresh((n) => n + 1);
  const before = step.at(-1);
  const res = useLoad<History>(
    () => window.cba.childHistory(pid, parent, child.id, before, 16),
    [pid, parent, child.id, before ?? -1, epoch],
  );
  return (
    <div className="ext-body">
      <div className="ext-toolbar">
        <button onClick={back}>返回列表</button>
        <strong>{child.name}</strong>
        <button onClick={retry}>刷新</button>
      </div>
      {!("value" in res) ? (
        <Pending error={"error" in res} retry={retry} />
      ) : (
        <>
          <ol className="ext-log">
            {res.value.entries.map((e) => (
              <li key={e.id}>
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
            <p className="ext-notice">这条记录没有已保存的消息。</p>
          )}
          {(res.value.before !== null || step.length > 0) && (
            <div className="ext-pagination">
              <button
                disabled={res.value.before === null}
                onClick={() => {
                  if (res.value.before !== null)
                    move([...step, res.value.before]);
                }}
              >
                较早记录
              </button>
              <button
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
function Children({ pid, parent }: { pid: string; parent: string }) {
  const [epoch, refresh] = useState(0),
    [child, select] = useState<Child | null>(null),
    retry = () => refresh((n) => n + 1);
  const res = useLoad<Agents>(
    () => window.cba.childAgents(pid, parent),
    [pid, parent, epoch],
  );
  if (child)
    return (
      <ChildLog
        key={child.id}
        pid={pid}
        parent={parent}
        child={child}
        back={() => select(null)}
      />
    );
  if (!("value" in res))
    return <Pending error={"error" in res} retry={retry} />;
  return (
    <div className="ext-body">
      <div className="ext-toolbar">
        <span>当前会话的已保存记录</span>
        <button onClick={retry}>刷新</button>
      </div>
      {!res.value.items.length && (
        <p className="ext-notice">此会话没有保存子代理记录。</p>
      )}
      {res.value.truncated && (
        <p className="ext-notice">仅显示前 256 条记录。</p>
      )}
      <ul className="ext-list">
        {res.value.items.map((c) => (
          <li key={c.id}>
            <button
              className="ext-child"
              disabled={c.state === "unavailable"}
              onClick={() => select(c)}
            >
              <span>
                <strong>{c.name}</strong>
                <small>
                  {states[c.state] ?? c.state}
                  {c.model ? " · " + c.model : ""}
                </small>
              </span>
              <Icon n="right" />
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
export function Extensions({
  projectId,
  threadId,
  mode,
  onClose,
}: {
  projectId: string;
  threadId?: string;
  mode: "skills" | "agents";
  onClose: () => void;
}) {
  return (
    <Dialog label={mode === "skills" ? "技能" : "子代理"} close={onClose}>
      {mode === "skills" ? (
        <Skills key={projectId} pid={projectId} />
      ) : threadId ? (
        <Children
          key={projectId + "|" + threadId}
          pid={projectId}
          parent={threadId}
        />
      ) : (
        <p className="ext-notice">先选择一条已保存的会话。</p>
      )}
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
export function FileReference({
  projectId,
  onInsert,
}: {
  projectId: string;
  onInsert: (text: string) => void;
}) {
  const [busy, setBusy] = useState(false),
    [err, setErr] = useState(false);
  const [owner] = useState(() => ({ active: true }));
  useEffect(() => {
    owner.active = true;
    return () => {
      owner.active = false;
    };
  }, [owner]);
  const choose = async () => {
    setBusy(true);
    setErr(false);
    try {
      const p = await window.cba.chooseReference(projectId);
      if (p && owner.active) onInsert(formatReference(p));
    } catch {
      if (owner.active) setErr(true);
    } finally {
      if (owner.active) setBusy(false);
    }
  };
  return (
    <span className="ext-file">
      <button
        type="button"
        className="ib"
        aria-label="引用项目文件路径"
        title="插入项目文件的相对路径，不附加正文"
        disabled={busy}
        data-testid="file-reference"
        onClick={() => void choose()}
      >
        <Icon n="folder" size={16} />
      </button>
      {err && <span role="alert">不能引用该文件</span>}
    </span>
  );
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
  sessionId,
  inputRef,
  draft,
  onChange,
}: {
  sessionId?: string;
  inputRef: InputRef;
  draft: string;
  onChange: (text: string) => void;
}) {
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
    signature = t ? [sessionId ?? "", t.start, t.end, t.query].join(":") : "";
  const query = t?.query ?? "",
    show = !!t && !!query && focused && signature !== dismissed,
    requestKey = signature + (include ? ":all" : ":skip");
  const res =
      out.key === requestKey ? out.res : { status: "searching", items: [] },
    idx = Math.min(selection, res.items.length - 1);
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
    if (!sessionId) return;
    if (!show) {
      void window.cba.fileCandidates(sessionId, "").catch(() => {});
      return;
    }
    let alive = true,
      timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      try {
        const data = await window.cba.fileCandidates(sessionId, query, include);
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
  }, [sessionId, show, query, include, requestKey]);
  useEffect(
    () => () => {
      if (sessionId)
        void window.cba.fileCandidates(sessionId, "").catch(() => {});
    },
    [sessionId],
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
      if (!sessionId) return;
      if (e.key === "F9") {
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
  }, [inputRef, show, signature, sessionId, draft, res, idx]);
  if (!show) return null;
  const note = !sessionId
    ? "可用文件按钮插入项目路径；会话连接后可搜索。"
    : (
        {
          searching: "正在查找路径…",
          deferred: "正在处理会话，稍后查找。",
          failed: "路径查找失败，可改用文件按钮。",
          limited: "结果范围受限。",
          restricted: "此会话不可搜索路径。",
          ready: res.items.length ? "" : "没有匹配的路径。",
        } as Record<string, string>
      )[res.status];
  return (
    <div className="ext-completion">
      <div className="ext-toolbar">
        <small>项目路径</small>
        {sessionId && (
          <button
            type="button"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => includeIgnored((b) => !b)}
            aria-pressed={include}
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
      {sessionId && res.items.length > 0 && (
        <ul role="listbox" aria-label="项目路径候选">
          {res.items.map((r, i) => (
            <li
              key={r.path}
              role="option"
              aria-selected={i === idx}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => pick(r)}
            >
              <Icon n={r.isDirectory ? "folder" : "layers"} size={13} />
              <span>{r.path}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
