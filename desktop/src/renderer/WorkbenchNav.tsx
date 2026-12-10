import { tr, translate } from "./i18n";
import {
  type ReactNode,
  type KeyboardEvent as ReactKeyEvent,
  type MouseEvent as ReactMouseEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Dialog, Icon } from "./parts";
import "./nav-polish.css";

export type ThreadAction =
  "rename" | "favorite" | "archive" | "restore" | "fork" | "copy-id";
type ProjectAction = "open" | "refresh" | "remove";
export type NavThread = {
  key: string;
  id?: string;
  live?: string;
  title: string;
  favorite: boolean;
  selected: boolean;
  activity?: "busy" | "approval";
  release?: "ready" | "busy";
};
export type NavProject = {
  id: string;
  label: string;
  distinctPath?: string;
  loading: boolean;
  catalogLoaded: boolean;
  hasMore: boolean;
  expanded: boolean;
  rows: NavThread[];
};
type NavProps = {
  browserActivity?: ReactNode;
  activeId: string;
  projects: NavProject[];
  opening?: boolean;
  onToggleProject: (id: string) => void;
  onThread: (projectId: string, key: string) => void;
  onThreadAction: (
    projectId: string,
    key: string,
    action: ThreadAction,
  ) => void;
  onReleaseThread: (projectId: string, key: string, sid: string) => void;
  onMore: (id: string) => void;
  onProjectAction: (id: string, action: ProjectAction) => void;
  onNew: () => void;
  onNewInProject: (id: string) => void;
  onOpen: () => void;
  onRefreshProjects: () => void;
  onSearch: () => void;
  onSettings: () => void;
};
type RowTriggers = {
  onContextMenu: (e: ReactMouseEvent) => void;
  onKeyDown: (e: ReactKeyEvent) => void;
};
type MenuItem<Action extends string> = {
  action: Action;
  label: string;
  mark: ReactNode;
  disabled?: boolean;
};
type PopupProps<Action extends string> = {
  label: string;
  menuLabel: string;
  test?: string;
  align?: "start" | "end";
  items: MenuItem<Action>[];
  onAction: (action: Action) => void;
  content?: (triggers: RowTriggers) => React.ReactNode;
};
function RowMenu<Action extends string>({
  label,
  menuLabel,
  test,
  align = "end",
  items,
  onAction,
  content,
}: PopupProps<Action>) {
  const menuId = useId();
  const ref = useRef<HTMLButtonElement>(null),
    popup = useRef<HTMLDivElement>(null);
  const origin = useRef<HTMLElement | null>(null);
  const [position, move] = useState<{ top: number; left: number } | null>(null);
  const open = (target?: HTMLElement) => {
    if (!ref.current) return;
    origin.current = target || ref.current;
    const r = ref.current.getBoundingClientRect();
    const width = Math.min(184, window.innerWidth - 12),
      height = items.length * 30 + 10;
    move({
      top:
        r.bottom + height + 10 > window.innerHeight
          ? Math.max(6, r.top - height - 4)
          : r.bottom + 4,
      left: Math.max(
        6,
        Math.min(
          window.innerWidth - width - 6,
          align === "start" ? r.left : r.right - width,
        ),
      ),
    });
  };
  const close = (focus: boolean) => {
    move(null);
    if (focus) origin.current?.focus({ preventScroll: true });
  };
  useEffect(() => {
    if (!position) return;
    popup.current
      ?.querySelector<HTMLButtonElement>("button")
      ?.focus({ preventScroll: true });
    const outside = (e: PointerEvent) => {
      if (
        !popup.current?.contains(e.target as Node) &&
        !ref.current?.contains(e.target as Node)
      )
        move(null);
    };
    const outsideFocus = (e: FocusEvent) => {
      if (
        !popup.current?.contains(e.target as Node) &&
        e.target !== ref.current &&
        e.target !== origin.current
      )
        move(null);
    };
    const reflow = () => move(null);
    document.addEventListener("pointerdown", outside);
    document.addEventListener("focusin", outsideFocus);
    window.addEventListener("resize", reflow);
    window.addEventListener("scroll", reflow, true);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("focusin", outsideFocus);
      window.removeEventListener("resize", reflow);
      window.removeEventListener("scroll", reflow, true);
    };
  }, [position]);
  const keyMenu = (e: ReactKeyEvent) => {
    if (e.key !== "ContextMenu" && !(e.shiftKey && e.key === "F10")) return;
    e.preventDefault();
    e.stopPropagation();
    open(e.currentTarget as HTMLElement);
  };
  return (
    <>
      {content?.({
        onContextMenu: (e) => {
          e.preventDefault();
          open(e.currentTarget as HTMLElement);
        },
        onKeyDown: keyMenu,
      })}
      <button
        type="button"
        ref={ref}
        className="nav-thread-more ib"
        aria-label={tr(label)}
        title={position ? undefined : label}
        data-testid={test}
        aria-haspopup="menu"
        aria-expanded={!!position}
        aria-controls={position ? menuId : undefined}
        onClick={() => (position ? close(false) : open())}
        onKeyDown={keyMenu}
      >
        <Icon n="more" size={15} />
      </button>
      {position && (
        <div
          id={menuId}
          ref={popup}
          className="nav-thread-menu"
          role="menu"
          aria-label={menuLabel}
          style={position}
          onKeyDown={(e) => {
            if (["Escape", "Tab"].includes(e.key)) {
              e.preventDefault();
              e.stopPropagation();
              close(true);
            } else if (
              ["ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)
            ) {
              const list = [...e.currentTarget.querySelectorAll("button")];
              const i = list.indexOf(
                document.activeElement as HTMLButtonElement,
              );
              const next =
                e.key === "Home"
                  ? 0
                  : e.key === "End"
                    ? list.length - 1
                    : (i + list.length + (e.key === "ArrowDown" ? 1 : -1)) %
                      list.length;
              e.preventDefault();
              e.stopPropagation();
              list[next]?.focus();
            }
          }}
        >
          {items.map(({ action, label, mark, disabled }) => (
            <button
              key={action}
              role="menuitem"
              tabIndex={-1}
              type="button"
              aria-disabled={disabled || undefined}
              onClick={() => {
                if (disabled) return;
                close(true);
                onAction(action);
                if (action === "archive" || action === "restore")
                  requestAnimationFrame(() => {
                    if (
                      !origin.current?.isConnected &&
                      document.activeElement === document.body
                    )
                      document
                        .querySelector<HTMLElement>(
                          "dialog[open] input, .nav-project-row[aria-current]",
                        )
                        ?.focus();
                  });
              }}
            >
              <span aria-hidden="true">{mark}</span>
              {tr(label)}
            </button>
          ))}
        </div>
      )}
    </>
  );
}

type ThreadMenuProps = {
  title: string;
  favorite: boolean;
  durable: boolean;
  release?: { disabled: boolean; select: () => void };
  onAction: (action: ThreadAction) => void;
  content?: (triggers: RowTriggers) => React.ReactNode;
};

/** Desktop uses the shared conversation archive, not a second hide action. */
function ThreadMenu({
  title,
  favorite,
  durable,
  release,
  onAction,
  content,
}: ThreadMenuProps) {
  const items: MenuItem<ThreadAction | "release">[] = durable
    ? [
        { action: "rename", label: "重命名", mark: "✎" },
        {
          action: "fork",
          label: "分叉会话",
          mark: <Icon n="branch" size={15} />,
        },
        { action: "copy-id", label: "复制会话 ID", mark: "⧉" },
        {
          action: "favorite",
          label: favorite ? tr("取消收藏") : tr("收藏会话"),
          mark: favorite ? "★" : "☆",
        },
        { action: "archive", label: tr("归档会话"), mark: "⇩" },
      ]
    : [];
  if (release)
    items.push({
      action: "release",
      label: "释放会话",
      mark: <Icon n="release" size={15} />,
      disabled: release.disabled,
    });
  return (
    <RowMenu
      label={tr("整理会话 ") + title}
      menuLabel={tr("会话操作")}
      items={items}
      onAction={(action) =>
        action === "release" ? release?.select() : onAction(action)
      }
      content={content}
    />
  );
}
function ThreadActivity({
  activity,
}: {
  activity: NonNullable<NavThread["activity"]>;
}) {
  const needsApproval = activity === "approval";
  const label = needsApproval ? tr("待批") : tr("运行中");
  return (
    <span
      className={"nav-thread-status nav-thread-status--" + activity}
      data-activity={activity}
      title={label}
    >
      <svg
        viewBox="0 0 16 16"
        width="14"
        height="14"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.45"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        {needsApproval ? (
          <>
            <path d="M8 1.7 14.3 8 8 14.3 1.7 8 8 1.7Z" />
            <path d="M8 5v3.5m0 2.2h.01" />
          </>
        ) : (
          <path d="M8 2.5a5.5 5.5 0 1 1-5.5 5.5" />
        )}
      </svg>
      <span className="nav-thread-status-text">{label}</span>
    </span>
  );
}

const projectItems = (): MenuItem<ProjectAction>[] => [
  { action: "open", label: tr("打开项目"), mark: "↗" },
  { action: "refresh", label: tr("刷新会话"), mark: "↻" },
  { action: "remove", label: tr("从桌面移除"), mark: "−" },
];
export function WorkbenchNav({
  browserActivity,
  activeId,
  projects,
  opening,
  onToggleProject,
  onThread,
  onThreadAction,
  onReleaseThread,
  onMore,
  onProjectAction,
  onNew,
  onNewInProject,
  onOpen,
  onRefreshProjects,
  onSearch,
  onSettings,
}: NavProps) {
  const mac = /mac/i.test(navigator.platform);
  return (
    <nav className="sidebar nav-workbench" aria-label={tr("项目与会话")}>
      <div className="nav-chrome" aria-hidden="true">
        Clew
      </div>
      {browserActivity}
      <div className="nav-primary">
        <button
          type="button"
          disabled={!activeId}
          onClick={onNew}
          data-testid="new-thread"
        >
          <Icon n="compose" />
          {tr("新建对话")}
        </button>
        <button
          type="button"
          onClick={onSearch}
          aria-keyshortcuts={mac ? "Meta+K" : "Control+K"}
        >
          <Icon n="search" />
          {tr("查找会话")}
          <kbd>{mac ? "⌘ K" : "Ctrl K"}</kbd>
        </button>
      </div>
      <div className="nav-project-heading">
        <h2>{tr("项目")}</h2>
        <button
          type="button"
          className="ib nav-project-refresh"
          data-testid="projects-refresh"
          aria-label={tr("刷新项目")}
          title={tr("刷新项目")}
          onClick={onRefreshProjects}
        >
          <Icon n="refresh" size={13} />
        </button>
        <button
          type="button"
          className="ib"
          data-testid="project-open"
          aria-label={tr("打开文件夹")}
          title={tr("打开文件夹")}
          disabled={opening}
          onClick={onOpen}
        >
          <Icon n="plus" size={15} />
        </button>
      </div>
      <div className="project-list">
        {!projects.length && (
          <p className="sidebar-empty">{tr("打开一个文件夹即可开始。")}</p>
        )}
        {projects.map((p) => {
          const current = p.id === activeId;
          const panel = "project-sessions-" + p.id;
          const newLabel =
            translate(
              "在项目中创建对话",
              "New conversation in project",
              "在專案中建立對話",
            ) +
            ": " +
            p.label;
          return (
            <section className="project-group" key={p.id}>
              <div className="nav-project-wrap">
                <RowMenu
                  label={tr("管理项目 ") + p.label}
                  menuLabel={tr("项目操作")}
                  test={"project-menu-" + p.id}
                  items={projectItems()}
                  onAction={(action) => onProjectAction(p.id, action)}
                  content={(triggers) => (
                    <button
                      type="button"
                      className="project-row nav-project-row"
                      data-testid={"project-" + p.id}
                      aria-current={current ? "true" : undefined}
                      aria-controls={panel}
                      aria-expanded={p.expanded}
                      title={p.distinctPath || p.label}
                      aria-label={p.distinctPath && `${p.label} · ${p.distinctPath}`}
                      onClick={() => onToggleProject(p.id)}
                      {...triggers}
                    >
                      <span className="nav-project-icon" aria-hidden="true">
                        <Icon
                          n={p.expanded ? "folder-open" : "folder"}
                          size={15}
                        />
                      </span>
                      <span>{p.label}</span>
                    </button>
                  )}
                />
                <button
                  type="button"
                  className="ib nav-thread-more"
                  data-testid={"project-new-" + p.id}
                  aria-label={newLabel}
                  title={newLabel}
                  onClick={() => onNewInProject(p.id)}
                >
                  <Icon n="compose" size={15} />
                </button>
              </div>
              <div id={panel} hidden={!p.expanded}>
                {p.expanded && (
                  <>
                    <div
                      className="thread-list"
                      aria-label={p.label + tr(" 的会话")}
                      aria-busy={p.loading || undefined}
                    >
                      {p.rows.map((t) => {
                        const sid = t.live;
                        const row = (
                          triggers?: Parameters<
                            NonNullable<ThreadMenuProps["content"]>
                          >[0],
                        ) => (
                          <button
                            type="button"
                            className={
                              "thread-row" + (t.selected ? " selected" : "")
                            }
                            aria-current={t.selected ? "page" : undefined}
                            title={t.title}
                            data-testid={
                              t.id ? "thread-" + t.id : "live-" + t.live
                            }
                            onClick={() => onThread(p.id, t.key)}
                            {...triggers}
                          >
                            <span className="nav-thread-title">
                              {t.favorite && (
                                <i
                                  aria-label={tr("已收藏")}
                                  title={tr("已收藏")}
                                >
                                  ★
                                </i>
                              )}
                              {t.title}
                            </span>
                            {t.activity && (
                              <ThreadActivity activity={t.activity} />
                            )}
                          </button>
                        );
                        return (
                          <div
                            className={
                              "nav-thread-wrap" + (t.selected ? " active" : "")
                            }
                            key={t.id || t.key}
                          >
                            {t.id || t.release ? (
                              <ThreadMenu
                                title={t.title}
                                favorite={t.favorite}
                                durable={!!t.id}
                                release={
                                  sid && t.release
                                    ? {
                                        disabled: t.release === "busy",
                                        select: () =>
                                          onReleaseThread(p.id, t.key, sid),
                                      }
                                    : undefined
                                }
                                content={row}
                                onAction={(action) =>
                                  onThreadAction(p.id, t.key, action)
                                }
                              />
                            ) : (
                              row()
                            )}
                          </div>
                        );
                      })}
                      {!p.rows.length && (
                        <p className="sidebar-empty">
                          {p.loading && !p.catalogLoaded
                            ? tr("正在读取会话…")
                            : tr("还没有可见会话")}
                        </p>
                      )}
                      {p.hasMore && (
                        <button
                          type="button"
                          className="link nav-thread-pagination"
                          disabled={p.loading}
                          onClick={() => onMore(p.id)}
                        >
                          {p.loading ? tr("正在加载…") : tr("载入更早的会话")}
                        </button>
                      )}
                    </div>
                  </>
                )}
              </div>
            </section>
          );
        })}
      </div>
      <footer className="nav-footer">
        <button
          type="button"
          data-testid="settings"
          onClick={onSettings}
          aria-keyshortcuts={mac ? "Meta+," : "Control+,"}
        >
          <Icon n="settings" />
          {tr("设置")}
        </button>
      </footer>
    </nav>
  );
}

type RenameProps = {
  kind: "project" | "thread";
  name: string;
  onName: (s: string) => void;
  busy?: boolean;
  error?: string;
  save: () => void;
  close: () => void;
};
export function RenameDialog({
  kind,
  name,
  onName,
  busy,
  error,
  save,
  close,
}: RenameProps) {
  const input = useRef<HTMLInputElement>(null);
  const helpId = useId();
  const errorId = useId();
  const project = kind === "project";
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);
  return (
    <Dialog
      label={project ? tr("项目显示名称") : tr("重命名会话")}
      size="compact"
      close={busy ? () => {} : close}
    >
      <form
        className="nav-meta-form"
        aria-busy={busy || undefined}
        onSubmit={(e) => {
          e.preventDefault();
          if (!busy) save();
        }}
      >
        <label className="nav-meta-field">
          <span>{project ? tr("显示名称") : tr("会话标题")}</span>
          <span className="nav-meta-input">
            <span className="nav-meta-input-icon" aria-hidden="true">
              <Icon n={project ? "folder" : "compose"} size={16} />
            </span>
            <input
              ref={input}
              data-dialog-focus
              aria-describedby={error ? `${helpId} ${errorId}` : helpId}
              value={name}
              disabled={busy}
              maxLength={project ? 400 : 112}
              onChange={(e) => onName(e.target.value)}
            />
          </span>
        </label>
        <p className="nav-meta-help" id={helpId}>
          {project
            ? tr("名称只在本机桌面显示，不会重命名文件夹。留空恢复文件夹名。")
            : tr("留空则恢复默认标题。")}
        </p>
        {error && (
          <p className="inline-error nav-meta-error" id={errorId} role="alert">
            {error}
          </p>
        )}
        <footer className="nav-meta-actions">
          <button type="button" disabled={busy} onClick={close}>
            {tr("取消")}
          </button>
          <button type="submit" className="primary" disabled={busy}>
            {busy ? tr("正在保存…") : tr("保存名称")}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}

export function ProjectRemoveDialog({
  label,
  path,
  busy,
  error,
  confirm,
  close,
}: {
  label: string;
  path?: string;
  busy: boolean;
  error: string;
  confirm: () => void;
  close: () => void;
}) {
  return (
    <Dialog
      label={tr("从桌面移除项目")}
      size="compact"
      description={tr("仅从此桌面的项目列表移除。")}
      close={busy ? () => {} : close}
    >
      <div className="nav-meta-form" aria-busy={busy || undefined}>
        <div className="nav-meta-subject">
          <Icon n="folder" size={17} />
          <div>
            <strong>{label}</strong>
            {path && <code>{path}</code>}
          </div>
        </div>
        <p className="nav-meta-help">
          {tr("不删除目录、会话历史或草稿。重新打开原目录即可恢复。")}
        </p>
        {error && (
          <p className="inline-error nav-meta-error" role="alert">
            {error}
          </p>
        )}
        <footer className="nav-meta-actions">
          <button type="button" disabled={busy} onClick={close}>
            {tr("取消")}
          </button>
          <button
            type="button"
            className="primary"
            data-testid="project-remove-confirm"
            disabled={busy}
            onClick={confirm}
          >
            {busy ? tr("正在移除…") : tr("从桌面移除")}
          </button>
        </footer>
      </div>
    </Dialog>
  );
}
