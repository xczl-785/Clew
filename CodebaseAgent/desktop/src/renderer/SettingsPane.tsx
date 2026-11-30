import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { DesktopSources, ShellUI } from "../shared";
import {
  codeFont,
  primaryKey,
  sendKeyLabel,
  sendKeys,
  uiFont,
} from "../desktop-preferences";
import { Icon } from "./parts";
import "./settings-pane.css";

const sections = [
  { id: "models", title: "模型与接入" },
  { id: "general", title: "通用" },
  { id: "display", title: "桌面外观" },
  { id: "shortcuts", title: "快捷键" },
  { id: "archives", title: "已归档会话" },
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

type Preferences = Pick<
  ShellUI,
  "sendKey" | "followUp" | "uiFontSize" | "codeFontSize" | "showContext"
>;

function PermissionFacts({
  project,
  permission,
  configMissing,
  hasSession,
}: {
  project?: { label: string; path: string };
  permission?: string;
  configMissing: boolean;
  hasSession: boolean;
}) {
  const [sources, setSources] = useState<DesktopSources>();
  useEffect(() => {
    let current = true;
    void window.cba.desktopSources?.().then(
      (result) => {
        if (current) setSources(result);
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, []);
  const platform =
    sources?.platform === "darwin"
      ? "macOS"
      : sources?.platform === "win32"
        ? "Windows"
        : sources?.platform === "linux"
          ? "Linux"
          : "未报告";
  return (
    <section
      className="cba-settings-card"
      aria-labelledby="cba-settings-facts"
      data-testid="settings-permission-facts"
    >
      <h3 id="cba-settings-facts">权限与配置来源</h3>
      <p>只读。当前会话权限与新会话的共享默认值分开。</p>
      <dl className="cba-settings-facts">
        <dt>新建会话默认</dt>
        <dd>
          {permissions.find((item) => item.mode === permission)?.label ??
            "未读取"}
          {configMissing && "（内置默认）"}
        </dd>
        <dt>当前会话有效权限</dt>
        <dd>
          {hasSession
            ? "桌面未收到此会话的有效权限与路径规则，不能从默认值推断。"
            : "未选中由本桌面持有的会话。"}
        </dd>
        <dt>已选工作区</dt>
        <dd>
          {project?.label ?? "未选择"}
          {project && (
            <details>
              <summary>显示绑定的目录</summary>
              <code className="cba-settings-path">{project.path}</code>
            </details>
          )}
        </dd>
        <dt>宿主平台</dt>
        <dd>{platform}</dd>
        <dt>共享配置</dt>
        <dd>
          {sources?.sharedConfig ? (
            <code className="cba-settings-path">{sources.sharedConfig}</code>
          ) : (
            "路径未报告"
          )}
        </dd>
        <dt>桌面本机偏好</dt>
        <dd>
          {sources?.desktopState ? (
            <code className="cba-settings-path">{sources.desktopState}</code>
          ) : (
            "路径未报告"
          )}
        </dd>
      </dl>
      <p>此处不展开 CLI 自选配置文件、项目规则内容或实际沙箱授权。</p>
    </section>
  );
}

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
  preferences,
  onPreferences,
  archiveContent,
  configMissing,
  hasSession,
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
  preferences: Preferences;
  onPreferences: (patch: Preferences) => void;
  archiveContent: ReactNode;
  configMissing: boolean;
  hasSession: boolean;
}) {
  const mac = /mac/i.test(navigator.platform);
  const modifier = primaryKey(mac);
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
            "general",
            <section
              className="cba-settings-card"
              aria-labelledby="cba-settings-composer"
            >
              <h3 id="cba-settings-composer">消息输入</h3>
              <p>只影响本机下次提交，既有草稿与待发队列保持原样。</p>
              <label className="cba-settings-control">
                发送快捷键
                <select
                  data-testid="settings-send-key"
                  value={preferences.sendKey ?? "enter"}
                  onChange={(event) => {
                    const choice = sendKeys.find(
                      (value) => value === event.target.value,
                    );
                    if (choice) onPreferences({ sendKey: choice });
                  }}
                >
                  {sendKeys.map((choice) => (
                    <option key={choice} value={choice}>
                      {sendKeyLabel(choice, mac)}
                    </option>
                  ))}
                </select>
              </label>
              <label className="cba-settings-control">
                运行中消息
                <select
                  data-testid="settings-follow-up"
                  value={preferences.followUp ?? "steer"}
                  onChange={(event) => {
                    if (
                      event.target.value === "queue" ||
                      event.target.value === "steer"
                    )
                      onPreferences({ followUp: event.target.value });
                  }}
                >
                  <option value="steer">插入本轮指示</option>
                  <option value="queue">排到下一轮</option>
                </select>
              </label>
              <p>运行时仍可用输入栏的另一按钮临时选择另一种方式。</p>
            </section>,
          )}
          {panel(
            "display",
            <>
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
              </section>
              <section
                className="cba-settings-card"
                aria-labelledby="cba-settings-font"
              >
                <h3 id="cba-settings-font">字号</h3>
                <p>
                  对话正文、输入框与设置文字可调；代码字号独立。更改立即预览。
                </p>
                {(
                  [
                    ["uiFontSize", "界面与正文", uiFont, "settings-ui-font"],
                    ["codeFontSize", "代码", codeFont, "settings-code-font"],
                  ] as const
                ).map(([key, label, size, testId]) => (
                  <label className="cba-settings-font" key={key}>
                    <span>
                      {label}{" "}
                      <output>{preferences[key] ?? size.default}px</output>
                    </span>
                    <input
                      type="range"
                      data-testid={testId}
                      min={size.min}
                      max={size.max}
                      step={1}
                      value={preferences[key] ?? size.default}
                      onChange={(event) =>
                        onPreferences({ [key]: event.target.valueAsNumber })
                      }
                    />
                  </label>
                ))}
                <div className="cba-settings-font-preview">
                  <span>对话正文预览</span>
                  <code>let answer = 42;</code>
                </div>
                <button
                  type="button"
                  className="cba-settings-secondary"
                  data-testid="settings-font-reset"
                  onClick={() =>
                    onPreferences({
                      uiFontSize: uiFont.default,
                      codeFontSize: codeFont.default,
                    })
                  }
                >
                  恢复默认字号
                </button>
              </section>
              <section
                className="cba-settings-card"
                aria-labelledby="cba-settings-conversation-display"
              >
                <h3 id="cba-settings-conversation-display">对话显示</h3>
                <label className="cba-settings-check">
                  <input
                    data-testid="settings-context-usage"
                    type="checkbox"
                    checked={preferences.showContext !== false}
                    onChange={(event) =>
                      onPreferences({ showContext: event.target.checked })
                    }
                  />{" "}
                  在输入框显示上下文用量
                </label>
                <p>只隐藏显示，不改变上下文容量、压缩或用量统计。</p>
              </section>
            </>,
          )}
          {panel(
            "shortcuts",
            <section
              className="cba-settings-card"
              aria-labelledby="cba-settings-shortcuts"
            >
              <h3 id="cba-settings-shortcuts">本机快捷键</h3>
              <p>速查，不更改按键绑定。</p>
              <dl className="cba-settings-facts cba-settings-shortcut-list">
                <dt>查找已加载会话</dt>
                <dd>
                  <kbd>{modifier} + K</kbd>
                </dd>
                <dt>在当前会话查找</dt>
                <dd>
                  <kbd>{modifier} + F</kbd>
                </dd>
                <dt>显示或隐藏侧栏</dt>
                <dd>
                  <kbd>{modifier} + B</kbd>
                </dd>
                <dt>打开设置</dt>
                <dd>
                  <kbd>{modifier} + ,</kbd>
                </dd>
                <dt>关闭当前面板</dt>
                <dd>
                  <kbd>Esc</kbd>（视当前焦点）
                </dd>
                <dt>提交消息</dt>
                <dd>{sendKeyLabel(preferences.sendKey ?? "enter", mac)}</dd>
                <dt>输入框换行</dt>
                <dd>
                  <kbd>Shift + Enter</kbd>
                </dd>
              </dl>
            </section>,
          )}
          {panel("archives", section === "archives" ? archiveContent : null)}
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
            <>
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
                      {!permissions.some(
                        (item) => item.mode === permission,
                      ) && (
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
              </section>
              {section === "permissions" && (
                <PermissionFacts
                  project={project}
                  permission={permission}
                  configMissing={configMissing}
                  hasSession={hasSession}
                />
              )}
            </>,
          )}
        </div>
      </div>
    </section>
  );
}
