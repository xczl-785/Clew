import {
  type KeyboardEvent as ReactKeyEvent,
  type MouseEvent as ReactMouseEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import type { Settings } from "../shared";
import { Dialog, Icon, Mark } from "./parts";
import "./nav-polish.css";

export type ThreadAction =
  "rename" | "favorite" | "hidden" | "archive" | "restore";
type ProjectAction = "refresh" | "remove";
export type NavThread = {
  key: string;
  id?: string;
  live?: string;
  title: string;
  favorite: boolean;
  hidden: boolean;
  archived?: boolean;
  selected: boolean;
  activity?: "busy" | "approval";
};
export type NavProject = {
  id: string;
  label: string;
  loading: boolean;
  hasMore: boolean;
  archivedView?: boolean;
  rows: NavThread[];
};
type NavProps = {
  activeId: string;
  projects: NavProject[];
  opening?: boolean;
  onProject: (id: string) => void;
  onThread: (projectId: string, key: string) => void;
  onThreadAction: (
    projectId: string,
    key: string,
    action: ThreadAction,
  ) => void;
  onMore: (id: string) => void;
  onArchiveView: (id: string, archived: boolean) => void;
  onProjectAction: (id: string, action: ProjectAction) => void;
  onNew: () => void;
  onOpen: () => void;
  onRefreshProjects: () => void;
  onSearch: () => void;
  onSkills: () => void;
  onAgents: () => void;
  onSettings: () => void;
};
type RowTriggers = {
  onContextMenu: (e: ReactMouseEvent) => void;
  onKeyDown: (e: ReactKeyEvent) => void;
};
type MenuItem<Action extends string> = {
  action: Action;
  label: string;
  mark: string;
};
type PopupProps<Action extends string> = {
  label: string;
  menuLabel: string;
  test?: string;
  items: MenuItem<Action>[];
  onAction: (action: Action) => void;
  content?: (triggers: RowTriggers) => React.ReactNode;
};
function RowMenu<Action extends string>({
  label,
  menuLabel,
  test,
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
    const width = 184,
      height = items.length * 32 + 18;
    move({
      top:
        r.bottom + height > window.innerHeight
          ? Math.max(6, r.top - height)
          : r.bottom + 4,
      left: Math.max(
        6,
        Math.min(window.innerWidth - width - 6, r.right - width),
      ),
    });
  };
  const close = (focus: boolean) => {
    move(null);
    if (focus) origin.current?.focus();
  };
  useEffect(() => {
    if (!position) return;
    popup.current?.querySelector<HTMLButtonElement>("button")?.focus();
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
        aria-label={label}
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
          {items.map(({ action, label, mark }) => (
            <button
              key={action}
              role="menuitem"
              tabIndex={-1}
              type="button"
              onClick={() => {
                close(true);
                onAction(action);
                if (
                  action === "hidden" ||
                  action === "archive" ||
                  action === "restore"
                )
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
              {label}
            </button>
          ))}
        </div>
      )}
    </>
  );
}

type ThreadMenuProps = {
  title: string;
  ariaLabel?: string;
  favorite: boolean;
  hidden: boolean;
  archived?: boolean;
  onAction: (action: ThreadAction) => void;
  content?: (triggers: RowTriggers) => React.ReactNode;
};

/** Genuine archive is shared. Hide/unhide remains an independent desktop choice. */
export function ThreadMenu({
  title,
  ariaLabel,
  favorite,
  hidden,
  archived,
  onAction,
  content,
}: ThreadMenuProps) {
  const items: MenuItem<ThreadAction>[] = archived
    ? [{ action: "restore", label: "恢复会话", mark: "↶" }]
    : [
        { action: "rename", label: "重命名", mark: "✎" },
        {
          action: "favorite",
          label: favorite ? "取消收藏" : "收藏会话",
          mark: favorite ? "★" : "☆",
        },
        { action: "archive", label: "归档会话", mark: "⇩" },
        {
          action: "hidden",
          label: hidden ? "在侧栏恢复显示" : "从桌面侧栏隐藏",
          mark: hidden ? "↶" : "↘",
        },
      ];
  return (
    <RowMenu
      label={ariaLabel || "整理会话 " + title}
      menuLabel="会话操作"
      items={items}
      onAction={onAction}
      content={content}
    />
  );
}
const projectItems: MenuItem<ProjectAction>[] = [
  { action: "refresh", label: "刷新会话", mark: "↻" },
  { action: "remove", label: "从桌面移除", mark: "−" },
];
export function WorkbenchNav({
  activeId,
  projects,
  opening,
  onProject,
  onThread,
  onThreadAction,
  onMore,
  onArchiveView,
  onProjectAction,
  onNew,
  onOpen,
  onRefreshProjects,
  onSearch,
  onSkills,
  onAgents,
  onSettings,
}: NavProps) {
  const mac = /mac/i.test(navigator.platform);
  return (
    <nav className="sidebar nav-workbench" aria-label="项目与会话">
      <header className="brand">
        <Mark />
        <strong>CBA</strong>
        <span>Desktop</span>
      </header>
      <div className="nav-primary">
        <button disabled={!activeId} onClick={onNew} data-testid="new-thread">
          <Icon n="compose" />
          新建对话
        </button>
        <button
          onClick={onSearch}
          aria-keyshortcuts={mac ? "Meta+K" : "Control+K"}
        >
          <Icon n="search" />
          查找会话<kbd>{mac ? "⌘ K" : "Ctrl K"}</kbd>
        </button>
      </div>
      <div className="nav-project-heading">
        <h2>项目</h2>
        <button
          type="button"
          className="ib nav-project-refresh"
          data-testid="projects-refresh"
          aria-label="刷新项目"
          title="刷新项目"
          onClick={onRefreshProjects}
        >
          <Icon n="refresh" size={13} />
        </button>
        <button
          type="button"
          data-testid="project-open"
          disabled={opening}
          onClick={onOpen}
        >
          <Icon n="plus" size={14} />
          打开文件夹
        </button>
      </div>
      <div className="project-list">
        {!projects.length && (
          <p className="sidebar-empty">打开一个文件夹即可开始。</p>
        )}
        {projects.map((p) => {
          const current = p.id === activeId;
          return (
            <section className="project-group" key={p.id}>
              <div className="nav-project-wrap">
                <RowMenu
                  label={"管理项目 " + p.label}
                  menuLabel="项目操作"
                  test={"project-menu-" + p.id}
                  items={projectItems}
                  onAction={(action) => onProjectAction(p.id, action)}
                  content={(triggers) => (
                    <button
                      type="button"
                      className="project-row nav-project-row"
                      data-testid={"project-" + p.id}
                      aria-current={current ? "true" : undefined}
                      aria-expanded={current}
                      title={p.label}
                      onClick={() => onProject(p.id)}
                      {...triggers}
                    >
                      <Icon n={current ? "down" : "right"} size={12} />
                      <Icon n="folder" size={16} />
                      <span>{p.label}</span>
                    </button>
                  )}
                />
              </div>
              {current && (
                <>
                  <div
                    className="nav-thread-filters"
                    role="group"
                    aria-label="会话视图"
                  >
                    <button
                      type="button"
                      data-testid="project-thread-active"
                      aria-pressed={!p.archivedView}
                      onClick={() => onArchiveView(p.id, false)}
                    >
                      会话
                    </button>
                    <button
                      type="button"
                      data-testid="project-thread-archived"
                      aria-pressed={!!p.archivedView}
                      onClick={() => onArchiveView(p.id, true)}
                    >
                      已归档
                    </button>
                    <button
                      type="button"
                      className="ib nav-list-refresh"
                      data-testid="project-refresh"
                      aria-label="刷新会话"
                      title="刷新会话"
                      aria-disabled={p.loading || undefined}
                      onClick={() => {
                        if (!p.loading) onProjectAction(p.id, "refresh");
                      }}
                    >
                      <Icon n="refresh" size={14} />
                    </button>
                  </div>
                  <div
                    className="thread-list"
                    aria-label={p.label + " 的会话"}
                    aria-busy={p.loading || undefined}
                  >
                    {p.rows.map((t) => {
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
                              <i aria-label="已收藏" title="已收藏">
                                ★
                              </i>
                            )}
                            {t.title}
                          </span>
                          {t.activity && (
                            <small
                              className={
                                "nav-thread-status nav-thread-status--" +
                                t.activity
                              }
                            >
                              {t.activity === "approval" ? "待批" : "运行中"}
                            </small>
                          )}
                        </button>
                      );
                      return (
                        <div
                          className={
                            "nav-thread-wrap" + (t.selected ? " active" : "")
                          }
                          key={t.key}
                        >
                          {t.id ? (
                            <ThreadMenu
                              title={t.title}
                              favorite={t.favorite}
                              hidden={t.hidden}
                              archived={t.archived}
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
                        {p.loading
                          ? "正在读取会话…"
                          : p.archivedView
                            ? "没有归档会话"
                            : "还没有可见会话"}
                      </p>
                    )}
                    {p.hasMore && (
                      <button
                        className="link"
                        disabled={p.loading}
                        onClick={() => onMore(p.id)}
                      >
                        {p.loading ? "正在加载…" : "载入更早的会话"}
                      </button>
                    )}
                  </div>
                </>
              )}
            </section>
          );
        })}
      </div>
      <footer className="nav-footer">
        {!!activeId && (
          <div className="nav-tools">
            <button data-testid="skills" onClick={onSkills}>
              <Icon n="layers" size={15} />
              技能
            </button>
            <button data-testid="child-agents" onClick={onAgents}>
              <Icon n="branch" size={15} />
              子代理
            </button>
          </div>
        )}
        <button
          data-testid="settings"
          onClick={onSettings}
          aria-keyshortcuts={mac ? "Meta+," : "Control+,"}
        >
          <Icon n="settings" />
          设置
        </button>
      </footer>
    </nav>
  );
}

type RenameProps = {
  kind: "project" | "thread";
  name: string;
  targetName?: string;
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
  const input = useRef<HTMLInputElement>(null),
    project = kind === "project";
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);
  return (
    <Dialog
      label={project ? "项目显示名称" : "重命名会话"}
      size="compact"
      close={busy ? () => {} : close}
    >
      <form
        className="nav-rename"
        aria-busy={busy || undefined}
        onSubmit={(e) => {
          e.preventDefault();
          if (!busy) save();
        }}
      >
        <label>
          {project ? "显示名称" : "会话标题"}
          <input
            ref={input}
            data-dialog-focus
            value={name}
            disabled={busy}
            maxLength={project ? 400 : 112}
            onChange={(e) => onName(e.target.value)}
          />
        </label>
        <p className="minor">
          {project
            ? "仅用于这台设备的桌面导航；留空恢复文件夹名。"
            : "名称与 CLI/TUI 共用；留空恢复默认标题。"}
        </p>
        {error && (
          <p className="inline-error" role="alert">
            {error}
          </p>
        )}
        <div className="nav-dialog-actions">
          <button type="button" disabled={busy} onClick={close}>
            取消
          </button>
          <button className="primary" disabled={busy}>
            {busy ? "正在保存…" : "保存名称"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

const themes = [
  { id: "system", label: "跟随系统", icon: "screen" },
  { id: "light", label: "浅色", icon: "sun" },
  { id: "dark", label: "深色", icon: "moon" },
] as const;
type Theme = (typeof themes)[number]["id"];
type SettingsProps = {
  theme: Theme;
  setTheme: (t: Theme) => void;
  project?: { label: string; path: string };
  settings: Settings | null;
  busy?: boolean;
  error?: string;
  close: () => void;
  retry?: () => void;
  onProfile: (id: string) => void;
  onPermission: (mode: string) => void;
  onReasoning: (profile: string, effort: string) => void;
  onRenameProject: () => void;
};
const statusText = {
  env_missing:
    "桌面进程未继承此模型所需的环境凭据。请完成本机配置，再从相同环境启动桌面。",
  unverified: "已找到环境凭据，尚未验证能否连接。",
  not_required: "此接入在配置中不要求凭据，尚未验证能否连接。",
  unknown: "无法离线判断此接入的凭据状态。",
};
function modeLabel(mode?: string) {
  switch (mode) {
    case "ask":
      return "每次需要时询问";
    case "auto":
      return "自动审核";
    case "full_access":
      return "完全访问";
    default:
      return "未知";
  }
}
function effortOf(policy: unknown): string {
  if (typeof policy === "string") return policy;
  if (typeof policy !== "object" || policy === null) return "";
  const p = policy as { mode?: string; effort?: unknown };
  if (p.mode === "off") return "none";
  return typeof p.effort === "string" ? p.effort : "";
}
export function SettingsDialog({
  theme,
  setTheme,
  project,
  settings,
  busy,
  error,
  close,
  retry,
  onProfile,
  onPermission,
  onReasoning,
  onRenameProject,
}: SettingsProps) {
  const current = settings?.profiles.find(
    (p) => p.id === settings.defaultProfile,
  );
  const profiles = (settings?.profiles ?? []).map((p) => ({
    id: p.id,
    label: p.displayName || p.model,
  }));
  const labelCounts = new Map<string, number>();
  for (const { label } of profiles) {
    labelCounts.set(label, (labelCounts.get(label) ?? 0) + 1);
  }
  return (
    <Dialog label="设置" size="wide" close={close}>
      <div className="nav-settings">
        <section aria-label="桌面外观">
          <header>
            <h3>桌面外观</h3>
            <p>仅在当前设备生效。</p>
          </header>
          <div className="nav-settings-themes" role="group" aria-label="主题">
            {themes.map((t) => (
              <button
                type="button"
                key={t.id}
                aria-pressed={theme === t.id}
                onClick={() => setTheme(t.id)}
              >
                <Icon n={t.icon} size={16} />
                {t.label}
              </button>
            ))}
          </div>
        </section>
        <section aria-label="新会话默认值" aria-busy={busy || undefined}>
          <header>
            <h3>新会话默认值</h3>
            <p>与 CLI/TUI 共享，不改变正在运行的会话。</p>
          </header>
          {error && (
            <div className="inline-error" role="alert">
              <span>{error}</span>
              {retry && (
                <button type="button" disabled={busy} onClick={retry}>
                  重新读取
                </button>
              )}
            </div>
          )}
          {!project ? (
            <p className="minor">先打开文件夹，再查看模型和权限。</p>
          ) : !settings ? (
            busy ? (
              <p role="status" className="minor">
                正在读取本地配置…
              </p>
            ) : (
              !error && <p className="minor">本地配置未载入。</p>
            )
          ) : (
            <>
              {settings.profiles.length ? (
                <label className="nav-setting-control">
                  默认模型
                  <select
                    disabled={busy}
                    value={current?.id || ""}
                    onChange={(e) => onProfile(e.target.value)}
                  >
                    {!current && (
                      <option value="" disabled>
                        尚未选择
                      </option>
                    )}
                    {profiles.map(({ id, label }) => (
                      <option key={id} value={id}>
                        {labelCounts.get(label) === 1
                          ? label
                          : `${label} · ${id}`}
                      </option>
                    ))}
                  </select>
                </label>
              ) : (
                <p className="minor">
                  未找到可选模型。请先在 CBA CLI/TUI 设置一个可见模型。
                </p>
              )}
              {current && (
                <div className="nav-settings-model">
                  <p
                    className={
                      current.credentialStatus === "env_missing"
                        ? "nav-settings-missing"
                        : "minor"
                    }
                  >
                    {current.credentialStatus
                      ? statusText[current.credentialStatus]
                      : null}
                  </p>
                  {!!current.reasoningLevels?.length && (
                    <label className="nav-setting-control">
                      推理等级
                      <select
                        disabled={busy}
                        value={effortOf(current.reasoning)}
                        onChange={(e) =>
                          onReasoning(current.id, e.target.value)
                        }
                      >
                        {!current.reasoningLevels.includes(
                          effortOf(current.reasoning),
                        ) && (
                          <option value={effortOf(current.reasoning)} disabled>
                            {effortOf(current.reasoning) || "服务默认"}
                          </option>
                        )}
                        {current.reasoningLevels.map((effort) => (
                          <option key={effort} value={effort}>
                            {effort}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}
                  <details>
                    <summary>模型接入详情</summary>
                    <dl>
                      {[
                        ["接入", current.service],
                        ["后端", current.backend],
                        ["协议", current.protocol],
                        ["推理配置", effortOf(current.reasoning)],
                      ]
                        .filter(([, value]) => value)
                        .map(([label, value]) => (
                          <div key={label}>
                            <dt>{label}</dt>
                            <dd>
                              <code>{value}</code>
                            </dd>
                          </div>
                        ))}
                    </dl>
                  </details>
                </div>
              )}
              <label className="nav-setting-control">
                默认权限
                <select
                  disabled={busy}
                  value={settings.permission}
                  onChange={(e) => onPermission(e.target.value)}
                >
                  {["ask", "auto", "full_access"].map((mode) => (
                    <option key={mode} value={mode}>
                      {modeLabel(mode)}
                    </option>
                  ))}
                </select>
              </label>
              <p className="minor">提高权限前会再次确认。</p>
            </>
          )}
        </section>
        {project && (
          <section aria-label="当前文件夹">
            <header>
              <h3>当前文件夹</h3>
              <p className="nav-project-name">{project.label}</p>
            </header>
            <button
              type="button"
              data-testid="project-rename"
              onClick={onRenameProject}
            >
              修改桌面显示名称
            </button>
            <details>
              <summary>显示本机路径</summary>
              <code className="nav-project-path">{project.path}</code>
            </details>
          </section>
        )}
      </div>
    </Dialog>
  );
}
