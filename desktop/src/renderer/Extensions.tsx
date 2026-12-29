import { composerCopy } from "./composer-copy";
import { ComposerCandidatePopup } from "./ComposerCandidatePopup";
import { useEffect, useId, useRef, useState } from "react";
import { Icon } from "./parts";
import {
  Button,
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "./ui";

import { tr, translate, useI18n } from "./i18n";

import { Skills } from "./SkillsPanel";

type Load<T> = { value: T } | { loading: true } | { error: true };
const sources: Record<string, string> = {
  system: "系统内置",
  application: "应用",
  project: "项目",
  user: "用户",
  extra: "额外目录",
  plugin: "由插件托管",
};
export const skillSourceLabel = (source: string) =>
  source === "plugin"
    ? translate("由插件托管", "Managed by a plugin", "由外掛管理")
    : Object.hasOwn(sources, source)
      ? tr(sources[source]!)
      : source;
export function useLoad<T>(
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
export function Pending({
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
    <div
      role="alert"
      className="ext-notice ext-state ext-error rounded-lg bg-danger-tint px-3 py-2.5 text-sm text-danger [&_p]:m-0 [&_button]:mt-1.5"
    >
      <p>
        {t(
          `无法读取${topic}。`,
          `Could not load ${tr(topic)}.`,
          `無法讀取${tr(topic)}。`,
        )}
      </p>
      {stale && <p>{tr("列出的是上次成功读取的记录。")}</p>}
      <Button
        className="link px-0 text-sm underline-offset-4 hover:underline"
        type="button"
        onClick={retry}
      >
        {tr("重试")}
      </Button>
    </div>
  ) : (
    <p
      className="ext-notice ext-state m-0 rounded-[10px] border border-control bg-surface px-[13px] py-6 text-center text-sm text-muted"
      role="status"
    >
      {t(`正在读取${topic}…`, `Loading ${tr(topic)}…`, `正在讀取${tr(topic)}…`)}
    </p>
  );
}
export function Refresh({
  busy,
  action,
}: {
  busy: boolean;
  action: () => void;
}) {
  useI18n();
  return (
    <Button
      type="button"
      className="ext-refresh min-h-[31px] gap-[5px] px-2 py-1 text-xs text-muted hover:text-primary"
      disabled={busy}
      onClick={action}
    >
      <Icon n="refresh" size={14} />
      {tr("刷新")}
    </Button>
  );
}
export { ChildRecords, useChildCatalog } from "./ChildRecords";
export function SkillsCatalog({
  projectId,
  close,
  insert,
  clear,
  sessionId,
}: {
  projectId: string;
  clear?: () => void;
  sessionId?: string;
  close: () => void;
  insert?: (text: string) => boolean;
}) {
  useI18n();
  const origin = useRef(document.activeElement as HTMLElement | null);
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
    >
      <DialogContent
        className="max-w-[820px]"
        closeLabel={tr("关闭")}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (origin.current?.isConnected)
            origin.current.focus({ preventScroll: true });
        }}
      >
        <DialogTitle>{composerCopy("技能")}</DialogTitle>
        <DialogDescription>
          {insert
            ? tr("查看当前项目的技能。插入只将 $名称 放入草稿，不会发送。")
            : tr("查看当前项目发现的技能及其启用状态。")}
        </DialogDescription>
        <Skills
          key={projectId}
          pid={projectId}
          insert={insert}
          clear={clear}
          sessionId={sessionId}
        />
      </DialogContent>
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
    throw new Error(composerCopy("不是项目内的可引用路径"));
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
      if (el.getAttribute("aria-controls") !== listId) return;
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
    let composing = false;
    const sync = () => {
      setCaret(el.selectionStart);
      focus(
        !composing &&
          document.activeElement === el &&
          el.selectionStart === el.selectionEnd,
      );
    };
    const composition = (e: Event) => {
      composing = e.type === "compositionstart";
      sync();
    };
    el.addEventListener("compositionstart", composition);
    el.addEventListener("compositionend", composition);
    sync();
    for (const ev of ["input", "click", "select", "keyup", "focus", "blur"])
      el.addEventListener(ev, sync);
    document.addEventListener("selectionchange", sync);
    return () => {
      for (const ev of ["input", "click", "select", "keyup", "focus", "blur"])
        el.removeEventListener(ev, sync);
      el.removeEventListener("compositionstart", composition);
      el.removeEventListener("compositionend", composition);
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
        ? window.clew.fileCandidates(sessionId, q, ignored)
        : window.clew.projectFileCandidates(projectId, q, ignored);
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
        void window.clew.fileCandidates(sessionId, "").catch(() => {});
      else if (window.clew.projectFileCandidates)
        void window.clew.projectFileCandidates(projectId, "").catch(() => {});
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
      ready: res.items.length ? "" : composerCopy("没有匹配的路径。"),
    } as Record<string, string>
  )[res.status];
  return (
    <ComposerCandidatePopup inputRef={inputRef} test="inline-references">
      <div className="ext-toolbar flex min-w-0 items-center justify-between gap-2.5 [&>label]:min-w-0 [&>label]:flex-1 [&_strong]:wrap-anywhere">
        <small>{composerCopy("项目路径")}</small>
        {query && (
          <Button
            type="button"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => includeIgnored((b) => !b)}
            aria-pressed={include}
            title={composerCopy("包含忽略项（F9）")}
          >
            {composerCopy("包含忽略项")}
          </Button>
        )}
      </div>
      {note && (
        <div
          role="status"
          className="ext-notice m-0 text-sm text-muted wrap-anywhere"
        >
          {note}
        </div>
      )}
      {hasOptions && (
        <ul
          role="listbox"
          id={listId}
          ref={list}
          aria-label={composerCopy("项目路径候选")}
        >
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
                title={r.path}
                aria-selected={i === idx}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(r)}
              >
                <Icon n={r.isDirectory ? "folder" : "file"} size={14} />
                <span className="ext-candidate-copy ext-candidate-path">
                  <strong>{r.path.slice(split + 1)}</strong>
                  {split >= 0 && <small>{r.path.slice(0, split)}</small>}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </ComposerCandidatePopup>
  );
}
