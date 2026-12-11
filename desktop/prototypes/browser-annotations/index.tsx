import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Icon, type IconName } from "../../src/renderer/parts";
import { Divider } from "../../src/renderer/resize";
import { PrototypeComposerToolbar } from "./PrototypeComposerToolbar";
import { targets, exampleNotes, type Note } from "./fixture";
import "../../src/renderer/style.css";
import "../../src/renderer/workspace-polish.css";
import "../../src/renderer/nav-polish.css";
import "../../src/renderer/right-workspace.css";
import "../../src/renderer/composer-toolbar.css";
import "../../src/renderer/image-attachments.css";
import "./prototype.css";

type Rect = { x: number; y: number; width: number; height: number };
type Edit = {
  id?: number;
  target: string;
  text: string;
  returnToPicking: boolean;
};
type Sent = {
  id: number;
  text: string;
  notes: Note[];
  time: string;
  screenshot?: string;
};
function ScreenshotPreview({ src, close }: { src: string; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  return (
    <dialog
      ref={dialog}
      className="history-image-viewer"
      aria-label="网页截图预览"
      onCancel={close}
    >
      <header className="history-image-viewer-toolbar">
        <span className="history-image-counter">网页截图</span>
        <Tool icon="close" label="关闭截图预览" onClick={close} />
      </header>
      <div className="history-image-viewer-content prototype-screenshot-stage">
        <img src={src} alt="批注来源网页的截图" />
      </div>
    </dialog>
  );
}
function AnnotationIcon({ kind }: { kind: "trash" | "eye" | "grip" }) {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {kind === "trash" ? (
        <>
          <path d="M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6m4-6v6" />
        </>
      ) : kind === "eye" ? (
        <>
          <path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7S2 12 2 12Z" />
          <circle cx="12" cy="12" r="3" />
        </>
      ) : (
        <>
          {[8, 16].flatMap((x) =>
            [5, 12, 19].map((y) => (
              <circle key={`${x}-${y}`} cx={x} cy={y} r="1" />
            )),
          )}
        </>
      )}
    </svg>
  );
}
function Tool({
  icon,
  label,
  onClick,
  disabled,
  pressed,
}: {
  icon: IconName | "trash" | "eye";
  label: string;
  onClick?: () => void;
  disabled?: boolean;
  pressed?: boolean;
}) {
  return (
    <button
      type="button"
      className="ib"
      title={label}
      aria-label={label}
      aria-pressed={pressed}
      disabled={disabled}
      onClick={onClick}
    >
      {icon === "trash" || icon === "eye" ? (
        <AnnotationIcon kind={icon} />
      ) : (
        <Icon n={icon} size={16} />
      )}
    </button>
  );
}
function App() {
  const [picking, setPicking] = useState(false);
  const [notes, setNotes] = useState<Note[]>([]);
  const [attached, setAttached] = useState<number[]>([]);
  const [edit, setEdit] = useState<Edit | null>(null);
  const [hidden, setHidden] = useState(false);
  const [hoverTarget, setHoverTarget] = useState<string | null>(null);
  const [preview, setPreview] = useState<number | null>(null);
  const [rects, setRects] = useState<Record<string, Rect>>({});
  const [area, setArea] = useState({ width: 600, height: 600 });
  const [text, setText] = useState("");
  const [sent, setSent] = useState<Sent[]>([]);
  const [screenshotPreview, setScreenshotPreview] = useState<string>();
  const [count, setCount] = useState(0);
  const [nickname, setNickname] = useState("");
  const [shownName, setShownName] = useState("");
  const [version, setVersion] = useState(1);
  const [theme, setTheme] = useState("light");
  const [nav, setNav] = useState(true);
  const [wide, setWide] = useState(false);
  const [width, setWidth] = useState<number>();
  const [toast, setToast] = useState("");
  const [help, setHelp] = useState(false);
  const [bar, setBar] = useState({ x: 0, y: 0 });
  const drag = useRef<{ x: number; y: number; bx: number; by: number } | null>(
    null,
  );
  const viewport = useRef<HTMLDivElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const timeline = useRef<HTMLDivElement>(null);
  const attachedNotes = notes.filter((n) => attached.includes(n.id));
  const notify = (value: string) => setToast(value);
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 3500);
    return () => clearTimeout(t);
  }, [toast]);
  useLayoutEffect(() => {
    const measure = () => {
      const host = viewport.current;
      if (!host) return;
      const box = host.getBoundingClientRect();
      setArea({ width: box.width, height: box.height });
      const next: Record<string, Rect> = {};
      page.current
        ?.querySelectorAll<HTMLElement>("[data-pick]")
        .forEach((el) => {
          const r = el.getBoundingClientRect();
          next[el.dataset.pick!] = {
            x: r.x - box.x,
            y: r.y - box.y,
            width: r.width,
            height: r.height,
          };
        });
      setRects(next);
    };
    measure();
    const ro = new ResizeObserver(measure);
    if (viewport.current) ro.observe(viewport.current);
    if (page.current) ro.observe(page.current);
    viewport.current?.addEventListener("scroll", measure, true);
    window.addEventListener("resize", measure);
    return () => {
      ro.disconnect();
      viewport.current?.removeEventListener("scroll", measure, true);
      window.removeEventListener("resize", measure);
    };
  }, [wide, nav, version]);
  const endEdit = () => {
    if (!edit) return;
    setPicking(edit.returnToPicking);
    setEdit(null);
    setHoverTarget(null);
  };
  useEffect(() => {
    if (!edit) return;
    const cancelOutside = (event: MouseEvent) => {
      const card = editor.current?.closest(".annotation-editor");
      if (!(event.target instanceof Node) || card?.contains(event.target))
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
      endEdit();
    };
    document.addEventListener("click", cancelOutside, true);
    return () => document.removeEventListener("click", cancelOutside, true);
  }, [edit]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        e.preventDefault();
        if (edit) endEdit();
        else {
          setPicking(false);
          setPreview(null);
          setHelp(false);
        }
      }
      if (e.ctrlKey && e.shiftKey && e.code === "Period") {
        e.preventDefault();
        if (!edit) setPicking((p) => !p);
      }
    };
    const release = () => {
      drag.current = null;
    };
    window.addEventListener("keydown", key);
    window.addEventListener("blur", release);
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("blur", release);
    };
  }, [edit]);
  useEffect(() => {
    if (edit) editor.current?.focus();
  }, [edit?.target, edit?.id]);
  useEffect(() => {
    timeline.current?.scrollTo({
      top: timeline.current.scrollHeight,
      behavior: "smooth",
    });
  }, [sent]);
  function startEdit(target: string, note?: Note) {
    if (edit) return;
    if (note && note.version !== version) {
      notify("来源页面已刷新，无法原位编辑；你仍可阅读、移除或发送这条批注。");
      return;
    }
    if (!note && notes.length >= 5) {
      notify("最多保留 5 条未发送批注，请先发送或删除。");
      return;
    }
    setHidden(false);
    setPreview(null);
    setHoverTarget(null);
    page.current
      ?.querySelector<HTMLElement>(`[data-pick="${target}"]`)
      ?.scrollIntoView({ block: "nearest", behavior: "instant" });
    setEdit({
      id: note?.id,
      target,
      text: note?.text || "",
      returnToPicking: picking,
    });
  }
  function save() {
    if (!edit?.text.trim()) return;
    const note: Note = {
      id: edit.id ?? Math.max(0, ...notes.map((n) => n.id)) + 1,
      target: edit.target,
      ...targets[edit.target],
      text: edit.text.trim(),
      version,
    };
    setNotes((old) =>
      edit.id ? old.map((n) => (n.id === edit.id ? note : n)) : [...old, note],
    );
    setAttached((old) => (old.includes(note.id) ? old : [...old, note.id]));
    endEdit();
  }
  function remove(id: number) {
    setNotes((old) => old.filter((n) => n.id !== id));
    setAttached((old) => old.filter((n) => n !== id));
    setPreview(null);
    if (edit?.id === id) endEdit();
  }
  function attach() {
    setAttached(notes.map((n) => n.id));
    setPicking(false);
    setPreview(null);
    notify("批注已附入输入框，可补充文字后发送。");
  }
  function send() {
    if (edit || (!text.trim() && !attachedNotes.length)) return;
    setSent((old) => [
      ...old,
      {
        id: Date.now(),
        text: text.trim(),
        notes: attachedNotes.map((n) => ({ ...n })),
        screenshot: attachedNotes.length ? "./assets/webpage.png" : undefined,
        time: new Date().toLocaleTimeString("zh-CN", {
          hour: "2-digit",
          minute: "2-digit",
        }),
      },
    ]);
    setNotes((old) => old.filter((n) => !attached.includes(n.id)));
    setAttached([]);
    setText("");
  }
  function reload() {
    if (edit) {
      notify("请先保存或取消正在编辑的批注。");
      return;
    }
    setVersion((v) => v + 1);
    setNotes((old) => old.filter((n) => attached.includes(n.id)));
    setPicking(false);
    setCount(0);
    setShownName("");
    setNickname("");
    notify("页面已刷新；已附入输入框的批注保留，原位编辑已失效。");
  }
  function reset(seed = false) {
    setEdit(null);
    setPicking(seed);
    setNotes(seed ? exampleNotes.map((n) => ({ ...n, version })) : []);
    setAttached(seed ? exampleNotes.map((n) => n.id) : []);
    setSent([]);
    setText("");
    setCount(0);
    setNickname("");
    setShownName("");
    setPreview(null);
    setHidden(false);
    setBar({ x: 0, y: 0 });
  }
  function cards(rows: Note[], mutable = false) {
    return (
      <div className="annotation-cards">
        {rows.map((n) => (
          <article className="annotation-row" key={n.id}>
            <div className="annotation-thumbnail">
              <img
                src={`./assets/${n.target}.png`}
                alt={`${n.label}的元素缩略图`}
              />
              <span>{n.id}</span>
            </div>
            <div className="annotation-row-content">
              <div className="annotation-meta">
                <code>{n.tag}</code>
                <span>{n.label}</span>
              </div>
              <p>{n.text}</p>
              {n.version !== version && mutable && (
                <small>来源页面已变化</small>
              )}
            </div>
            {mutable && (
              <div className="annotation-row-actions">
                <Tool
                  icon="pencil"
                  label={`编辑批注 ${n.id}`}
                  disabled={!!edit}
                  onClick={() => startEdit(n.target, n)}
                />
                <Tool
                  icon="trash"
                  label={`删除批注 ${n.id}`}
                  disabled={!!edit}
                  onClick={() => remove(n.id)}
                />
              </div>
            )}
          </article>
        ))}
      </div>
    );
  }
  const editRect = edit ? rects[edit.target] : undefined;
  const editorWidth = Math.min(320, area.width - 24);
  const editorX = editRect
    ? Math.max(12, Math.min(editRect.x, area.width - editorWidth - 12))
    : 12;
  const editorY = editRect
    ? Math.max(
        12,
        Math.min(editRect.y + editRect.height + 10, area.height - 208),
      )
    : 12;
  const visible = (r?: Rect) => r && r.y + r.height > 0 && r.y < area.height;
  const highlight = edit
    ? editRect
    : hoverTarget
      ? rects[hoverTarget]
      : undefined;

  return (
    <>
      <div className="prototype-strip">
        <span>
          <b>交互稿</b>
          <span>浏览器批注</span>
        </span>
        <div>
          <button onClick={() => reset(true)}>载入示例</button>
          <button onClick={() => reset()}>重新体验</button>
          <button
            onClick={() => setTheme((t) => (t === "light" ? "dark" : "light"))}
          >
            {theme === "light" ? "深色" : "浅色"}
          </button>
          <button aria-expanded={help} onClick={() => setHelp(!help)}>
            交互说明
          </button>
        </div>
      </div>
      <main
        className={`app prototype-app ${nav ? "nav-on" : ""} review-on`}
        data-right-expanded={wide}
        style={
          {
            "--userreview": width ? `${width}px` : "52vw",
          } as React.CSSProperties
        }
      >
        <button
          className="ib sidebar-toggle"
          aria-label="切换侧栏"
          onClick={() => setNav(!nav)}
        >
          <Icon n="side" />
        </button>
        {nav && (
          <nav className="sidebar nav-workbench">
            <div className="nav-chrome">Clew</div>
            <div className="nav-primary">
              <button disabled>
                <Icon n="compose" />
                新建对话
              </button>
              <button disabled>
                <Icon n="search" />
                查找会话<kbd>Ctrl K</kbd>
              </button>
            </div>
            <div className="nav-project-heading">
              <h2>项目</h2>
              <span className="grow" />
              <Tool icon="plus" label="打开项目（原型外）" disabled />
            </div>
            <div className="project-list">
              <section className="project-group">
                <div className="nav-project-wrap">
                  <button className="project-row" aria-current="true">
                    <span className="nav-project-icon">
                      <Icon n="folder-open" size={15} />
                    </span>
                    AgentLab
                  </button>
                </div>
                <div className="thread-list">
                  <div className="nav-thread-wrap active">
                    <button className="thread-row selected">
                      <span className="nav-thread-title">浏览器批注交互</span>
                    </button>
                  </div>
                  <div className="nav-thread-wrap">
                    <button className="thread-row" disabled>
                      模型服务设置
                    </button>
                  </div>
                </div>
              </section>
            </div>
            <div className="grow" />
            <div className="nav-footer">
              <button onClick={() => setHelp(true)}>
                <Icon n="settings" />
                原型说明
              </button>
            </div>
          </nav>
        )}
        <section className="conversation" hidden={wide}>
          <header className="thread-head">
            <div className="title-block">
              <h1>浏览器批注交互</h1>
              <span className="active-project">AgentLab</span>
            </div>
            <Tool icon="more" label="更多（原型外）" disabled />
          </header>
          <div className="conversation-content">
            <div className="timeline" ref={timeline}>
              <div className="transcript">
                <article className="message user">
                  <div className="rich">
                    <p>帮我看看这个页面，我会直接标出需要调整的位置。</p>
                  </div>
                </article>
                <article className="message assistant">
                  <div className="rich">
                    <p>
                      页面已在右侧打开。你可以点选元素、写下批注，再和文字一起发送。
                    </p>
                  </div>
                  <div className="prototype-page-link">
                    <Icon n="globe" size={14} />
                    browser-test.html
                  </div>
                </article>
                {sent.map((s) => (
                  <article key={s.id} className="message user sent-message">
                    {s.text && (
                      <div className="rich sent-text">
                        <p>{s.text}</p>
                      </div>
                    )}
                    {s.screenshot && (
                      <div className="history-image-strip sent-screenshot-strip">
                        <button
                          className="history-image-tile"
                          aria-label="查看批注网页截图"
                          onClick={() => setScreenshotPreview(s.screenshot)}
                        >
                          <img
                            className="history-image-thumbnail"
                            src={s.screenshot}
                            alt="批注网页截图"
                          />
                        </button>
                      </div>
                    )}
                    {!!s.notes.length && (
                      <div
                        className="annotation-chip-wrap sent-chip-wrap"
                        tabIndex={0}
                      >
                        <button className="annotation-chip">
                          <svg
                            aria-hidden="true"
                            width="13"
                            height="13"
                            viewBox="0 0 16 16"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="1.2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                          >
                            <path d="M3 2.5h10a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H8l-3 2.5v-2.5H3a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1Z" />
                            <path d="M5 5.5h6M5 8h4" />
                          </svg>
                          {s.notes.length} 条注释
                        </button>
                        <div className="annotation-popover sent-popover">
                          <div className="annotation-cards">
                            {s.notes.map((n) => (
                              <article className="annotation-row" key={n.id}>
                                <div className="annotation-row-content">
                                  <div className="annotation-meta">
                                    <code>{n.tag}</code>
                                    <span>{n.label}</span>
                                  </div>
                                  <p>{n.text}</p>
                                </div>
                              </article>
                            ))}
                          </div>
                        </div>
                      </div>
                    )}
                    <div className="message-time">{s.time}</div>
                  </article>
                ))}
              </div>
            </div>
            <div className="composer-wrap">
              <div className="composer-inner">
                <div className="composer-context">
                  <span>AgentLab</span>
                </div>
                <div className="composer composer-surface">
                  {!!attachedNotes.length && (
                    <div className="annotation-chip-wrap" tabIndex={0}>
                      <div className="annotation-chip">
                        <Icon n="reply" size={14} />
                        <button
                          className="chip-label"
                          aria-label="预览待发送批注"
                        >
                          {attachedNotes.length} 条注释
                        </button>
                        <Tool
                          icon="close"
                          label="移除批注附件，保留网页草稿"
                          disabled={!!edit}
                          onClick={() => setAttached([])}
                        />
                      </div>
                      <div className="annotation-popover">
                        {cards(attachedNotes, true)}
                      </div>
                    </div>
                  )}
                  <textarea
                    aria-label="聊天输入"
                    placeholder="向 Clew 描述任务…"
                    value={text}
                    onChange={(e) => setText(e.target.value)}
                    onKeyDown={(e) => {
                      if (
                        e.key === "Enter" &&
                        !e.shiftKey &&
                        !e.nativeEvent.isComposing
                      ) {
                        e.preventDefault();
                        send();
                      }
                    }}
                  />
                  <PrototypeComposerToolbar
                    notify={notify}
                    actions={
                      <button
                        className="round send"
                        aria-label="发送消息"
                        disabled={
                          !!edit || (!text.trim() && !attachedNotes.length)
                        }
                        onClick={send}
                      >
                        <Icon n="send" />
                      </button>
                    }
                  />
                </div>
              </div>
            </div>
          </div>
        </section>
        <dialog
          open
          className="right-workspace"
          data-expanded={wide}
          aria-label="网页工作区"
        >
          <header className="right-workspace-bar">
            <div className="right-workspace-tablist">
              <div className="right-workspace-tab" data-selected="true">
                <button role="tab" aria-selected="true">
                  <Icon n="globe" size={14} />
                  <span>browser-test.html</span>
                </button>
              </div>
            </div>
            <span className="grow" />
            <Tool
              icon={wide ? "collapse" : "expand"}
              label={wide ? "恢复分栏" : "展开网页"}
              disabled={!!edit}
              onClick={() => setWide(!wide)}
            />
          </header>
          <div className="browser-preview">
            <div className="browser-preview-tools">
              <Tool icon="back" label="后退" disabled />
              <Tool icon="forward" label="前进" disabled />
              <Tool icon="refresh" label="刷新网页" onClick={reload} />
              <button
                className="browser-ask-clew"
                aria-label="批注"
                aria-pressed={picking || !!edit}
                disabled={!!edit}
                onClick={() => {
                  setPicking(!picking);
                  setHoverTarget(null);
                  setPreview(null);
                }}
              >
                <Icon n="arrow" size={16} />
                <span>批注</span>
              </button>
              <form onSubmit={(e) => e.preventDefault()}>
                <input
                  aria-label="网页地址"
                  readOnly
                  value="preview://browser-test.html"
                />
              </form>
            </div>
            <div
              className="prototype-viewport"
              ref={viewport}
              data-picking={picking && !edit}
            >
              <div
                className="demo-page"
                ref={page}
                onPointerMove={(e) => {
                  if (!picking || edit) return;
                  const target = (e.target as HTMLElement).closest<HTMLElement>(
                    "[data-pick]",
                  );
                  setHoverTarget(target?.dataset.pick || null);
                }}
                onPointerLeave={() => setHoverTarget(null)}
                onClickCapture={(e) => {
                  if (!picking && !edit) return;
                  e.preventDefault();
                  e.stopPropagation();
                  if (edit) return;
                  const el = (e.target as HTMLElement).closest<HTMLElement>(
                    "[data-pick]",
                  );
                  if (el) startEdit(el.dataset.pick!);
                }}
              >
                <h1 data-pick="heading">Agent 操控实验室</h1>
                <p className="demo-intro">
                  本地测试，不联网，不提交数据。刷新将重置状态。
                </p>
                <section data-pick="card">
                  <h2>按钮测试</h2>
                  <button
                    data-pick="counter"
                    onClick={() => setCount((c) => c + 1)}
                  >
                    计数加一
                  </button>
                  <p>
                    计数：<span data-testid="counter-value">{count}</span>
                  </p>
                </section>
                <section>
                  <h2>输入测试</h2>
                  <form
                    onSubmit={(e) => {
                      e.preventDefault();
                      setShownName(nickname);
                    }}
                  >
                    <label htmlFor="demo-name">测试昵称</label>
                    <input
                      data-pick="nickname"
                      id="demo-name"
                      placeholder="输入测试昵称"
                      value={nickname}
                      onChange={(e) => setNickname(e.target.value)}
                    />
                    <button data-pick="submit">显示昵称</button>
                  </form>
                  <p>{shownName ? `你好，${shownName}` : "尚未输入"}</p>
                </section>
                <section>
                  <details>
                    <summary data-pick="details">展开隐藏说明</summary>
                    <p>这里可以验证展开内容、滚动页面和标记的位置变化。</p>
                  </details>
                </section>
                <footer>Browser interaction fixture · Clew</footer>
              </div>
              <div className="annotation-overlay" aria-label="页面批注">
                {visible(highlight) && (picking || edit) && (
                  <div
                    className="annotation-highlight"
                    style={{
                      left: highlight!.x,
                      top: highlight!.y,
                      width: highlight!.width,
                      height: highlight!.height,
                    }}
                  />
                )}
                {!hidden &&
                  (picking || edit) &&
                  notes
                    .filter((n) => n.version === version)
                    .map((n) => {
                      const r = rects[n.target];
                      if (!visible(r)) return null;
                      const x = Math.max(
                        6,
                        Math.min(r.x + r.width - 8, area.width - 36),
                      );
                      const y = Math.max(4, r.y - 10);
                      return (
                        <div
                          key={n.id}
                          className="annotation-marker-wrap"
                          style={{ left: x, top: y }}
                          onMouseEnter={() => !edit && setPreview(n.id)}
                          onMouseLeave={() => setPreview(null)}
                        >
                          <button
                            className="annotation-marker"
                            aria-label={`批注 ${n.id}`}
                            disabled={!!edit}
                            onFocus={() => setPreview(n.id)}
                            onBlur={(e) => {
                              if (
                                !e.currentTarget.parentElement?.contains(
                                  e.relatedTarget,
                                )
                              )
                                setPreview(null);
                            }}
                            onClick={() => startEdit(n.target, n)}
                          >
                            {n.id}
                          </button>
                          {preview === n.id && !edit && (
                            <button
                              className="annotation-preview"
                              style={{ right: x > area.width / 2 ? 0 : "auto" }}
                              onClick={() => startEdit(n.target, n)}
                            >
                              {n.text}
                            </button>
                          )}
                        </div>
                      );
                    })}
                {edit && (
                  <section
                    className="annotation-editor"
                    role="dialog"
                    aria-label="编辑批注"
                    style={{ left: editorX, top: editorY, width: editorWidth }}
                  >
                    <header>
                      <span className="editor-target">
                        <code>{targets[edit.target].tag}</code>
                        {targets[edit.target].label}
                      </span>
                      <span className="muted">
                        {edit.id ? `#${edit.id}` : "新批注"}
                      </span>
                    </header>
                    <textarea
                      ref={editor}
                      aria-label="批注正文"
                      placeholder="描述你希望如何调整这里…"
                      value={edit.text}
                      onChange={(e) =>
                        setEdit({ ...edit, text: e.target.value })
                      }
                      onKeyDown={(e) => {
                        if ((e.ctrlKey || e.metaKey) && e.key === "Enter")
                          save();
                      }}
                    />
                    <footer>
                      {edit.id && (
                        <Tool
                          icon="trash"
                          label="删除当前批注"
                          onClick={() => remove(edit.id!)}
                        />
                      )}
                      <span className="grow" />
                      <button className="note-cancel" onClick={endEdit}>
                        取消
                      </button>
                      <button
                        className="note-save"
                        disabled={!edit.text.trim()}
                        onClick={save}
                      >
                        保存
                      </button>
                    </footer>
                  </section>
                )}
              </div>
            </div>
            {(picking || edit) && (
              <div
                className="annotation-toolbar"
                style={{
                  transform: `translate(${Math.max(-Math.max(0, (area.width - 404) / 2), Math.min(Math.max(0, (area.width - 404) / 2), bar.x))}px, ${Math.max(-area.height + 90, Math.min(0, bar.y))}px)`,
                }}
              >
                <button
                  className="toolbar-drag"
                  title="移动工具栏"
                  aria-label="移动工具栏"
                  onKeyDown={(e) => {
                    const delta = e.shiftKey ? 20 : 5;
                    if (e.key.startsWith("Arrow")) {
                      e.preventDefault();
                      setBar((b) => ({
                        x: Math.max(
                          -area.width / 2 + 190,
                          Math.min(
                            area.width / 2 - 190,
                            b.x +
                              (e.key === "ArrowLeft"
                                ? -delta
                                : e.key === "ArrowRight"
                                  ? delta
                                  : 0),
                          ),
                        ),
                        y: Math.max(
                          -area.height + 90,
                          Math.min(
                            0,
                            b.y +
                              (e.key === "ArrowUp"
                                ? -delta
                                : e.key === "ArrowDown"
                                  ? delta
                                  : 0),
                          ),
                        ),
                      }));
                    }
                  }}
                  onPointerDown={(e) => {
                    drag.current = {
                      x: e.clientX,
                      y: e.clientY,
                      bx: bar.x,
                      by: bar.y,
                    };
                    e.currentTarget.setPointerCapture(e.pointerId);
                  }}
                  onPointerMove={(e) => {
                    if (!drag.current) return;
                    setBar({
                      x: Math.max(
                        -area.width / 2 + 190,
                        Math.min(
                          area.width / 2 - 190,
                          drag.current.bx + e.clientX - drag.current.x,
                        ),
                      ),
                      y: Math.max(
                        -area.height + 90,
                        Math.min(
                          0,
                          drag.current.by + e.clientY - drag.current.y,
                        ),
                      ),
                    });
                  }}
                  onPointerUp={() => {
                    drag.current = null;
                  }}
                  onPointerCancel={() => {
                    drag.current = null;
                  }}
                >
                  <AnnotationIcon kind="grip" />
                </button>
                <span className="toolbar-status">
                  正在批注 · {notes.filter((n) => n.version === version).length}
                </span>
                <span className="toolbar-divider" />
                <Tool
                  icon="screen"
                  label="截取屏幕截图（待单独设计）"
                  disabled
                />
                <Tool
                  icon="eye"
                  label={hidden ? "显示标记" : "隐藏标记"}
                  pressed={hidden}
                  disabled={!!edit}
                  onClick={() => {
                    setHidden(!hidden);
                    setPreview(null);
                  }}
                />
                <Tool
                  icon="trash"
                  label="清空本页未发送批注"
                  disabled={!!edit || !notes.length}
                  onClick={() => {
                    setNotes([]);
                    setAttached([]);
                    setPreview(null);
                  }}
                />
                <button
                  className="toolbar-send"
                  disabled={!!edit || !notes.length}
                  onClick={() => {
                    attach();
                    setWide(false);
                  }}
                >
                  发送
                </button>
                <Tool
                  icon="close"
                  label="退出批注，保留已保存草稿"
                  disabled={!!edit}
                  onClick={() => {
                    setPicking(false);
                    setPreview(null);
                    setHoverTarget(null);
                  }}
                />
              </div>
            )}
          </div>
        </dialog>
        {!wide && <Divider side="review" value={width} save={setWidth} />}
      </main>
      {screenshotPreview && (
        <ScreenshotPreview
          src={screenshotPreview}
          close={() => setScreenshotPreview(undefined)}
        />
      )}
      {toast && (
        <div className="prototype-toast" role="status">
          {toast}
        </div>
      )}
      {help && (
        <div className="prototype-help-backdrop" onClick={() => setHelp(false)}>
          <section
            className="prototype-help"
            role="dialog"
            aria-modal="true"
            aria-label="交互说明"
            onClick={(e) => e.stopPropagation()}
          >
            <header>
              <h2>批注交互稿</h2>
              <Tool
                icon="close"
                label="关闭说明"
                onClick={() => setHelp(false)}
              />
            </header>
            <p>复用 Desktop 现有样式和图标；此入口只使用模拟页面与内存数据。</p>
            <ol>
              <li>
                点右侧「批注」，选中元素，填写并保存；左侧实时显示批注附件。
              </li>
              <li>悬停编号预览；点击编号返回编辑。</li>
              <li>可继续标注；浮条「发送」结束标注，回到聊天。</li>
              <li>悬停附件检查，铅笔返回网页原位编辑。</li>
              <li>补充文字，点聊天发送，查看紧凑消息。</li>
            </ol>
            <h3>本稿采用的待确认规则</h3>
            <p>
              退出保留草稿；浮条发送后退出标注；附件 ×
              仅解除附加；逐条删除同步草稿与附件；浮条清空移除所有未发送批注。刷新后保留已附摘要，但无法原位编辑。
            </p>
            <p>
              点击编辑卡外或 Esc 取消当前编辑；再按 Esc 退出标注。Ctrl+Enter
              保存批注。分栏边界可拖动，浮条拖动柄支持方向键。
            </p>
            <p className="muted">
              截图、样式调整、语音不在本稿主流程中。聊天发送只模拟提交，不调用模型。
            </p>
          </section>
        </div>
      )}
    </>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
