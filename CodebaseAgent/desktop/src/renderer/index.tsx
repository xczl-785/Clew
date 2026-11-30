import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { createRoot } from "react-dom/client";
import type {
  Project,
  Page,
  History,
  Session,
  Settings,
  ShellUI,
  Decision,
} from "../shared";
import { Ask, Dialog, IB, Icon, Mark, Message, Rich } from "./parts";
import { Divider } from "./resize";
import {
  RenameDialog,
  SettingsDialog,
  ThreadMenu,
  WorkbenchNav,
  type ThreadAction,
} from "./WorkbenchNav";
import { Extensions, FileReference, InlineReferences } from "./Extensions";
import { ReviewPane, errText } from "./review";
import { ConversationFindBar, useConversationFind } from "./conversation-find";
import { UsagePanel } from "./UsagePanel";
import {
  frame,
  live,
  onBadge,
  put,
  subscribe,
  statusLabel,
  forget,
  historyItem,
  dispatchPolicy,
  type Item,
  type Live,
} from "./session";
import "./style.css";
import "./workspace-polish.css";

const api = window.cba;
type View = {
  key: string;
  pid: string;
  tid?: string;
  sid?: string;
  label?: string;
  base?: History;
  busy?: boolean;
  error?: string;
};
const apiError = (e: unknown) => {
  const s = errText(e);
  if (
    /thread.?already.?active|already (?:active|locked)|writer.*lock|thread store is locked/i.test(
      s,
    )
  )
    return "此会话由另一个客户端持有。你可以查看历史并保留草稿；对方释放后再接手。";
  return s;
};
function useLive(sid?: string) {
  const sub = useCallback((fn: () => void) => subscribe(sid || "", fn), [sid]);
  return useSyncExternalStore(sub, () => live(sid || ""));
}
const byThread = (p: string, t: string) => p + ":" + t;
const cssTheme = (theme: ShellUI["theme"]) => {
  if (theme && theme !== "system")
    document.documentElement.dataset.theme = theme;
  else delete document.documentElement.dataset.theme;
};
function Conversation({
  v,
  project,
  draft,
  change,
  act,
  resume,
  release,
  review,
  reviewing,
  openUsage,
  findBlocked,
  prepareFind,
  openProject,
  projectOpening,
  composeFocus,
  consumeComposeFocus,
  prev,
  historyBusy,
  queue,
  queueItem,
  unqueue,
  startQueue,
  queueBusy,
  manage,
  favorite,
  hidden,
  pauseQueue,
}: {
  v: View | undefined;
  project: Project | undefined;
  draft: string;
  change: (s: string) => void;
  act: (text: string) => Promise<unknown>;
  resume: () => void;
  release: () => void;
  review: () => void;
  reviewing: boolean;
  openUsage: () => void;
  findBlocked: boolean;
  prepareFind: () => void;
  projectOpening: boolean;
  composeFocus: number;
  consumeComposeFocus: () => void;
  openProject: () => void;
  prev: () => void;
  historyBusy: boolean;
  queue: string[];
  queueItem: (s: string) => void;
  unqueue: (n: number) => void;
  startQueue: () => void;
  queueBusy: boolean;
  manage: (action: ThreadAction) => void;
  favorite: boolean;
  hidden: boolean;
  pauseQueue: (id: string) => void;
}) {
  const s = useLive(v?.sid),
    [visible, setVisible] = useState(64),
    [approving, setApproving] = useState<number[]>([]),
    [localErr, showErr] = useState("");
  const near = useRef(true),
    sc = useRef<HTMLDivElement>(null),
    input = useRef<HTMLTextAreaElement>(null),
    content = useRef<HTMLDivElement>(null),
    pinnedFirst = useRef<number | null>(null),
    beforeLoad = useRef<{
      top: number;
      height: number;
      element?: HTMLElement;
      elementTop?: number;
    } | null>(null);
  const history = React.useMemo(
      () =>
        (v?.base?.entries || [])
          .map(historyItem)
          .filter((r): r is Item => r !== null),
      [v?.base],
    ),
    hasOwner = !!v?.sid && s.status !== "closed",
    readOnly = !!v?.tid && !hasOwner,
    waiting = !!v?.busy,
    running = s.status === "running" || s.status === "finishing",
    empty = !v?.tid && !s.messages.length && !s.preview && !running,
    count = history.length + s.messages.length;
  const normalFirst = Math.max(0, count - visible);
  const baseFirst = Math.min(normalFirst, pinnedFirst.current ?? normalFirst);
  const state = s.asks.length
    ? "approval"
    : s.status === "closed"
      ? "closed"
      : running
        ? "busy"
        : s.outcome === "本轮失败"
          ? "failed"
          : "normal";
  const canSubmit =
    !!project &&
    !!draft.trim() &&
    !waiting &&
    !historyBusy &&
    s.status !== "finishing";
  const error = v?.error || s.notice || localErr;
  const usageCommand = !!project && draft.trim() === "/usage";
  const find = useConversationFind(
    sc,
    !empty,
    findBlocked,
    () => {
      near.current = false;
      pinnedFirst.current = baseFirst;
    },
    prepareFind,
  );
  const jumpLatest = () => {
    find.pinned.current = false;
    near.current = true;
    pinnedFirst.current = null;
    if (sc.current) sc.current.scrollTop = sc.current.scrollHeight;
  };
  const older = baseFirst > 0 || v?.base?.before != null;
  const loadOlder = () => {
    if (historyBusy || !older) return;
    if (sc.current) {
      const element =
        sc.current.querySelector<HTMLElement>(
          '[data-conversation-find-active="true"]',
        ) ?? undefined;
      beforeLoad.current = {
        top: sc.current.scrollTop,
        height: sc.current.scrollHeight,
        element,
        elementTop: element?.getBoundingClientRect().top,
      };
    }
    near.current = false;
    pinnedFirst.current = null;
    setVisible(Math.max(visible + 64, count - baseFirst + 64));
    if (baseFirst === 0) prev();
  };
  const renderItem = (m: Item, key: string) => {
    if (m.kind !== "tool" && m.kind !== "user" && m.kind !== "assistant")
      return <Message key={key} item={m} />;
    return (
      <div
        key={key}
        data-conversation-find-row={key}
        data-find-surface={m.kind === "tool" ? "summary" : "message"}
        data-conversation-find-active={
          find.current === key ? "true" : undefined
        }
      >
        <Message item={m} />
      </div>
    );
  };
  useLayoutEffect(() => {
    if (composeFocus && input.current) {
      input.current.focus({ preventScroll: true });
      consumeComposeFocus();
    }
  }, [composeFocus]);
  useLayoutEffect(() => {
    if (!sc.current) return;
    if (beforeLoad.current !== null && !historyBusy) {
      const { top, height, element, elementTop } = beforeLoad.current;
      if (element?.isConnected && elementTop !== undefined)
        sc.current.scrollTop +=
          element.getBoundingClientRect().top - elementTop;
      else sc.current.scrollTop = top + (sc.current.scrollHeight - height);
      beforeLoad.current = null;
    } else if (near.current) sc.current.scrollTop = sc.current.scrollHeight;
  }, [count, s.preview, s.process, visible, historyBusy, v?.key]);
  useEffect(() => {
    const box = content.current;
    const timeline = sc.current;
    if (!box || !timeline) return;
    // Rich renders deferred Markdown and the dock can change height independently.
    // Keep following only while the user is at the tail.
    const resize = new ResizeObserver(() => {
      if (near.current) timeline.scrollTop = timeline.scrollHeight;
    });
    resize.observe(box);
    resize.observe(timeline);
    return () => resize.disconnect();
  }, [empty]);
  const handleUsage = () => {
    change("");
    openUsage();
  };
  const send = () => {
    if (usageCommand) {
      handleUsage();
      return;
    }
    if (!canSubmit) return;
    showErr("");
    jumpLatest();
    void act(draft);
  };
  const answer = async (id: number, d: Decision) => {
    if (!v?.sid || approving.includes(id)) return;
    const target = v.sid;
    if (d !== "once") pauseQueue(target);
    setApproving((a) => [...a, id]);
    try {
      await api.approve(target, id, d);
      const l = live(target);
      put(target, { ...l, asks: l.asks.filter((q) => q.request_id !== id) });
    } catch (e) {
      showErr(apiError(e));
    } finally {
      setApproving((a) => a.filter((x) => x !== id));
    }
  };
  const title = v?.label || s.title || "新对话";
  return (
    <main
      className={
        "conversation" +
        (empty ? " fresh" : "") +
        (!project ? " no-project" : "")
      }
      aria-label="对话"
      data-find-open={find.open ? "true" : undefined}
      onKeyDown={(event) => {
        if (
          find.open &&
          !findBlocked &&
          event.key === "Escape" &&
          !event.defaultPrevented &&
          !event.nativeEvent.isComposing &&
          event.nativeEvent.keyCode !== 229
        ) {
          event.preventDefault();
          event.stopPropagation();
          find.close();
        }
      }}
    >
      <div className="thread-head">
        <div className="title-block">
          {project && (
            <span className="active-project" title={project.name}>
              <Icon n="folder" size={13} />
              <span>{project.name}</span>
            </span>
          )}
          {project && (
            <span className="header-slash" aria-hidden="true">
              /
            </span>
          )}
          <h1 title={title}>{project ? title : "工作台"}</h1>
        </div>
        <div className="thread-actions">
          {!empty && (
            <button
              type="button"
              className="ib thread-find-toggle"
              data-testid="thread-find-toggle"
              ref={find.toggle}
              aria-expanded={find.open}
              aria-controls={find.open ? "thread-find-bar" : undefined}
              aria-label="在当前对话查找"
              aria-keyshortcuts={
                /mac/i.test(navigator.platform) ? "Meta+F" : "Control+F"
              }
              title={
                "在当前对话查找 (" +
                (/mac/i.test(navigator.platform) ? "⌘ F" : "Ctrl F") +
                ")"
              }
              onClick={find.open ? find.close : find.show}
            >
              <Icon n="search" size={16} />
            </button>
          )}
          {(v?.tid || s.thread) && (
            <IB
              n="layers"
              test="usage-open"
              label="查看本对话用量"
              onClick={openUsage}
            />
          )}
          {(v?.tid || s.thread) && (
            <ThreadMenu
              title={title}
              ariaLabel="整理当前会话"
              favorite={favorite}
              hidden={hidden}
              onAction={manage}
            />
          )}
          {hasOwner && (
            <IB
              n="release"
              label="释放会话"
              test="release-session"
              disabled={running || waiting}
              onClick={release}
            />
          )}
          <button
            type="button"
            className="review-entry"
            data-testid="review-toggle"
            aria-label="查看更改"
            aria-pressed={reviewing}
            title={reviewing ? "关闭更改" : "查看更改"}
            disabled={!project}
            onClick={review}
          >
            <Icon n="diff" size={16} />
            <span>更改</span>
          </button>
        </div>
      </div>
      <div className="conversation-content">
        {find.open && (
          <ConversationFindBar
            find={find}
            older={older}
            historyBusy={historyBusy}
            load={loadOlder}
            latest={jumpLatest}
          />
        )}
        {empty ? (
          <section className="welcome">
            <Mark large />
            <h2>{project ? "从哪里开始？" : "打开一个项目"}</h2>
            <p>
              {project
                ? "告诉 CBA 你想了解或修改什么。"
                : "选择本地项目文件夹，让 CBA 在工作区内开始协作。"}
            </p>
            {!project && (
              <button
                type="button"
                className="welcome-pick primary"
                onClick={openProject}
                disabled={projectOpening}
              >
                <Icon n="folder" size={16} />
                {projectOpening ? "正在选择…" : "打开文件夹"}
              </button>
            )}
          </section>
        ) : (
          <div
            ref={sc}
            className="timeline"
            aria-label="会话记录"
            onScroll={(e) => {
              const a = e.currentTarget;
              const atTail =
                !find.pinned.current &&
                a.scrollHeight - a.scrollTop - a.clientHeight < 80;
              near.current = atTail;
              pinnedFirst.current = atTail
                ? null
                : (pinnedFirst.current ?? baseFirst);
            }}
          >
            <div className="transcript" ref={content}>
              {older && (
                <button
                  className="link older"
                  disabled={historyBusy}
                  data-testid="thread-history-more"
                  onClick={loadOlder}
                >
                  {historyBusy ? "正在读取…" : "查看更早的记录"}
                </button>
              )}
              {history
                .slice(baseFirst)
                .map((m) => renderItem(m, "history:" + m.id))}
              {s.messages
                .slice(Math.max(0, baseFirst - history.length))
                .map((m) => renderItem(m, "live:" + m.id))}
              {s.process && (
                <details className="activity">
                  <summary>
                    <Icon n="layers" size={15} />
                    工作过程
                  </summary>
                  <Rich text={s.process} />
                </details>
              )}
              {s.preview && (
                <div
                  data-conversation-find-row="preview"
                  data-find-surface="message"
                  data-conversation-find-active={
                    find.current === "preview" ? "true" : undefined
                  }
                >
                  <article className="message assistant preview">
                    <Rich text={s.preview} />
                  </article>
                </div>
              )}
              {state === "failed" && !error && (
                <p
                  className="fact turn-status"
                  data-state="failed"
                  aria-live="polite"
                >
                  本轮未完成。可以修改草稿后再试。
                </p>
              )}
              {s.outcome === "已停止" && (
                <p
                  className="fact turn-status"
                  data-state="stopped"
                  aria-live="polite"
                >
                  已停止
                </p>
              )}
              {!count && readOnly && (
                <p className="minor">
                  {historyBusy ? "正在读取会话…" : "尚无可显示的消息。"}
                </p>
              )}
            </div>
          </div>
        )}
        {project && (
          <div className="composer-wrap" data-phase={state}>
            <div className="composer-inner">
              <div className="composer-context">
                {readOnly && (
                  <div className="read-badge">
                    <Icon n="lock" size={14} />
                    <span>只读浏览 · 草稿仅保存在桌面端</span>
                    <button
                      className="link"
                      data-testid="resume-session"
                      disabled={waiting || historyBusy}
                      onClick={resume}
                    >
                      接手会话
                    </button>
                  </div>
                )}
                {!!queue.length && (
                  <section aria-label="待发消息" className="queued">
                    <header>
                      <b>待发 · {queue.length}</b>
                      {!running && (
                        <button
                          type="button"
                          className="link"
                          data-testid="queue-next"
                          disabled={
                            queueBusy || waiting || (!s.thread && !v?.tid)
                          }
                          onClick={startQueue}
                        >
                          发送下一条
                        </button>
                      )}
                    </header>
                    <ol>
                      {queue.slice(0, 3).map((q, i) => (
                        <li key={i}>
                          <span title={q}>{q}</span>
                          <button
                            disabled={queueBusy}
                            aria-label={"移除第 " + (i + 1) + " 条待发消息"}
                            onClick={() => unqueue(i)}
                          >
                            ×
                          </button>
                        </li>
                      ))}
                    </ol>
                    {queue.length > 3 && (
                      <small>另有 {queue.length - 3} 条待发消息</small>
                    )}
                  </section>
                )}
                {error && (
                  <div className="inline-error workbench-error" role="alert">
                    <b>{state === "closed" ? "连接已断开" : "未能完成操作"}</b>
                    <span>{error}</span>
                  </div>
                )}
                {s.asks.map((a) => (
                  <Ask
                    key={a.request_id}
                    a={a}
                    disabled={approving.includes(a.request_id)}
                    answer={(d) => void answer(a.request_id, d)}
                  />
                ))}
              </div>
              <form
                className="composer"
                onSubmit={(e) => {
                  e.preventDefault();
                  send();
                }}
              >
                <textarea
                  aria-label="消息"
                  data-testid="composer-input"
                  ref={input}
                  rows={1}
                  aria-describedby="compose-hint"
                  disabled={!project}
                  placeholder={
                    project
                      ? readOnly
                        ? "写下草稿，或接手后继续…"
                        : running
                          ? "添加本轮指示…"
                          : "向 CBA 描述任务…"
                      : "先打开一个本地项目…"
                  }
                  value={draft}
                  onChange={(e) => change(e.target.value)}
                  onKeyDown={(e) => {
                    if (
                      e.key === "Enter" &&
                      !e.shiftKey &&
                      !e.nativeEvent.isComposing &&
                      e.nativeEvent.keyCode !== 229
                    ) {
                      e.preventDefault();
                      send();
                    }
                  }}
                />
                {project && (
                  <InlineReferences
                    key={v?.key || project.id}
                    sessionId={v?.sid}
                    inputRef={input}
                    draft={draft}
                    onChange={change}
                  />
                )}
                <div className="compose-bar">
                  {project && (
                    <FileReference
                      key={v?.key || project.id}
                      projectId={project.id}
                      onInsert={(path) => {
                        const el = input.current;
                        const a = el?.selectionStart ?? draft.length,
                          b = el?.selectionEnd ?? a,
                          left = draft.slice(0, a),
                          right = draft.slice(b),
                          str =
                            (left && !/\s$/.test(left) ? " " : "") +
                            path +
                            (right && !/^\s/.test(right) ? " " : "");
                        change(left + str + right);
                        requestAnimationFrame(() => {
                          el?.focus();
                          el?.setSelectionRange(a + str.length, a + str.length);
                        });
                      }}
                    />
                  )}
                  {waiting && !running && (
                    <span className="compose-phase" role="status">
                      正在准备会话
                    </span>
                  )}
                  {running && (
                    <span
                      className="compose-phase"
                      role="status"
                      data-state={state}
                    >
                      <span aria-hidden="true" />
                      {s.asks.length
                        ? "等待审批"
                        : s.status === "finishing"
                          ? "正在收尾"
                          : "执行中"}
                    </span>
                  )}
                  <span className="grow" />
                  {running && (
                    <button
                      type="button"
                      className="queue-add"
                      data-testid="queue-add"
                      disabled={!canSubmit || usageCommand}
                      onClick={() => {
                        if (!usageCommand) queueItem(draft);
                      }}
                    >
                      排到下一轮
                    </button>
                  )}
                  {running && v?.sid && (
                    <button
                      data-testid="stop"
                      className="round stop"
                      title="停止"
                      aria-label="停止"
                      type="button"
                      disabled={s.turn === null}
                      onClick={() => {
                        if (s.turn !== null && v.sid) {
                          pauseQueue(v.sid);
                          void api
                            .interrupt(v.sid, s.turn)
                            .catch((e) => showErr(apiError(e)));
                        }
                      }}
                    >
                      <Icon n="stop" size={14} />
                    </button>
                  )}
                  <button
                    className="round send"
                    type="submit"
                    data-testid="send"
                    aria-label={
                      usageCommand ? "打开用量" : running ? "插入指示" : "发送"
                    }
                    title={
                      usageCommand ? "打开用量" : running ? "插入指示" : "发送"
                    }
                    disabled={!canSubmit && !usageCommand}
                  >
                    <Icon n="send" size={16} />
                  </button>
                </div>
              </form>
              <div className="compose-foot" id="compose-hint">
                <span>Shift + Enter 换行</span>
              </div>
            </div>
          </div>
        )}
      </div>
    </main>
  );
}
function App() {
  const [hydrated, setHydrated] = useState(false),
    [focusConversation, setFocusConversation] = useState<{
      key: string;
      revision: number;
    } | null>(null);
  const [metaBusy, workingMeta] = useState(false),
    [metaProblem, flagMeta] = useState("");
  const [mg, setMg] = useState<{
      kind: "thread" | "project";
      id: string;
      name: string;
      projectId: string;
    } | null>(null),
    [showHidden, setShowHidden] = useState(false),
    [menuName, setMenuName] = useState("");
  const [projects, setProjects] = useState<Project[]>([]),
    [pid, setPid] = useState(""),
    [sel, select] = useState(""),
    [views, setViews] = useState<Record<string, View>>({}),
    [pages, setPages] = useState<Record<string, Page>>({}),
    [pendingPages, setPendingPages] = useState<Record<string, boolean>>({});
  const [ui, setUi] = useState<ShellUI>({ drafts: {}, theme: "system" }),
    uiLoaded = useRef(false),
    uiCurrent = useRef(ui),
    saveTail = useRef(Promise.resolve()),
    [reviews, setReviews] = useState(false),
    [nav, openNav] = useState(() => window.innerWidth > 750),
    [dlg, dialog] = useState<
      "" | "search" | "settings" | "skills" | "agents" | "manage" | "usage"
    >(""),
    [filter, setFilter] = useState(""),
    [settings, setSettings] = useState<Settings | null>(null),
    [settingsBusy, setSettingsBusy] = useState(false),
    [settingsProblem, setSettingsProblem] = useState(""),
    [settingsRetry, setSettingsRetry] = useState(0),
    [problem, fail] = useState(""),
    [isAdd, adding] = useState(false),
    [historyBusy, busyHist] = useState<Record<string, boolean>>({}),
    [, revision] = useState(0);
  const viewRefs = useRef(views);
  viewRefs.current = views;
  const recentView = useRef(new Map<string, string>());
  const selectView = (projectId: string, key: string) => {
    recentView.current.set(projectId, key);
    select(key);
  };
  const locks = useRef(new Set<string>()),
    pageSeq = useRef(new Map<string, number>()),
    settingReq = useRef(0),
    deb = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const armed = useRef(new Map<string, string>()),
    queueLocks = useRef(new Set<string>()),
    queueDue = useRef(new Set<string>()),
    dispatch = useRef<(sid: string) => void>(() => {}),
    onTerminal = useRef<(sid: string, success: boolean) => void>(() => {});
  const v = views[sel],
    p = projects.find((p) => p.id === pid),
    visibleView = v || undefined;
  const patchView = (key: string, fn: (x: View) => View) =>
    setViews((vs) => (vs[key] ? { ...vs, [key]: fn(vs[key]) } : vs));
  const setLocal = (change: (old: ShellUI) => ShellUI) => {
    const u = change(uiCurrent.current);
    uiCurrent.current = u;
    setUi(u);
    if (!uiLoaded.current) return;
    clearTimeout(deb.current);
    deb.current = setTimeout(() => {
      const state = uiCurrent.current;
      saveTail.current = saveTail.current
        .then(() => api.saveUI(state))
        .catch((e) => fail(apiError(e)));
    }, 180);
  };
  const sourceDraftKey = (view: View | undefined) => {
    if (!view) return "";
    const tid = view.tid || (view.sid && live(view.sid).thread);
    return tid ? byThread(view.pid, tid) : view.key;
  };
  const dk = sourceDraftKey(v);
  const draft = (dk && ui.drafts[dk]) || "";
  const editDraft = (key: string, text: string, _alias?: string) => {
    if (!key) return;
    setLocal((old) => {
      const d = { ...old.drafts };
      if (text) d[key] = text;
      else delete d[key];
      return { ...old, drafts: d };
    });
  };
  const page = async (id: string, offset = 0) => {
    const seq = (pageSeq.current.get(id) || 0) + 1;
    pageSeq.current.set(id, seq);
    setPendingPages((ps) => ({ ...ps, [id]: true }));
    try {
      const next = await api.threads(id, offset, 45);
      if (pageSeq.current.get(id) === seq)
        setPages((ps) => ({
          ...ps,
          [id]: offset
            ? {
                threads: [
                  ...(ps[id]?.threads || []),
                  ...next.threads.filter(
                    (t) => !ps[id]?.threads.some((o) => o.id === t.id),
                  ),
                ],
                nextOffset: next.nextOffset,
              }
            : next,
        }));
    } catch (e) {
      if (pageSeq.current.get(id) === seq) fail(apiError(e));
    } finally {
      if (pageSeq.current.get(id) === seq)
        setPendingPages((ps) => ({ ...ps, [id]: false }));
    }
  };
  const blankFor = (id: string) => {
    const old = Object.values(viewRefs.current).find(
      (v) =>
        v.pid === id &&
        !v.sid &&
        !v.tid &&
        !v.base &&
        !v.busy &&
        !locks.current.has(v.key),
    );
    if (old) return old;
    const key = "new:" + id;
    return {
      key:
        Object.keys(uiCurrent.current.drafts).find(
          (k) => (k === key || k.startsWith(key + ":")) && !viewRefs.current[k],
        ) || (!viewRefs.current[key] ? key : key + ":" + crypto.randomUUID()),
      pid: id,
    };
  };
  const navigateProject = (pr: Project, forceNew = false) => {
    setPid(pr.id);
    const last = recentView.current.get(pr.id);
    const v =
      !forceNew && last && viewRefs.current[last]
        ? viewRefs.current[last]
        : blankFor(pr.id);
    setViews((old) => ({ ...old, [v.key]: old[v.key] || v }));
    selectView(pr.id, v.key);
    if (window.innerWidth <= 750) openNav(false);
    return v.key;
  };
  const newThread = () => {
    if (!p) return;
    const key = navigateProject(p, true);
    setFocusConversation((old) => ({
      key,
      revision: (old?.revision || 0) + 1,
    }));
    setReviews(false);
  };
  useEffect(() => {
    let mounted = true;
    const off = api.onFrame(({ id, frame: f }) => {
        const old = live(id),
          prev = old.lastSeq;
        frame(id, f);
        const next = live(id);
        if (!old.thread && next.thread) {
          const v = Object.values(viewRefs.current).find((v) => v.sid === id);
          if (v && !v.tid) {
            const from = v.key,
              to = byThread(v.pid, next.thread);
            if (uiCurrent.current.drafts[from])
              setLocal((o) => {
                const d = { ...o.drafts };
                if (!d[to]) d[to] = d[from];
                delete d[from];
                return { ...o, drafts: d };
              });
          }
        }
        const action = dispatchPolicy(f, prev);
        if (action !== "none") onTerminal.current(id, action === "next");
      }),
      bad = onBadge(() => revision((i) => i + 1));
    const restoredUI = api
      .readUI()
      .then((saved) => {
        if (mounted) {
          uiCurrent.current = saved;
          setUi(saved);
          uiLoaded.current = true;
        }
      })
      .catch((e) => {
        if (mounted)
          fail(
            "无法读取已保存的桌面状态；当前更改只保留在本次窗口。" +
              apiError(e),
          );
      });
    void Promise.all([restoredUI, api.projects()])
      .then(([, ps]) => ps)
      .then((ps) => {
        if (mounted) {
          setProjects(ps);
          if (ps[0]) navigateProject(ps[0]);
        }
      })
      .catch((e) => mounted && fail(apiError(e)))
      .finally(() => {
        if (mounted) setHydrated(true);
      });
    const beforeClose = api.onBeforeClose(() =>
      uiLoaded.current ? uiCurrent.current : null,
    );
    const flush = () => {
      if (deb.current && uiLoaded.current) {
        clearTimeout(deb.current);
        deb.current = undefined;
        void api.saveUI(uiCurrent.current).catch(() => {});
      }
    };
    window.addEventListener("pagehide", flush);
    return () => {
      mounted = false;
      off();
      bad();
      beforeClose();
      window.removeEventListener("pagehide", flush);
      flush();
    };
  }, []);
  useEffect(() => {
    cssTheme(ui.theme);
  }, [ui.theme]);
  useEffect(() => {
    if (pid) void page(pid);
  }, [pid]);
  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      if (e.isComposing || e.defaultPrevented) return;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setFilter("");
        dialog("search");
      } else if ((e.metaKey || e.ctrlKey) && e.key === ",") {
        e.preventDefault();
        dialog("settings");
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        openNav((x) => !x);
      } else if (e.key === "Escape" && !dlg) {
        if (reviews) setReviews(false);
        else if (window.innerWidth <= 750) openNav(false);
      }
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [dlg, reviews]);
  useEffect(() => {
    const seq = ++settingReq.current;
    if (dlg !== "settings" || !pid) return;
    setSettingsBusy(true);
    setSettings(null);
    setSettingsProblem("");
    void api
      .settings(pid)
      .then((r) => {
        if (settingReq.current === seq) setSettings(r);
      })
      .catch((e) => {
        if (settingReq.current === seq) setSettingsProblem(apiError(e));
      })
      .finally(() => {
        if (settingReq.current === seq) setSettingsBusy(false);
      });
  }, [dlg, pid, settingsRetry]);
  const saveProfile = async (id: string) => {
    if (!settings || !p) return;
    const seq = ++settingReq.current;
    setSettingsBusy(true);
    setSettingsProblem("");
    try {
      const r = await api.setProfile(p.id, id, settings.version);
      if (seq === settingReq.current) setSettings(r);
    } catch (e) {
      if (seq === settingReq.current) {
        setSettingsProblem(apiError(e));
        try {
          const r = await api.settings(p.id);
          if (seq === settingReq.current) setSettings(r);
        } catch {}
      }
    } finally {
      if (settingReq.current === seq) setSettingsBusy(false);
    }
  };
  const changeReasoning = async (profile: string, level: string) => {
    if (!p || !settings) return;
    const seq = ++settingReq.current;
    setSettingsBusy(true);
    setSettingsProblem("");
    try {
      const r = await api.setReasoning(p.id, profile, level, settings.version);
      if (seq === settingReq.current) setSettings(r);
    } catch (e) {
      if (seq === settingReq.current) {
        setSettingsProblem(apiError(e));
        try {
          const r = await api.settings(p.id);
          if (seq === settingReq.current) setSettings(r);
        } catch {}
      }
    } finally {
      if (seq === settingReq.current) setSettingsBusy(false);
    }
  };
  const changePermission = async (mode: string) => {
    if (!p || !settings || !mode) return;
    const seq = ++settingReq.current;
    setSettingsBusy(true);
    setSettingsProblem("");
    try {
      const r = await api.setPermission(
        p.id,
        mode as "ask" | "auto" | "full_access",
        settings.version,
      );
      if (seq === settingReq.current) {
        setSettings(r);
      }
    } catch (e) {
      if (seq === settingReq.current) {
        setSettingsProblem(apiError(e));
        try {
          const updated = await api.settings(p.id);
          if (seq === settingReq.current) setSettings(updated);
        } catch {}
      }
    } finally {
      if (seq === settingReq.current) setSettingsBusy(false);
    }
  };
  const add = async () => {
    if (isAdd) return;
    adding(true);
    try {
      const q = await api.chooseProject();
      if (q) {
        setProjects((ps) => (ps.some((p) => p.id === q.id) ? ps : [...ps, q]));
        navigateProject(q);
        setReviews(false);
      }
    } catch (e) {
      fail(apiError(e));
    } finally {
      adding(false);
    }
  };
  const openHistorical = async (proj: Project, id: string, label: string) => {
    setPid(proj.id);
    dialog("");
    if (window.innerWidth <= 750) openNav(false);
    const known = Object.values(viewRefs.current).find(
      (v) =>
        v.pid === proj.id &&
        (v.tid === id || (v.sid && live(v.sid).thread === id)),
    );
    const key = known?.key || byThread(proj.id, id);
    selectView(proj.id, key);
    if (known?.sid && live(known.sid).status !== "closed") return;
    setViews((old) => ({
      ...old,
      [key]: { ...old[key], key, pid: proj.id, tid: id, sid: undefined, label },
    }));
    busyHist((b) => ({ ...b, [key]: true }));
    try {
      const h = await api.history(proj.id, id, undefined, 60);
      patchView(key, (x) => ({ ...x, base: h, error: "" }));
    } catch (e) {
      patchView(key, (x) => ({ ...x, error: apiError(e) }));
    } finally {
      busyHist((b) => ({ ...b, [key]: false }));
    }
  };
  const previous = async () => {
    if (!v || !v.tid || v.base?.before == null || historyBusy[sel]) return;
    const key = v.key;
    busyHist((o) => ({ ...o, [key]: true }));
    try {
      const h = await api.history(v.pid, v.tid, v.base.before, 60);
      patchView(key, (old) => ({
        ...old,
        base: {
          before: h.before,
          entries: [...h.entries, ...(old.base?.entries || [])],
        },
      }));
    } catch (e) {
      patchView(key, (old) => ({ ...old, error: apiError(e) }));
    } finally {
      busyHist((o) => ({ ...o, [key]: false }));
    }
  };
  const execute = async (text?: string) => {
    if (!v || !p || locks.current.has(v.key)) return;
    const origin = v,
      k = origin.key,
      storedKey = sourceDraftKey(origin);
    locks.current.add(k);
    patchView(k, (o) => ({ ...o, busy: true, error: "" }));
    try {
      let sid = origin.sid;
      if (!sid || live(sid).status === "closed") {
        const opened: Session = await api.openSession(
          origin.pid,
          origin.tid || (sid && live(sid).thread) || undefined,
        );
        sid = opened.id;
        patchView(k, (o) => ({ ...o, sid, tid: opened.threadId || o.tid }));
        const restored = opened.threadId || origin.tid;
        if (restored) {
          try {
            const base = await api.history(origin.pid, restored, undefined, 60);
            patchView(k, (o) => ({ ...o, base }));
          } catch (e) {
            patchView(k, (o) => ({ ...o, error: apiError(e) }));
          }
        }
      }
      if (text !== undefined) {
        const l = live(sid);
        if (l.turn !== null && l.status === "running")
          await api.steer(sid, l.turn, text);
        else await api.send(sid, text);
        const actual = sourceDraftKey({ ...origin, sid });
        if (
          (uiCurrent.current.drafts[actual] ??
            uiCurrent.current.drafts[storedKey]) === text
        ) {
          setLocal((old) => {
            const d = { ...old.drafts };
            for (const key of [storedKey, actual])
              if (d[key] === text) delete d[key];
            return { ...old, drafts: d };
          });
        }
      }
      return sid;
    } catch (e) {
      patchView(k, (o) => ({ ...o, error: apiError(e) }));
    } finally {
      locks.current.delete(k);
      patchView(k, (o) => ({ ...o, busy: false }));
    }
  };
  const release = async () => {
    if (!v?.sid || locks.current.has(v.key)) return;
    const key = v.key,
      sid = v.sid,
      t = v.tid || live(sid).thread;
    locks.current.add(key);
    patchView(key, (o) => ({ ...o, busy: true, error: "" }));
    try {
      await api.release(sid);
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      if (t) {
        patchView(key, (o) => ({
          ...o,
          sid: undefined,
          tid: t,
          label: o.label || live(sid).title,
          base: undefined,
        }));
        const base = await api.history(v.pid, t, undefined, 60);
        patchView(key, (o) => ({ ...o, base }));
      } else patchView(key, (o) => ({ ...o, sid: undefined }));
      forget(sid);
      void page(v.pid);
    } catch (e) {
      patchView(key, (o) => ({ ...o, error: apiError(e) }));
    } finally {
      locks.current.delete(key);
      patchView(key, (o) => ({ ...o, busy: false }));
    }
  };
  const queueFor = (key: string) => uiCurrent.current.queuedDrafts?.[key] || [];
  const setQueue = (key: string, fn: (items: string[]) => string[]) =>
    setLocal((o) => {
      const q = { ...o.queuedDrafts },
        next = fn(q[key] || []);
      if (next.length) q[key] = next;
      else delete q[key];
      return { ...o, queuedDrafts: q };
    });
  // Dispatch is bound to an explicitly armed live session, never to the currently selected project.
  // Restart, failed/cancelled turns, or losing the writer disarm; persisted items remain drafts.
  const submitQueued = async (sid: string) => {
    const key = armed.current.get(sid);
    if (!key || !queueFor(key).length) return;
    if (queueLocks.current.has(sid)) {
      queueDue.current.add(sid);
      return;
    }
    if (live(sid).status !== "idle") return;
    const first = queueFor(key)[0];
    queueLocks.current.add(sid);
    revision((x) => x + 1);
    try {
      await api.send(sid, first);
      setQueue(key, (q) => (q[0] === first ? q.slice(1) : q));
    } catch (e) {
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      fail(apiError(e));
    } finally {
      queueLocks.current.delete(sid);
      revision((x) => x + 1);
      if (queueDue.current.delete(sid))
        queueMicrotask(() => dispatch.current(sid));
    }
  };
  dispatch.current = (sid) => void submitQueued(sid);
  onTerminal.current = (sid, success) => {
    if (!success) {
      armed.current.delete(sid);
      queueDue.current.delete(sid);
      return;
    }
    if (armed.current.has(sid)) dispatch.current(sid);
  };
  const enqueue = (text: string) => {
    if (!v?.sid || !dk || !text.trim()) return;
    const sid = v.sid;
    if (!live(sid).thread || live(sid).status !== "running") return;
    if (queueFor(dk).length >= 32) {
      fail("此会话已有 32 条待发消息。");
      return;
    }
    armed.current.set(sid, dk);
    setQueue(dk, (q) => [...q, text]);
    editDraft(dk, "", v.key);
  };
  const unqueue = (i: number) => {
    if (!dk || (v?.sid && queueLocks.current.has(v.sid))) return;
    setQueue(dk, (q) => q.filter((_, n) => n !== i));
  };
  const manualQueue = async () => {
    if (!v || !dk || !queueFor(dk).length) return;
    let sid = v.sid;
    if (!sid || live(sid).status === "closed") {
      sid = await execute();
    }
    if (!sid || live(sid).status === "closed") {
      return;
    }
    armed.current.set(sid, dk);
    dispatch.current(sid);
  };
  const editMeta = (
    kind: "thread" | "project",
    id: string,
    name: string,
    projectId = id,
  ) => {
    flagMeta("");
    setMg({ kind, id, name, projectId });
    setMenuName(name);
    dialog("manage");
  };
  const rename = async () => {
    if (!mg || metaBusy) return;
    const label = menuName.trim();
    if (mg.kind === "project") {
      setLocal((o) => {
        const names = { ...o.projectLabels };
        if (label) names[mg.id] = label;
        else delete names[mg.id];
        return { ...o, projectLabels: names };
      });
      dialog("");
      return;
    }
    workingMeta(true);
    try {
      const { projectId, id: tid } = mg,
        r = await api.renameThread(projectId, tid, label);
      setViews((vs) =>
        Object.fromEntries(
          Object.entries(vs).map(([key, v]) => [
            key,
            v.pid === projectId &&
            (v.tid === tid || (v.sid && live(v.sid).thread === tid))
              ? { ...v, label: r.title }
              : v,
          ]),
        ),
      );
      setPages((ps) =>
        ps[projectId]
          ? {
              ...ps,
              [projectId]: {
                ...ps[projectId],
                threads: ps[projectId].threads.map((t) =>
                  t.id === tid ? { ...t, title: r.title } : t,
                ),
              },
            }
          : ps,
      );
      dialog("");
    } catch (e) {
      flagMeta(apiError(e));
    } finally {
      workingMeta(false);
    }
  };
  const threadAction = (
    pid: string,
    id: string,
    name: string,
    action: ThreadAction,
  ) => {
    if (!id) return;
    if (action === "rename") {
      editMeta("thread", id, name, pid);
      return;
    }
    const field = action === "favorite" ? "favoriteThreads" : "archivedThreads";
    const key = byThread(pid, id);
    setLocal((old) => {
      const items = old[field] || [];
      return {
        ...old,
        [field]: items.includes(key)
          ? items.filter((x) => x !== key)
          : [...items, key],
      };
    });
  };
  const sideRows = (proj: Project, includeHidden = false) => {
    const owned = Object.values(views).filter(
        (v) => v.pid === proj.id && v.sid,
      ),
      seen = new Set(owned.map((v) => v.tid || live(v.sid!).thread));
    return [
      ...owned.map((v) => ({
        key: v.key,
        id: v.tid || live(v.sid!).thread,
        title: v.label || live(v.sid!).title || "新对话",
        live: v.sid,
      })),
      ...(pages[proj.id]?.threads || [])
        .filter((t) => !seen.has(t.id))
        .map((t) => ({
          key: byThread(proj.id, t.id),
          id: t.id,
          title: t.title || t.id,
          live: undefined,
        })),
    ]
      .map((row) => {
        const k = byThread(proj.id, row.id);
        return {
          ...row,
          meta: k,
          title: row.title,
          favorite: ui.favoriteThreads?.includes(k) || false,
          hidden: ui.archivedThreads?.includes(k) || false,
        };
      })
      .filter(
        (r) =>
          includeHidden ||
          !r.hidden ||
          (!!r.live && live(r.live).asks.length > 0),
      )
      .sort((a, b) => Number(b.favorite) - Number(a.favorite));
  };
  const goRow = (proj: Project, row: ReturnType<typeof sideRows>[number]) => {
    if (row.live) {
      setPid(proj.id);
      selectView(proj.id, row.key);
      dialog("");
      if (window.innerWidth <= 750) openNav(false);
    } else void openHistorical(proj, row.id, row.title);
  };
  const openSearch = () => {
    setFilter("");
    setShowHidden(false);
    dialog("search");
  };
  useEffect(() => {
    if (dlg !== "search") return;
    let keep = true;
    void (async () => {
      for (const q of projects) {
        if (!keep) break;
        if (!pages[q.id] && !pendingPages[q.id]) await page(q.id);
      }
    })();
    return () => {
      keep = false;
    };
  }, [dlg, projects]);
  if (!hydrated)
    return (
      <main className="hydrating" aria-busy="true" role="status">
        <Mark />
        正在打开本地工作区…
      </main>
    );
  return (
    <div
      className={
        "app" + (nav ? " nav-on" : "") + (reviews && p ? " review-on" : "")
      }
    >
      <button
        className="sidebar-toggle ib"
        title="切换侧栏"
        aria-label="切换侧栏"
        aria-expanded={nav}
        onClick={() => openNav((x) => !x)}
      >
        <Icon n="side" />
      </button>
      {nav && (
        <Divider
          side="nav"
          value={ui.sidebarWidth}
          save={(sidebarWidth) => setLocal((old) => ({ ...old, sidebarWidth }))}
        />
      )}
      {reviews && p && (
        <Divider
          side="review"
          value={ui.reviewWidth}
          save={(reviewWidth) => setLocal((old) => ({ ...old, reviewWidth }))}
        />
      )}
      {nav && (
        <>
          <button
            className="nav-backdrop"
            aria-label="关闭侧栏"
            onClick={() => openNav(false)}
          />
          <WorkbenchNav
            activeId={pid}
            projects={projects.map((pr) => ({
              id: pr.id,
              label: ui.projectLabels?.[pr.id] || pr.name,
              loading: !!pendingPages[pr.id],
              hasMore: pages[pr.id]?.nextOffset != null,
              rows: sideRows(pr).map((r) => {
                const state = r.live ? live(r.live) : null;
                return {
                  ...r,
                  selected:
                    v?.key === r.key ||
                    (!!r.id &&
                      v?.pid === pr.id &&
                      (v?.tid === r.id ||
                        (!!v?.sid && live(v.sid).thread === r.id))),
                  activity: state?.asks.length
                    ? "approval"
                    : state?.status === "running" ||
                        state?.status === "finishing"
                      ? "busy"
                      : undefined,
                };
              }),
            }))}
            opening={isAdd}
            onProject={(id) => {
              const pr = projects.find((x) => x.id === id);
              if (pr) navigateProject(pr);
            }}
            onThread={(id, key) => {
              const pr = projects.find((x) => x.id === id);
              if (pr) {
                const row = sideRows(pr, true).find((x) => x.key === key);
                if (row) goRow(pr, row);
              }
            }}
            onThreadAction={(id, key, action) => {
              const pr = projects.find((x) => x.id === id);
              if (pr) {
                const row = sideRows(pr, true).find((x) => x.key === key);
                if (row) threadAction(id, row.id, row.title, action);
              }
            }}
            onMore={(id) => {
              const offset = pages[id]?.nextOffset;
              if (offset != null) void page(id, offset);
            }}
            onOpen={() => void add()}
            onNew={newThread}
            onSearch={openSearch}
            onSkills={() => dialog("skills")}
            onAgents={() => dialog("agents")}
            onSettings={() => dialog("settings")}
          />
        </>
      )}
      <Conversation
        key={visibleView?.key || "empty"}
        v={visibleView}
        composeFocus={
          focusConversation?.key === visibleView?.key
            ? focusConversation?.revision || 0
            : 0
        }
        consumeComposeFocus={() => setFocusConversation(null)}
        reviewing={reviews}
        openUsage={() => dialog("usage")}
        findBlocked={!!dlg}
        prepareFind={() => {
          if (window.innerWidth <= 750) openNav(false);
        }}
        favorite={!!ui.favoriteThreads?.includes(dk)}
        hidden={!!ui.archivedThreads?.includes(dk)}
        projectOpening={isAdd}
        project={
          p ? { ...p, name: ui.projectLabels?.[p.id] || p.name } : undefined
        }
        draft={draft}
        change={(text) => editDraft(dk, text, v?.key)}
        act={execute}
        resume={() => void execute()}
        release={() => void release()}
        review={() => setReviews((x) => !x)}
        openProject={() => void add()}
        prev={() => void previous()}
        historyBusy={!!historyBusy[sel]}
        queue={ui.queuedDrafts?.[dk] || []}
        queueItem={enqueue}
        unqueue={unqueue}
        startQueue={() => void manualQueue()}
        queueBusy={!!v?.sid && queueLocks.current.has(v.sid)}
        pauseQueue={(sid) => {
          armed.current.delete(sid);
          queueDue.current.delete(sid);
        }}
        manage={(action) => {
          if (v && p) {
            const tid = v.tid || (v.sid && live(v.sid).thread);
            if (tid)
              threadAction(
                p.id,
                tid,
                v.label || (v.sid && live(v.sid).title) || "会话",
                action,
              );
          }
        }}
      />
      {reviews && p && (
        <ReviewPane
          key={p.id}
          project={p}
          close={() => setReviews(false)}
          onNote={(s) => {
            editDraft(dk, (draft ? draft + "\n\n" : "") + s, v?.key);
            document
              .querySelector<HTMLTextAreaElement>(
                '[data-testid="composer-input"]',
              )
              ?.focus();
          }}
        />
      )}
      {problem && (
        <div className="toast" role="alert">
          {problem}
          <IB n="close" label="关闭提示" onClick={() => fail("")} />
        </div>
      )}
      {p && dlg === "usage" && (
        <UsagePanel
          key={pid + ":" + sel}
          projectId={p.id}
          threadId={v?.tid || (v?.sid && live(v.sid).thread) || undefined}
          close={() => dialog("")}
        />
      )}
      {p && (dlg === "skills" || dlg === "agents") && (
        <Extensions
          key={pid + sel + dlg}
          projectId={p.id}
          threadId={v?.tid || (v?.sid && live(v.sid).thread) || undefined}
          mode={dlg}
          onClose={() => dialog("")}
        />
      )}
      {dlg === "search" && (
        <Dialog
          label="查找会话"
          size="regular"
          description="按标题查找已载入的会话。"
          close={() => dialog("")}
        >
          <label className="search-box">
            <Icon n="search" />
            <input
              autoFocus
              aria-label="筛选已载入的会话"
              placeholder="按名称查找已载入的会话"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
          </label>
          <label className="search-hidden">
            <input
              type="checkbox"
              checked={showHidden}
              onChange={(e) => setShowHidden(e.target.checked)}
            />
            包含在桌面隐藏的会话
          </label>
          <div className="search-results">
            {projects.flatMap((pr) =>
              sideRows(pr, showHidden)
                .filter((r) =>
                  r.title.toLowerCase().includes(filter.toLowerCase()),
                )
                .map((r) => (
                  <button key={r.key} onClick={() => goRow(pr, r)}>
                    <span>{r.title}</span>
                    <small>{ui.projectLabels?.[pr.id] || pr.name}</small>
                  </button>
                )),
            )}
            {!projects.some((pr) =>
              sideRows(pr, showHidden).some((r) =>
                r.title.toLowerCase().includes(filter.toLowerCase()),
              ),
            ) && <p className="minor">没有匹配的已载入会话。</p>}
            {projects.some((pr) => pages[pr.id]?.nextOffset != null) && (
              <button
                type="button"
                className="link"
                disabled={projects.some((pr) => pendingPages[pr.id])}
                onClick={async () => {
                  for (const pr of projects) {
                    const cursor = pages[pr.id]?.nextOffset;
                    if (cursor != null) await page(pr.id, cursor);
                  }
                }}
              >
                查找更早的会话
              </button>
            )}
          </div>
        </Dialog>
      )}
      {dlg === "manage" && mg && (
        <RenameDialog
          kind={mg.kind}
          name={menuName}
          targetName={mg.name}
          onName={setMenuName}
          busy={metaBusy}
          error={metaProblem}
          save={() => void rename()}
          close={() => dialog("")}
        />
      )}
      {dlg === "settings" && (
        <SettingsDialog
          theme={ui.theme || "system"}
          setTheme={(theme) => setLocal((old) => ({ ...old, theme }))}
          project={
            p
              ? { label: ui.projectLabels?.[p.id] || p.name, path: p.path }
              : undefined
          }
          settings={settings}
          busy={settingsBusy}
          error={settingsProblem}
          retry={() => setSettingsRetry((n) => n + 1)}
          close={() => dialog("")}
          onProfile={(id) => void saveProfile(id)}
          onPermission={(mode) => void changePermission(mode)}
          onReasoning={(id, effort) => void changeReasoning(id, effort)}
          onRenameProject={() => {
            if (p)
              editMeta("project", p.id, ui.projectLabels?.[p.id] || p.name);
          }}
        />
      )}
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
