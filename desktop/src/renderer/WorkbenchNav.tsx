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
import {
  Folder,
  FolderOpen,
  SquarePen,
  Search,
  RefreshCw,
  Plus,
  Settings,
  MoreHorizontal,
  GitBranch,
  LogOut,
  LoaderCircle,
  TriangleAlert,
} from "lucide-react";
import {
  Button,
  IconButton,
  Input,
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuItem,
  cn,
} from "./ui";

const rowAction =
  "nav-thread-more size-[26px] justify-self-center text-workbench-muted hover:bg-workbench-hover opacity-0 group-hover/nav-row:opacity-100 group-focus-within/nav-row:opacity-100 aria-expanded:opacity-100 [@media(hover:none)]:opacity-100";
const command =
  "grid h-auto min-h-8 w-full grid-cols-[28px_minmax(0,1fr)_auto] gap-0 rounded-[10px] py-1 pr-2 pl-0 text-left text-base font-normal leading-5 text-workbench-text hover:bg-workbench-hover [&>svg]:size-4 [&>svg]:justify-self-center [&>svg]:text-workbench-muted";
const formStyle = "grid min-w-0 gap-2.5 mt-3 text-sm text-primary";
const helpStyle = "m-0 text-xs leading-[1.55] text-muted";
const errorStyle =
  "m-0 rounded-md bg-danger-tint px-2 py-1.5 text-sm text-danger";
const actionsStyle =
  "nav-meta-actions mt-0.5 flex flex-wrap items-center justify-end gap-2";

export type ThreadAction =
  | "rename"
  | "favorite"
  | "archive"
  | "restore"
  | "fork"
  | "fork-worktree"
  | "copy-id";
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
  onWorktrees?: () => void;
  worktreeLabel?: string;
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
  const trigger = useRef<HTMLButtonElement>(null);
  const origin = useRef<HTMLElement | null>(null);
  const restoreFocus = useRef(true);
  const [isOpen, setOpen] = useState(false);
  const openFrom = (target: HTMLElement) => {
    origin.current = target;
    restoreFocus.current = true;
    setOpen(true);
  };
  const keyMenu = (e: ReactKeyEvent) => {
    if (e.key !== "ContextMenu" && !(e.shiftKey && e.key === "F10")) return;
    e.preventDefault();
    e.stopPropagation();
    openFrom(e.currentTarget as HTMLElement);
  };
  return (
    <DropdownMenu
      open={isOpen}
      onOpenChange={(open) => {
        if (open) restoreFocus.current = true;
        setOpen(open);
      }}
      modal={false}
    >
      {content?.({
        onContextMenu: (e) => {
          e.preventDefault();
          openFrom(e.currentTarget as HTMLElement);
        },
        onKeyDown: keyMenu,
      })}
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          className={rowAction}
          aria-label={tr(label)}
          title={isOpen ? undefined : label}
          data-testid={test}
          onPointerDown={() => {
            origin.current = trigger.current;
          }}
          onKeyDown={(e) => {
            if (!isOpen) origin.current = trigger.current;
            keyMenu(e);
          }}
        >
          <MoreHorizontal aria-hidden="true" size={15} />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        className="nav-thread-menu w-[184px] min-w-0 max-w-[calc(100vw-12px)] rounded-lg border-subtle bg-raised p-1"
        align={align}
        loop
        onKeyDown={(event) => {
          if (event.key === "Tab") {
            event.preventDefault();
            event.stopPropagation();
            setOpen(false);
          }
        }}
        sideOffset={4}
        collisionPadding={6}
        aria-label={menuLabel}
        aria-labelledby={undefined}
        onInteractOutside={(event) => {
          if (
            event.target !== origin.current &&
            event.target !== trigger.current
          )
            restoreFocus.current = false;
        }}
        onCloseAutoFocus={(e) => {
          e.preventDefault();
          if (!restoreFocus.current) return;
          // An action can open a dialog before the menu's deferred focus return.
          if (
            document.querySelector(
              '[data-ui="dialog-content"][data-state="open"]',
            )
          )
            return;
          // Radix returns focus on a deferred close. A navigation action or
          // a subsequent user interaction may already have focused a new
          // surface; don't move focus back from that connected destination.
          const active = document.activeElement;
          if (
            active?.isConnected &&
            active !== document.body &&
            active !== origin.current &&
            active !== trigger.current
          )
            return;
          if (origin.current?.isConnected)
            origin.current.focus({ preventScroll: true });
          else
            document
              .querySelector<HTMLElement>(
                '[role="dialog"] input, .nav-project-row[aria-current]',
              )
              ?.focus();
        }}
      >
        {items.map(({ action, label, mark, disabled }) => (
          <DropdownMenuItem
            key={action}
            disabled={disabled}
            className="min-h-[30px] gap-2 px-2 py-1 text-sm leading-5"
            onSelect={() => {
              // Preserve the originating row as the dialog's return destination.
              origin.current?.focus({ preventScroll: true });
              onAction(action);
            }}
          >
            <span className="w-4 text-center text-muted" aria-hidden="true">
              {mark}
            </span>
            {tr(label)}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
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
          mark: <GitBranch aria-hidden="true" size={15} />,
        },
        {
          action: "fork-worktree",
          label: "分叉到隔离工作区",
          mark: <GitBranch aria-hidden="true" size={15} />,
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
      mark: <LogOut aria-hidden="true" size={15} />,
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
      className={cn(
        "nav-thread-status relative grid h-5 w-4 place-items-center overflow-visible",
        needsApproval ? "text-warn" : "text-accent",
      )}
      data-activity={activity}
      title={label}
    >
      {needsApproval ? (
        <TriangleAlert aria-hidden="true" size={14} />
      ) : (
        <LoaderCircle
          aria-hidden="true"
          size={14}
          className="motion-safe:animate-spin motion-safe:[animation-duration:1.15s]"
        />
      )}
      <span className="nav-thread-status-text sr-only group-focus-visible/thread:not-sr-only group-focus-visible/thread:absolute group-focus-visible/thread:bottom-[calc(100%+1px)] group-focus-visible/thread:right-0 group-focus-visible/thread:z-tooltip group-focus-visible/thread:w-max group-focus-visible/thread:rounded-md group-focus-visible/thread:border group-focus-visible/thread:border-solid group-focus-visible/thread:border-workbench-rule group-focus-visible/thread:bg-raised group-focus-visible/thread:px-[7px] group-focus-visible/thread:py-0.5 group-focus-visible/thread:text-xs group-focus-visible/thread:font-medium group-focus-visible/thread:text-workbench-text group-focus-visible/thread:shadow-float pointer-events-none">
        {label}
      </span>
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
  onWorktrees,
  worktreeLabel,
  onNewInProject,
  onOpen,
  onRefreshProjects,
  onSearch,
  onSettings,
}: NavProps) {
  const mac = /mac/i.test(navigator.platform);
  return (
    <nav
      className="sidebar nav-workbench flex h-full min-h-0 flex-col overflow-hidden border-0 bg-workbench-shell text-workbench-text [@media(max-width:750px)]:absolute [@media(max-width:750px)]:inset-y-0 [@media(max-width:750px)]:left-0 [@media(max-width:750px)]:z-drawer [@media(max-width:750px)]:w-[var(--navw)] [@media(max-width:750px)]:shadow-float"
      aria-label={tr("项目与会话")}
    >
      <div
        className="nav-chrome flex h-[var(--ui-titlebar-height)] shrink-0 items-center pr-2 pl-[46px] text-lg font-[650] tracking-[0.025em] text-workbench-text win-inline:pl-4"
        aria-hidden="true"
      >
        Clew
      </div>
      {browserActivity}
      <div className="nav-primary grid gap-1 px-2 pt-1 pb-4">
        <Button
          variant="ghost"
          className={command}
          type="button"
          disabled={!activeId}
          onClick={onNew}
          data-testid="new-thread"
        >
          <SquarePen aria-hidden="true" size={16} />
          {tr("新建对话")}
        </Button>
        {onWorktrees && (
          <Button
            variant="ghost"
            className={command}
            type="button"
            disabled={!activeId}
            onClick={onWorktrees}
            title={worktreeLabel || "隔离工作区"}
            data-testid="worktrees"
          >
            <GitBranch aria-hidden="true" size={16} />
            <span className="truncate">{worktreeLabel || "隔离工作区"}</span>
          </Button>
        )}

        <Button
          variant="ghost"
          className={command}
          type="button"
          onClick={onSearch}
          aria-keyshortcuts={mac ? "Meta+K" : "Control+K"}
        >
          <Search aria-hidden="true" size={16} />
          {tr("查找会话")}
          <kbd className="ml-auto whitespace-nowrap text-[10px] text-workbench-muted opacity-75">
            {mac ? "⌘ K" : "Ctrl K"}
          </kbd>
        </Button>
      </div>
      <div className="nav-project-heading flex items-center gap-0.5 pr-2 pb-1 pl-[15px]">
        <h2 className="m-0 text-xs font-normal leading-[18px] text-workbench-muted">
          {tr("项目")}
        </h2>
        <Button
          type="button"
          variant="ghost"
          className="nav-project-refresh ml-auto size-6 p-0 text-workbench-muted hover:bg-workbench-hover"
          data-testid="projects-refresh"
          aria-label={tr("刷新项目")}
          title={tr("刷新项目")}
          onClick={onRefreshProjects}
        >
          <RefreshCw aria-hidden="true" size={13} />
        </Button>
        <Button
          type="button"
          variant="ghost"
          className="size-6 p-0 text-workbench-muted hover:bg-workbench-hover"
          data-testid="project-open"
          aria-label={tr("打开文件夹")}
          title={tr("打开文件夹")}
          disabled={opening}
          onClick={onOpen}
        >
          <Plus aria-hidden="true" size={15} />
        </Button>
      </div>
      <div className="project-list min-h-0 flex-1 overflow-auto px-2 pt-0 pb-3">
        {!projects.length && (
          <p className="sidebar-empty m-0 px-3 py-1.5 text-xs text-workbench-muted">
            {tr("打开一个文件夹即可开始。")}
          </p>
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
            <section
              className="project-group [&+.project-group]:mt-1.5"
              key={p.id}
            >
              <div
                className={cn(
                  "nav-project-wrap group/nav-row grid min-w-0 grid-cols-[minmax(0,1fr)_repeat(2,26px)] items-center rounded-[10px]",
                  current
                    ? "bg-nav-selected"
                    : "hover:bg-workbench-hover focus-within:bg-workbench-hover",
                )}
              >
                <RowMenu
                  label={tr("管理项目 ") + p.label}
                  menuLabel={tr("项目操作")}
                  test={"project-menu-" + p.id}
                  items={projectItems()}
                  onAction={(action) => onProjectAction(p.id, action)}
                  content={(triggers) => (
                    <Button
                      type="button"
                      variant="ghost"
                      className="project-row nav-project-row grid h-auto min-h-8 min-w-0 w-full grid-cols-[28px_minmax(0,1fr)] gap-0 rounded-[10px] bg-transparent py-1 pr-0.5 pl-0 text-left text-base font-medium leading-5 text-workbench-text hover:bg-transparent focus-visible:ring-inset"
                      data-testid={"project-" + p.id}
                      aria-current={current ? "true" : undefined}
                      aria-controls={panel}
                      aria-expanded={p.expanded}
                      title={p.distinctPath || p.label}
                      aria-label={
                        p.distinctPath && `${p.label} · ${p.distinctPath}`
                      }
                      onClick={() => onToggleProject(p.id)}
                      {...triggers}
                    >
                      <span
                        className="nav-project-icon grid place-items-center text-workbench-muted"
                        aria-hidden="true"
                      >
                        {p.expanded ? (
                          <FolderOpen size={15} />
                        ) : (
                          <Folder size={15} />
                        )}
                      </span>
                      <span className="truncate">{p.label}</span>
                    </Button>
                  )}
                />
                <Button
                  type="button"
                  variant="ghost"
                  className={cn(rowAction, "h-full p-0")}
                  data-testid={"project-new-" + p.id}
                  aria-label={newLabel}
                  title={newLabel}
                  onClick={() => onNewInProject(p.id)}
                >
                  <SquarePen aria-hidden="true" size={15} />
                </Button>
              </div>
              <div id={panel} hidden={!p.expanded}>
                {p.expanded && (
                  <>
                    <div
                      className="thread-list mt-px border-0 p-0"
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
                          <Button
                            type="button"
                            variant="ghost"
                            className={cn(
                              "thread-row group/thread grid h-auto min-h-8 min-w-0 w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-1 rounded-[10px] bg-transparent py-1 pr-px pl-9 text-left text-base font-normal leading-5 text-workbench-text hover:bg-transparent focus-visible:ring-inset",
                              t.selected && "selected",
                            )}
                            aria-current={t.selected ? "page" : undefined}
                            title={t.title}
                            data-testid={
                              t.id ? "thread-" + t.id : "live-" + t.live
                            }
                            onClick={() => onThread(p.id, t.key)}
                            {...triggers}
                          >
                            <span className="nav-thread-title truncate">
                              {t.favorite && (
                                <i
                                  className="mr-1 text-warn not-italic"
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
                          </Button>
                        );
                        return (
                          <div
                            className={cn(
                              "nav-thread-wrap group/nav-row my-px grid min-w-0 grid-cols-[minmax(0,1fr)_26px] items-center rounded-[10px]",
                              t.selected
                                ? "active bg-nav-selected"
                                : "hover:bg-workbench-hover focus-within:bg-workbench-hover",
                            )}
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
                        <p className="sidebar-empty m-0 py-1.5 pr-3 pl-9 text-xs text-workbench-muted">
                          {p.loading && !p.catalogLoaded
                            ? tr("正在读取会话…")
                            : tr("还没有可见会话")}
                        </p>
                      )}
                      {p.hasMore && (
                        <Button
                          type="button"
                          variant="ghost"
                          className="nav-thread-pagination h-auto min-h-7 w-full justify-start py-1 pr-2 pl-9 text-xs font-normal text-workbench-muted hover:bg-workbench-hover"
                          disabled={p.loading}
                          onClick={() => onMore(p.id)}
                        >
                          {p.loading ? tr("正在加载…") : tr("载入更早的会话")}
                        </Button>
                      )}
                    </div>
                  </>
                )}
              </div>
            </section>
          );
        })}
      </div>
      <footer className="nav-footer border-0 px-2 pt-1.5 pb-2">
        <Button
          variant="ghost"
          className={command}
          type="button"
          data-testid="settings"
          onClick={onSettings}
          aria-keyshortcuts={mac ? "Meta+," : "Control+,"}
        >
          <Settings aria-hidden="true" size={16} />
          {tr("设置")}
        </Button>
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
  const previousFocus = useRef(document.activeElement);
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
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <DialogContent
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (
            previousFocus.current instanceof HTMLElement &&
            previousFocus.current.isConnected
          )
            previousFocus.current.focus({ preventScroll: true });
        }}
        className="max-w-[420px]"
        aria-describedby={undefined}
        closeLabel={tr("关闭")}
      >
        <DialogTitle>
          {project ? tr("项目显示名称") : tr("重命名会话")}
        </DialogTitle>
        <form
          className={formStyle}
          aria-busy={busy || undefined}
          onSubmit={(e) => {
            e.preventDefault();
            if (!busy) save();
          }}
        >
          <label className="grid min-w-0 gap-[5px] text-sm font-medium">
            <span>{project ? tr("显示名称") : tr("会话标题")}</span>
            <span className="flex min-w-0 items-stretch rounded-lg border border-solid border-control bg-raised focus-within:border-focus focus-within:ring-1 focus-within:ring-focus">
              <span
                className="grid w-9 shrink-0 place-items-center border-0 border-r border-solid border-subtle text-muted"
                aria-hidden="true"
              >
                {project ? <Folder size={16} /> : <SquarePen size={16} />}
              </span>
              <Input
                className="h-9 flex-1 border-0 bg-transparent px-[9px] py-1.5 focus-visible:ring-0 focus-visible:ring-offset-0"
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
          <p className={helpStyle} id={helpId}>
            {project
              ? tr("名称只在本机桌面显示，不会重命名文件夹。留空恢复文件夹名。")
              : tr("留空则恢复默认标题。")}
          </p>
          {error && (
            <p className={errorStyle} id={errorId} role="alert">
              {error}
            </p>
          )}
          <footer className={actionsStyle}>
            <Button type="button" disabled={busy} onClick={close}>
              {tr("取消")}
            </Button>
            <Button type="submit" variant="primary" disabled={busy}>
              {busy ? tr("正在保存…") : tr("保存名称")}
            </Button>
          </footer>
        </form>
      </DialogContent>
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
  const previousFocus = useRef(document.activeElement);
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <DialogContent
        className="max-w-[420px]"
        closeLabel={tr("关闭")}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          if (
            previousFocus.current instanceof HTMLElement &&
            previousFocus.current.isConnected
          )
            previousFocus.current.focus({ preventScroll: true });
        }}
      >
        <DialogTitle>{tr("从桌面移除项目")}</DialogTitle>
        <DialogDescription>
          {tr("仅从此桌面的项目列表移除。")}
        </DialogDescription>
        <div className={formStyle} aria-busy={busy || undefined}>
          <div className="grid min-w-0 grid-cols-[17px_minmax(0,1fr)] items-start gap-2 rounded-lg border border-solid border-subtle bg-surface p-2.5 [&>svg]:text-muted">
            <Folder aria-hidden="true" size={17} />
            <div>
              <strong className="block text-sm font-semibold wrap-anywhere">
                {label}
              </strong>
              {path && (
                <code className="mt-0.5 block font-mono text-xs leading-[1.45] text-muted wrap-anywhere">
                  {path}
                </code>
              )}
            </div>
          </div>
          <p className={helpStyle}>
            {tr("不删除目录、会话历史或草稿。重新打开原目录即可恢复。")}
          </p>
          {error && (
            <p className={errorStyle} role="alert">
              {error}
            </p>
          )}
          <footer className={actionsStyle}>
            <Button type="button" disabled={busy} onClick={close}>
              {tr("取消")}
            </Button>
            <Button
              type="button"
              variant="primary"
              data-testid="project-remove-confirm"
              disabled={busy}
              onClick={confirm}
            >
              {busy ? tr("正在移除…") : tr("从桌面移除")}
            </Button>
          </footer>
        </div>
      </DialogContent>
    </Dialog>
  );
}
