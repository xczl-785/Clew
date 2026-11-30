import {
  type KeyboardEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
} from "react";
import { Icon } from "./parts";
import "./settings-pane.css";

const sections = [
  { id: "models", title: "模型与接入" },
  { id: "display", title: "桌面外观" },
  { id: "workspaces", title: "工作区与目录" },
  { id: "permissions", title: "权限与执行" },
] as const;
export type SettingsSection = (typeof sections)[number]["id"];

const compactQuery = "(max-width: 680px)";
const isCompact = () => window.matchMedia(compactQuery).matches;
function subscribeCompact(update: () => void) {
  const media = window.matchMedia(compactQuery);
  media.addEventListener("change", update);
  return () => media.removeEventListener("change", update);
}
const themes = [
  { id: "system", label: "跟随系统", icon: "screen" },
  { id: "light", label: "浅色", icon: "sun" },
  { id: "dark", label: "深色", icon: "moon" },
] as const;
type Theme = (typeof themes)[number]["id"];
export type SettingsPermissionMode = "ask" | "auto" | "full_access";
const permissions: { mode: SettingsPermissionMode; label: string }[] = [
  { mode: "ask", label: "每次需要时询问" },
  { mode: "auto", label: "自动审核" },
  { mode: "full_access", label: "完全访问" },
];

export function SettingsPane({
  section,
  onSection,
  close,
  closeDisabled,
  switchDisabled,
  modelContent,
  theme,
  onTheme,
  project,
  onRenameProject,
  permission,
  permissionBusy,
  permissionError,
  onPermission,
  retryPermission,
}: {
  section: SettingsSection;
  onSection: (section: SettingsSection) => void;
  close: () => void;
  closeDisabled: boolean;
  switchDisabled: boolean;
  modelContent: ReactNode;
  theme: Theme;
  onTheme: (theme: Theme) => void;
  project?: { label: string; path: string };
  onRenameProject: () => void;
  permission?: string;
  permissionBusy: boolean;
  permissionError: string;
  onPermission: (mode: SettingsPermissionMode) => void;
  retryPermission: () => void;
}) {
  const compact = useSyncExternalStore(subscribeCompact, isCompact);
  const heading = useRef<HTMLHeadingElement>(null);
  const main = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, []);
  useLayoutEffect(() => {
    if (main.current) main.current.scrollTop = 0;
  }, [section]);

  function navigateTabs(event: KeyboardEvent<HTMLDivElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
      return;
    const tabs = [
      ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
        '[role="tab"]',
      ),
    ];
    const index = tabs.indexOf(document.activeElement as HTMLButtonElement);
    if (index < 0) return;
    let next: number;
    if (event.key === "ArrowDown" || event.key === "ArrowRight")
      next = (index + 1) % tabs.length;
    else if (event.key === "ArrowUp" || event.key === "ArrowLeft")
      next = (index + tabs.length - 1) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    else return;
    event.preventDefault();
    event.stopPropagation();
    if (switchDisabled) return;
    onSection(sections[next]!.id);
    tabs[next]?.focus();
  }

  function panel(id: SettingsSection, contents: ReactNode) {
    const selected = section === id;
    return (
      <section
        className="cba-settings-section-panel"
        role="tabpanel"
        id={"cba-settings-panel-" + id}
        aria-labelledby={"cba-settings-tab-" + id}
        hidden={!selected}
        inert={!selected}
        tabIndex={selected ? 0 : -1}
      >
        <header className="cba-settings-section-head">
          <h2>{sections.find((item) => item.id === id)?.title}</h2>
        </header>
        {contents}
      </section>
    );
  }

  return (
    <section
      className="cba-settings-page"
      data-testid="settings-page"
      aria-labelledby="cba-settings-title"
    >
      <aside className="cba-settings-navigation" aria-label="设置导航">
        <button
          type="button"
          className="cba-settings-return"
          data-testid="settings-back"
          disabled={closeDisabled}
          onClick={close}
        >
          <Icon n="back" size={16} />
          返回 CBA Desktop
        </button>
        <h1 id="cba-settings-title" ref={heading} tabIndex={-1}>
          设置
        </h1>
        <div
          className="cba-settings-tablist"
          role="tablist"
          aria-label="设置分类"
          aria-orientation={compact ? "horizontal" : "vertical"}
          onKeyDown={navigateTabs}
        >
          {sections.map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              id={"cba-settings-tab-" + item.id}
              aria-controls={"cba-settings-panel-" + item.id}
              aria-selected={section === item.id}
              aria-disabled={
                switchDisabled && section !== item.id ? true : undefined
              }
              tabIndex={section === item.id ? 0 : -1}
              onClick={() => {
                if (!switchDisabled) onSection(item.id);
              }}
            >
              {item.title}
            </button>
          ))}
        </div>
      </aside>
      <div
        className="cba-settings-main"
        ref={main}
        data-testid="settings-scroll"
      >
        <div className="cba-settings-content">
          {panel("models", modelContent)}
          {panel(
            "display",
            <section
              className="cba-settings-card"
              aria-labelledby="cba-settings-theme"
            >
              <h3 id="cba-settings-theme">主题</h3>
              <p>仅在当前设备生效。</p>
              <div
                className="cba-settings-themes"
                role="group"
                aria-label="主题"
              >
                {themes.map((choice) => (
                  <button
                    type="button"
                    key={choice.id}
                    aria-pressed={theme === choice.id}
                    onClick={() => onTheme(choice.id)}
                  >
                    <Icon n={choice.icon} size={16} />
                    {choice.label}
                  </button>
                ))}
              </div>
            </section>,
          )}
          {panel(
            "workspaces",
            <section
              className="cba-settings-card"
              aria-labelledby="cba-settings-folder"
            >
              <h3 id="cba-settings-folder">当前文件夹</h3>
              {project ? (
                <>
                  <p>
                    <strong className="cba-settings-project">
                      {project.label}
                    </strong>
                  </p>
                  <p>修改显示名称只影响本桌面，不会改动实际目录。</p>
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    data-testid="project-rename"
                    onClick={onRenameProject}
                  >
                    修改桌面显示名称
                  </button>
                  <details>
                    <summary>显示本机路径</summary>
                    <code className="cba-settings-path">{project.path}</code>
                  </details>
                </>
              ) : (
                <p>
                  尚未打开文件夹。返回工作台打开一个文件夹后，可在这里查看路径和修改显示名称。
                </p>
              )}
            </section>,
          )}
          {panel(
            "permissions",
            <section
              className="cba-settings-card"
              aria-labelledby="cba-settings-permission"
              aria-busy={permissionBusy || undefined}
            >
              <h3 id="cba-settings-permission">共享默认权限</h3>
              <p>与 CLI/TUI 共用，只影响新建会话。提高权限前会再次确认。</p>
              {!project ? (
                <p>返回工作台打开一个文件夹后，即可查看和修改默认权限。</p>
              ) : permission ? (
                <label className="cba-settings-control">
                  默认权限
                  <select
                    value={permission}
                    onChange={(event) => {
                      const choice = permissions.find(
                        (item) => item.mode === event.target.value,
                      );
                      if (choice) onPermission(choice.mode);
                    }}
                    disabled={permissionBusy}
                  >
                    {!permissions.some((item) => item.mode === permission) && (
                      <option value={permission} disabled>
                        未知
                      </option>
                    )}
                    {permissions.map((choice) => (
                      <option key={choice.mode} value={choice.mode}>
                        {choice.label}
                      </option>
                    ))}
                  </select>
                </label>
              ) : permissionBusy ? (
                <p role="status">正在读取本机配置…</p>
              ) : null}
              {permissionError && (
                <div className="cba-settings-error" role="alert">
                  <p>{permissionError}</p>
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    disabled={permissionBusy}
                    onClick={retryPermission}
                  >
                    重新读取
                  </button>
                </div>
              )}
            </section>,
          )}
        </div>
      </div>
    </section>
  );
}
