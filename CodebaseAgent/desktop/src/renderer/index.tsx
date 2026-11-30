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
import { Extensions, FileReference, InlineReferences } from "./Extensions";
import { ReviewPane, errText } from "./review";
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
const newView = (p: string): View => ({ key: "new:" + p, pid: p });
const byThread = (p: string, t: string) => p + ":" + t;
const effortOf = (r: unknown) => {
  if (typeof r === "string") return r;
  if (r && typeof r === "object") {
    const v = r as { mode?: string; effort?: string };
    return v.mode === "off"
      ? "none"
      : v.mode === "service_default"
        ? "service_default"
        : v.effort || v.mode || "";
  }
  return "";
};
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
  openProject,
  prev,
  historyBusy,
  queue,
  queueItem,
  unqueue,
  startQueue,
  queueBusy,
  manage,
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
  openProject: () => void;
  prev: () => void;
  historyBusy: boolean;
  queue: string[];
  queueItem: (s: string) => void;
  unqueue: (n: number) => void;
  startQueue: () => void;
  queueBusy: boolean;
  manage: () => void;
  pauseQueue: (id: string) => void;
}) {
  const s = useLive(v?.sid),
    [visible, setVisible] = useState(64),
    [approving, setApproving] = useState<number[]>([]),
    [localErr, showErr] = useState("");
  const near = useRef(true),
    sc = useRef<HTMLDivElement>(null),
    input = useRef<HTMLTextAreaElement>(null),
    prevHeight = useRef<number | null>(null);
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
  useEffect(() => {
    near.current = true;
    setVisible(64);
    showErr("");
    setApproving([]);
    prevHeight.current = null;
  }, [v?.key]);
  useLayoutEffect(() => {
    if (!sc.current) return;
    if (prevHeight.current !== null && !historyBusy) {
      sc.current.scrollTop += sc.current.scrollHeight - prevHeight.current;
      prevHeight.current = null;
    } else if (near.current) sc.current.scrollTop = sc.current.scrollHeight;
  }, [count, s.preview, s.process, visible, historyBusy, v?.key]);
  const send = () => {
    if (!draft.trim() || !project || waiting || s.status === "finishing")
      return;
    showErr("");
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
  const baseFirst = Math.max(0, count - visible);
  return (
    <main
      className={"conversation" + (empty ? " fresh" : "")}
      aria-label="对话"
    >
      <div className="thread-head">
        <div className="title-block">
          <h1 title={title}>{title}</h1>
          {project && <span title={project.path}>{project.name}</span>}
        </div>
        <div className="grow" />
        {(v?.tid || s.thread) && (
          <IB n="more" label="整理当前会话" onClick={manage} />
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
        <IB
          n="diff"
          label="查看更改"
          test="review-toggle"
          disabled={!project}
          onClick={review}
        />
      </div>
      {empty ? (
        <section className="welcome">
          <Mark large />
          <h2>{project ? "从哪里开始？" : "打开一个项目"}</h2>
          <p>
            {project ? project.name : "选择本地文件夹，开始和 CBA 一起工作。"}
          </p>
          {!project && (
            <button className="welcome-pick" onClick={openProject}>
              <Icon n="folder" size={15} />
              选择文件夹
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
            near.current = a.scrollHeight - a.scrollTop - a.clientHeight < 90;
          }}
        >
          <div className="transcript">
            {(baseFirst > 0 || v?.base?.before != null) && (
              <button
                className="link older"
                disabled={historyBusy}
                data-testid="thread-history-more"
                onClick={() => {
                  if (sc.current) prevHeight.current = sc.current.scrollHeight;
                  near.current = false;
                  if (baseFirst > 0) setVisible((n) => n + 64);
                  else {
                    setVisible((n) => n + 64);
                    prev();
                  }
                }}
              >
                {historyBusy ? "正在读取…" : "查看更早的记录"}
              </button>
            )}
            {history.slice(baseFirst, history.length).map((m, i) => (
              <Message key={"h" + m.id + ":" + i} item={m} />
            ))}
            {s.messages
              .slice(Math.max(0, baseFirst - history.length))
              .map((m) => (
                <Message key={m.id} item={m} />
              ))}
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
              <article className="message assistant preview">
                <Rich text={s.preview} />
              </article>
            )}
            {(running || s.outcome) && (
              <p
                className={"fact " + (running ? "working" : "")}
                aria-live="polite"
              >
                {statusLabel(s)}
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
      <div className="composer-wrap">
        <div className="composer-inner">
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
                    disabled={queueBusy || waiting || (!s.thread && !v?.tid)}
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
          {(v?.error || s.notice || localErr) && (
            <p className="inline-error" role="alert">
              {v?.error || s.notice || localErr}
            </p>
          )}
          {s.asks.map((a) => (
            <Ask
              key={a.request_id}
              a={a}
              disabled={approving.includes(a.request_id)}
              answer={(d) => void answer(a.request_id, d)}
            />
          ))}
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
              rows={2}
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
              <span className="local-chip">
                <Icon n="terminal" size={14} />
                本地
              </span>
              {running && (
                <span className="minor">
                  {s.asks.length ? "等待审批" : "执行中"}
                </span>
              )}
              <span className="grow" />
              {running && (
                <button
                  type="button"
                  className="queue-add"
                  data-testid="queue-add"
                  disabled={
                    waiting || !draft.trim() || s.status === "finishing"
                  }
                  onClick={() => queueItem(draft)}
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
                aria-label={running ? "插入指示" : "发送"}
                title={running ? "插入指示" : "发送"}
                disabled={
                  !project ||
                  waiting ||
                  historyBusy ||
                  !draft.trim() ||
                  s.status === "finishing"
                }
              >
                <Icon n="send" size={16} />
              </button>
            </div>
          </form>
          <div className="compose-foot">
            <span>
              <span className={"dot " + (hasOwner ? "ready" : "")} />
              {hasOwner ? "已连接本地 CBA" : readOnly ? "只读" : "本地工作区"}
            </span>
            <span>Shift + Enter 换行</span>
          </div>
        </div>
      </div>
    </main>
  );
}
function App() {
  const [hydrated, setHydrated] = useState(false);
  const [metaBusy, workingMeta] = useState(false),
    [metaProblem, flagMeta] = useState("");
  const [mg, setMg] = useState<{
      kind: "thread" | "project";
      id: string;
      name: string;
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
      "" | "search" | "settings" | "skills" | "agents" | "manage"
    >(""),
    [filter, setFilter] = useState(""),
    [settings, setSettings] = useState<Settings | null>(null),
    [settingsBusy, setSettingsBusy] = useState(false),
    [settingsProblem, setSettingsProblem] = useState(""),
    [problem, fail] = useState(""),
    [isAdd, adding] = useState(false),
    [historyBusy, busyHist] = useState<Record<string, boolean>>({}),
    [, revision] = useState(0);
  const viewRefs = useRef(views);
  viewRefs.current = views;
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
    freshKey = p ? "new:" + p.id : "",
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
  const navigateProject = (pr: Project) => {
    setPid(pr.id);
    const v = blankFor(pr.id);
    setViews((old) => ({ ...old, [v.key]: old[v.key] || v }));
    select(v.key);
    if (window.innerWidth <= 750) openNav(false);
  };
  const newThread = () => {
    if (!p) return;
    navigateProject(p);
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
  }, [dlg, pid]);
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
    select(key);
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
  const editMeta = (kind: "thread" | "project", id: string, name: string) => {
    flagMeta("");
    setMg({ kind, id, name });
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
    if (!p) return;
    workingMeta(true);
    try {
      const tid = mg.id.slice(p.id.length + 1),
        r = await api.renameThread(p.id, tid, label);
      setViews((vs) =>
        Object.fromEntries(
          Object.entries(vs).map(([key, v]) => [
            key,
            v.pid === p.id &&
            (v.tid === tid || (v.sid && live(v.sid).thread === tid))
              ? { ...v, label: r.title }
              : v,
          ]),
        ),
      );
      setPages((ps) =>
        ps[p.id]
          ? {
              ...ps,
              [p.id]: {
                ...ps[p.id],
                threads: ps[p.id].threads.map((t) =>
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
      select(row.key);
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
          <nav className="sidebar" aria-label="项目与会话">
            <header className="brand">
              <Mark />
              <strong>CBA</strong>
              <span>Desktop</span>
            </header>
            <div className="nav-primary">
              <button
                disabled={!p}
                onClick={newThread}
                data-testid="new-thread"
              >
                <Icon n="compose" />
                新建对话
              </button>
              <button onClick={openSearch}>
                <Icon n="search" />
                查找会话
                <kbd>
                  {navigator.platform.toLowerCase().includes("mac")
                    ? "⌘ K"
                    : "Ctrl K"}
                </kbd>
              </button>
            </div>
            <div className="project-label">
              项目
              <span className="grow" />
              <IB
                n="plus"
                label="打开项目"
                test="project-open"
                disabled={isAdd}
                onClick={() => void add()}
              />
            </div>
            <div className="project-list">
              {projects.map((pr) => (
                <div className="project-group" key={pr.id}>
                  <button
                    data-testid={"project-" + pr.id}
                    title={pr.path}
                    className={
                      "project-row" + (pid === pr.id ? " current" : "")
                    }
                    onClick={() => navigateProject(pr)}
                  >
                    <Icon n="folder" />
                    <span>{ui.projectLabels?.[pr.id] || pr.name}</span>
                    <Icon n={pid === pr.id ? "down" : "right"} size={12} />
                  </button>
                  {pid === pr.id && (
                    <div className="thread-list">
                      {sideRows(pr).map((row) => {
                        const st = row.live ? live(row.live) : null;
                        const here =
                          v?.key === row.key ||
                          (!!row.id &&
                            (v?.tid === row.id ||
                              (v?.sid && live(v.sid).thread === row.id)));
                        return (
                          <div className="thread-wrap" key={row.key}>
                            <button
                              className={
                                "thread-row" + (here ? " selected" : "")
                              }
                              aria-current={here ? "page" : undefined}
                              title={row.title}
                              data-testid={
                                row.id ? "thread-" + row.id : "live-" + row.live
                              }
                              key={row.key}
                              onClick={() => goRow(pr, row)}
                            >
                              <span>
                                {row.favorite ? "★ " : ""}
                                {row.title}
                              </span>
                              {st &&
                              (st.asks.length ||
                                st.status === "running" ||
                                st.status === "finishing") ? (
                                <small
                                  className={
                                    "activity-dot" +
                                    (st.asks.length ? " ask" : "")
                                  }
                                  title={statusLabel(st)}
                                  aria-label={statusLabel(st)}
                                >
                                  {st.asks.length ? "待批" : ""}
                                </small>
                              ) : null}
                            </button>
                            {row.id && (
                              <button
                                type="button"
                                className="thread-more ib"
                                aria-label={"整理会话 " + row.title}
                                onClick={() =>
                                  editMeta("thread", row.meta, row.title)
                                }
                              >
                                <Icon n="more" size={14} />
                              </button>
                            )}
                          </div>
                        );
                      })}
                      {!sideRows(pr).length && (
                        <p className="sidebar-empty">
                          {pendingPages[pr.id] ? "读取中…" : "还没有对话"}
                        </p>
                      )}
                      {pages[pr.id]?.nextOffset != null && (
                        <button
                          className="link"
                          disabled={pendingPages[pr.id]}
                          onClick={() =>
                            void page(pr.id, pages[pr.id].nextOffset!)
                          }
                        >
                          载入更多
                        </button>
                      )}
                    </div>
                  )}
                </div>
              ))}
            </div>
            <footer className="nav-footer">
              {p && (
                <div className="nav-tools">
                  <button data-testid="skills" onClick={() => dialog("skills")}>
                    <Icon n="layers" size={15} />
                    技能
                  </button>
                  <button
                    data-testid="child-agents"
                    onClick={() => dialog("agents")}
                  >
                    <Icon n="branch" size={15} />
                    子代理
                  </button>
                </div>
              )}
              <button data-testid="settings" onClick={() => dialog("settings")}>
                <Icon n="settings" />
                设置
              </button>
            </footer>
          </nav>
        </>
      )}
      <Conversation
        v={visibleView}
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
        manage={() => {
          if (v)
            editMeta(
              "thread",
              dk,
              v.label || (v.sid && live(v.sid).title) || "会话",
            );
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
        <Dialog label="查找会话" close={() => dialog("")}>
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
                    <small>{pr.name}</small>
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
        <Dialog
          label={mg.kind === "thread" ? "整理会话" : "整理项目"}
          close={() => dialog("")}
        >
          <div className="settings-body">
            <form
              className="name-form"
              onSubmit={(e) => {
                e.preventDefault();
                void rename();
              }}
            >
              <label>
                {mg.kind === "thread" ? "共享会话标题" : "桌面显示名称"}
                <input
                  maxLength={mg.kind === "thread" ? 112 : 400}
                  value={menuName}
                  autoFocus
                  onChange={(e) => setMenuName(e.target.value)}
                />
              </label>
              <button disabled={metaBusy} className="primary">
                保存名称
              </button>
            </form>
            {metaProblem && (
              <p role="alert" className="inline-error">
                {metaProblem}
              </p>
            )}
            {mg.kind === "thread" && (
              <div className="organize-actions">
                {(["favoriteThreads", "archivedThreads"] as const).map(
                  (k, i) => {
                    const active = ui[k]?.includes(mg.id) || false;
                    return (
                      <button
                        key={k}
                        aria-pressed={active}
                        onClick={() => {
                          setLocal((o) => ({
                            ...o,
                            [k]: active
                              ? (o[k] || []).filter((id) => id !== mg.id)
                              : [...(o[k] || []), mg.id],
                          }));
                          dialog("");
                        }}
                      >
                        {i
                          ? active
                            ? "在侧栏恢复显示"
                            : "在桌面隐藏"
                          : active
                            ? "取消收藏"
                            : "收藏会话"}
                      </button>
                    );
                  },
                )}
              </div>
            )}
            <p className="minor">
              {mg.kind === "thread"
                ? "标题和 CLI 共用。收藏和隐藏仅影响桌面导航，不删除历史。"
                : "项目名称仅用于桌面显示，不改磁盘目录。"}
            </p>
          </div>
        </Dialog>
      )}
      {dlg === "settings" && (
        <Dialog label="设置" close={() => dialog("")}>
          <div className="settings-body">
            <h3>外观</h3>
            <div className="themes">
              {(["system", "light", "dark"] as const).map((t, i) => (
                <button
                  key={t}
                  className={(ui.theme || "system") === t ? "selected" : ""}
                  aria-pressed={(ui.theme || "system") === t}
                  onClick={() => setLocal((o) => ({ ...o, theme: t }))}
                >
                  <Icon n={(["screen", "sun", "moon"] as const)[i]} />
                  {["跟随系统", "浅色", "深色"][i]}
                </button>
              ))}
            </div>
            {p && (
              <>
                <h3>模型与权限</h3>
                {settingsProblem && (
                  <p role="alert" className="inline-error">
                    {settingsProblem}
                  </p>
                )}
                {settings ? (
                  <>
                    <label className="setting-row">
                      默认模型配置
                      <select
                        disabled={
                          settingsBusy || settings.profiles.length === 0
                        }
                        value={settings.defaultProfile || ""}
                        onChange={(e) => void saveProfile(e.target.value)}
                      >
                        <option value="" disabled>
                          未选择
                        </option>
                        {settings.profiles.map((pr) => (
                          <option key={pr.id} value={pr.id}>
                            {pr.id} · {pr.model}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label className="setting-row">
                      新会话默认权限
                      <select
                        disabled={settingsBusy}
                        value={settings.permission}
                        onChange={(e) => void changePermission(e.target.value)}
                      >
                        {["ask", "auto", "full_access"].map((x, i) => (
                          <option key={x} value={x}>
                            {
                              [
                                "询问 · Ask",
                                "自动 · Auto",
                                "完全访问 · Full access",
                              ][i]
                            }
                          </option>
                        ))}
                      </select>
                    </label>
                    {!settings.profiles.length && (
                      <p className="minor">
                        还没有可见的模型配置。请先在 CBA CLI/TUI
                        配置接入和模型，再重新打开设置。
                      </p>
                    )}
                    <p className="minor">
                      仅影响新会话，与 CLI 共享。放宽权限前系统会再次确认。
                    </p>
                    {settings.profiles
                      .filter((x) => x.id === settings.defaultProfile)
                      .map((x) => (
                        <div className="model-details" key={x.id}>
                          {[
                            ["接入", x.service],
                            ["后端", x.backend],
                            ["协议", x.protocol],
                            ["推理配置", effortOf(x.reasoning)],
                          ]
                            .filter((pair) => pair[1])
                            .map(([l, t]) => (
                              <div key={l}>
                                <span>{l}</span>
                                <code>{t}</code>
                              </div>
                            ))}
                          {x.credentialStatus && (
                            <p
                              className={
                                "credential-help " +
                                (x.credentialStatus === "env_missing"
                                  ? "missing"
                                  : "")
                              }
                            >
                              {
                                {
                                  env_missing:
                                    "桌面进程未继承此模型所需的环境凭据。请配置后从相同环境重新打开 Desktop。",
                                  unverified: "凭据尚未验证，未发起联网测试。",
                                  not_required:
                                    "此接入不要求环境凭据，未发起联网测试。",
                                  unknown: "无法离线判断此接入的凭据状态。",
                                }[x.credentialStatus]
                              }
                            </p>
                          )}
                          {!!x.reasoningLevels?.length && (
                            <label className="setting-row">
                              推理等级
                              <select
                                value={effortOf(x.reasoning)}
                                disabled={settingsBusy}
                                onChange={(e) =>
                                  void changeReasoning(x.id, e.target.value)
                                }
                              >
                                {!x.reasoningLevels.includes(
                                  effortOf(x.reasoning),
                                ) && (
                                  <option
                                    value={effortOf(x.reasoning)}
                                    disabled
                                  >
                                    {effortOf(x.reasoning) || "服务默认"}
                                  </option>
                                )}
                                {x.reasoningLevels.map((l) => (
                                  <option key={l}>{l}</option>
                                ))}
                              </select>
                            </label>
                          )}
                        </div>
                      ))}
                  </>
                ) : (
                  settingsBusy && <p className="minor">正在读取本地配置…</p>
                )}
                <h3>工作区</h3>
                <div className="setting-row path-row">
                  <span>{p.name}</span>
                  <code>{p.path}</code>
                </div>
                <button
                  data-testid="project-rename"
                  onClick={() =>
                    editMeta(
                      "project",
                      p.id,
                      ui.projectLabels?.[p.id] || p.name,
                    )
                  }
                >
                  设置项目显示名称
                </button>
                <p className="minor">已有的 Git 工作树可以作为独立项目打开。</p>
              </>
            )}
          </div>
        </Dialog>
      )}
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
