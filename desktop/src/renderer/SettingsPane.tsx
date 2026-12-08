import { tr, useI18n } from "./i18n";
import { LanguageSettings } from "./LanguageSettings";
import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { Project, ShellUI } from "../shared";
import {
  codeFont,
  primaryKey,
  sendKeyLabel,
  sendKeys,
  uiFont,
} from "../desktop-preferences";
import { Icon } from "./parts";
import { SettingsFilter } from "./SettingsFilter";
import { filterSettingsShortcuts, settingsShortcuts } from "./settings-search";
import { SettingsWorkspaces } from "./SettingsWorkspaces";
import "./settings-pane.css";

const sections = [
  { id: "general", title: "通用", icon: "settings" },
  { id: "display", title: "桌面外观", icon: "sun" },
  { id: "shortcuts", title: "快捷键", icon: "keyboard" },
  { id: "models", title: "模型与接入", icon: "layers" },
  { id: "mcp", title: "MCP 服务", icon: "plug" },
  { id: "workspaces", title: "工作区与目录", icon: "folder" },
  { id: "permissions", title: "权限与执行", icon: "lock" },
  { id: "archives", title: "已归档会话", icon: "archive" },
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
  { id: "light", label: "浅色", icon: "sun" },
  { id: "dark", label: "深色", icon: "moon" },
  { id: "system", label: "跟随系统", icon: "screen" },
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

function SettingsNavIcon({
  icon,
}: {
  icon: (typeof sections)[number]["icon"];
}) {
  if (icon !== "keyboard" && icon !== "archive" && icon !== "plug")
    return <Icon n={icon} size={16} />;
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
      {icon === "plug" ? (
        <path d="M9 7V3m6 4V3M6 7h12m-2 0v4a4 4 0 0 1-8 0V7m4 8v6" />
      ) : icon === "keyboard" ? (
        <>
          <rect x="3" y="6" width="18" height="12" rx="2" />
          <path d="M7 10h.01m3.3 0h.01m3.3 0h.01m3.3 0h.01M7 14h.01m3 0h4m3 0h.01" />
        </>
      ) : (
        <>
          <rect x="3" y="4" width="18" height="5" rx="1" />
          <path d="M5 9v10a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V9m-9 4h4" />
        </>
      )}
    </svg>
  );
}

function SettingRow({
  title,
  description,
  input,
  children,
}: {
  title: string;
  description?: ReactNode;
  input?: string;
  children?: ReactNode;
}) {
  return (
    <div className="cba-settings-row">
      <div className="cba-settings-row-copy">
        {input ? (
          <label className="cba-settings-row-title" htmlFor={input}>
            {title}
          </label>
        ) : (
          <div className="cba-settings-row-title">{title}</div>
        )}
        {description ? (
          <p className="cba-settings-row-description">{description}</p>
        ) : null}
      </div>
      {children ? (
        <div className="cba-settings-row-control">{children}</div>
      ) : null}
    </div>
  );
}

function FontSizeControl({
  id,
  value,
  range,
  change,
}: {
  id: string;
  value: number;
  range: { min: number; max: number };
  change: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  return (
    <span className="cba-settings-number">
      <input
        id={id}
        type="number"
        data-testid={id}
        min={range.min}
        max={range.max}
        step={1}
        value={draft}
        onChange={(event) => {
          const input = event.currentTarget;
          setDraft(input.value);
          const next = input.valueAsNumber;
          if (Number.isInteger(next) && next >= range.min && next <= range.max)
            change(next);
        }}
        onBlur={() => setDraft(String(value))}
      />
      <span aria-hidden="true">px</span>
    </span>
  );
}

// Static sample: show both typography and the live palette without reading a project.
function AppearancePreview() {
  return (
    <div className="cba-settings-font-preview">
      <span className="cba-settings-preview-caption">
        {tr("对话正文与代码预览")}
      </span>
      <code
        className="cba-settings-preview-diff"
        data-testid="settings-diff-preview"
        dir="ltr"
      >
        {(["before", "after"] as const).map((side) => {
          const before = side === "before";
          const change = before ? "removed" : "added";
          return (
            <span
              className="cba-settings-preview-side"
              data-diff-side={side}
              key={side}
              role="group"
              aria-label={before ? tr("修改前") : tr("修改后")}
            >
              <span className="cba-settings-preview-line">
                <span
                  className="cba-settings-preview-gutter"
                  aria-hidden="true"
                >
                  1
                </span>
                <span>
                  <span className="cba-settings-preview-keyword">const</span>
                  {" policy = {"}
                </span>
              </span>
              <span
                className="cba-settings-preview-line"
                data-diff-change={change}
              >
                <span
                  className="cba-settings-preview-gutter"
                  aria-hidden="true"
                >
                  {before ? "2 −" : "2 +"}
                </span>
                <span>
                  {"  retries: "}
                  <span className="cba-settings-preview-number">
                    {before ? "1" : "3"}
                  </span>
                  {","}
                </span>
              </span>
              <span
                className="cba-settings-preview-line"
                data-diff-change={change}
              >
                <span
                  className="cba-settings-preview-gutter"
                  aria-hidden="true"
                >
                  {before ? "3 −" : "3 +"}
                </span>
                <span>
                  {"  delayMs: "}
                  <span className="cba-settings-preview-number">
                    {before ? "500" : "750"}
                  </span>
                  {","}
                </span>
              </span>
              <span className="cba-settings-preview-line">
                <span
                  className="cba-settings-preview-gutter"
                  aria-hidden="true"
                >
                  4
                </span>
                <span>{"};"}</span>
              </span>
            </span>
          );
        })}
      </code>
    </div>
  );
}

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
  return (
    <section
      className="cba-settings-area"
      aria-labelledby="cba-settings-facts"
      data-testid="settings-permission-facts"
    >
      <div className="cba-settings-group-head">
        <h3 id="cba-settings-facts">{tr("权限事实")}</h3>
        <p>{tr("只读。当前会话权限与新会话的共享默认值分开。")}</p>
      </div>
      <dl className="cba-settings-card cba-settings-group cba-settings-facts">
        <div>
          <dt>{tr("新建会话默认")}</dt>
          <dd>
            {tr(
              permissions.find((item) => item.mode === permission)?.label ??
                "未读取",
            )}
            {configMissing && tr("（内置默认）")}
          </dd>
        </div>
        <div>
          <dt>
            {tr("当前会话有效权限")}
            <small>
              {hasSession
                ? tr("桌面未收到此会话的有效权限与路径规则，不能从默认值推断。")
                : tr("未选中由本桌面持有的会话。")}
            </small>
          </dt>
          <dd>{hasSession ? tr("未报告") : tr("未附着")}</dd>
        </div>
        <div>
          <dt>{tr("已选工作区")}</dt>
          <dd>
            {project?.label ?? tr("未选择")}
            {project && (
              <details>
                <summary>{tr("显示绑定的目录")}</summary>
                <code className="cba-settings-path">{project.path}</code>
              </details>
            )}
          </dd>
        </div>
      </dl>
      <p className="cba-settings-footnote">
        {tr("配置位置见「工作区与目录」。此处不展开项目规则或实际沙箱授权。")}
      </p>
    </section>
  );
}

export function SettingsPane({
  browserActivity,
  section,
  onSection,
  close,
  closeDisabled,
  switchDisabled,
  modelContent,
  mcpContent,
  theme,
  onTheme,
  project,
  projects,
  openingWorkspace,
  workspaceOpenProblem,
  onOpenWorkspace,
  onRenameProject,
  permission,
  permissionBusy,
  permissionError,
  onPermission,
  retryPermission,
  preferences,
  onPreferences,
  backgroundNotifications,
  archiveContent,
  configMissing,
  hasSession,
}: {
  browserActivity?: ReactNode;
  section: SettingsSection;
  onSection: (section: SettingsSection) => void;
  close: () => void;
  closeDisabled: boolean;
  switchDisabled: boolean;
  modelContent: ReactNode;
  mcpContent: ReactNode;
  theme: Theme;
  onTheme: (theme: Theme) => void;
  project?: Project;
  projects: readonly Project[];
  openingWorkspace: boolean;
  workspaceOpenProblem: string;
  onOpenWorkspace: () => void;
  onRenameProject: () => void;
  permission?: string;
  permissionBusy: boolean;
  permissionError: string;
  onPermission: (mode: SettingsPermissionMode) => void;
  retryPermission: () => void;
  preferences: Preferences;
  onPreferences: (patch: Preferences) => void;
  backgroundNotifications: {
    enabled: boolean;
    available: boolean;
    saving: boolean;
    problem: string;
    change: (enabled: boolean) => void;
  };
  archiveContent: ReactNode;
  configMissing: boolean;
  hasSession: boolean;
}) {
  const notificationUnavailable =
    backgroundNotifications.saving || !backgroundNotifications.available;
  const mac = /mac/i.test(navigator.platform);
  const modifier = primaryKey(mac);
  const t = useI18n();
  const [shortcutQuery, setShortcutQuery] = useState("");
  const shortcuts = filterSettingsShortcuts(
    settingsShortcuts(mac, preferences.sendKey ?? "enter", tr),
    shortcutQuery,
  );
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

  function panel(
    id: SettingsSection,
    contents: ReactNode,
    customHeader = false,
  ) {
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
        {!customHeader && (
          <header className="cba-settings-section-head">
            <h2 tabIndex={-1}>
              {tr(sections.find((item) => item.id === id)?.title ?? "")}
            </h2>
          </header>
        )}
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
      <aside className="cba-settings-navigation" aria-label={tr("设置导航")}>
        <button
          type="button"
          className="cba-settings-return"
          data-testid="settings-back"
          disabled={closeDisabled}
          onClick={close}
        >
          <Icon n="back" size={16} />
          {tr("返回 Clew Desktop")}
        </button>
        {browserActivity}
        <h1
          id="cba-settings-title"
          className="cba-settings-sr"
          ref={heading}
          tabIndex={-1}
        >
          {tr("设置")}
        </h1>
        <div
          className="cba-settings-tablist"
          role="tablist"
          aria-label={tr("设置分类")}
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
              <SettingsNavIcon icon={item.icon} />
              <span>{tr(item.title)}</span>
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
          {panel("mcp", section === "mcp" ? mcpContent : null, true)}
          {panel(
            "general",
            <>
              <LanguageSettings />
              <section
                className="cba-settings-area"
                aria-labelledby="settings-input-title"
              >
                <div className="cba-settings-group-head">
                  <h3 id="settings-input-title">{tr("消息输入")}</h3>
                </div>
                <div className="cba-settings-card cba-settings-group">
                  <SettingRow
                    title={tr("发送快捷键")}
                    input="settings-send-key"
                    description={tr(
                      "选择 Enter 发送，或用组合键发送多行或所有消息。设置只影响本机下一次提交。",
                    )}
                  >
                    <select
                      className="cba-settings-select"
                      title={tr(
                        sendKeyLabel(preferences.sendKey ?? "enter", mac),
                      )}
                      id="settings-send-key"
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
                          {tr(sendKeyLabel(choice, mac))}
                        </option>
                      ))}
                    </select>
                  </SettingRow>
                  <SettingRow
                    title={tr("运行中消息")}
                    input="settings-follow-up"
                    description={tr(
                      "决定执行期间发送的消息是插入本轮，还是排到下一轮。",
                    )}
                  >
                    <select
                      className="cba-settings-select"
                      id="settings-follow-up"
                      data-testid="settings-follow-up"
                      value={preferences.followUp ?? "steer"}
                      onChange={(event) => {
                        const value = event.target.value;
                        if (value === "queue" || value === "steer")
                          onPreferences({ followUp: value });
                      }}
                    >
                      <option value="steer">{tr("插入本轮指示")}</option>
                      <option value="queue">{tr("排到下一轮")}</option>
                    </select>
                  </SettingRow>
                </div>
              </section>
              <section
                className="cba-settings-area"
                aria-labelledby="settings-notification-title"
              >
                <div className="cba-settings-group-head">
                  <h3 id="settings-notification-title">{tr("通知")}</h3>
                </div>
                <div className="cba-settings-card cba-settings-group">
                  <SettingRow
                    title={tr("后台通知")}
                    input="settings-background-notifications"
                    description={
                      <span id="settings-notification-description">
                        {tr(
                          "窗口未获焦时提醒回合完成或待审批。通知只显示提醒类型，可能被系统屏蔽；关闭应用后不在后台继续运行。",
                        )}
                      </span>
                    }
                  >
                    <input
                      id="settings-background-notifications"
                      className="cba-settings-switch"
                      data-testid="settings-background-notifications"
                      type="checkbox"
                      aria-describedby="settings-notification-description"
                      checked={backgroundNotifications.enabled}
                      aria-busy={backgroundNotifications.saving || undefined}
                      aria-disabled={notificationUnavailable || undefined}
                      onClick={(event) => {
                        if (notificationUnavailable) event.preventDefault();
                      }}
                      onChange={(event) => {
                        if (!notificationUnavailable)
                          backgroundNotifications.change(event.target.checked);
                      }}
                    />
                  </SettingRow>
                </div>
                {backgroundNotifications.saving && (
                  <p className="cba-settings-footnote" role="status">
                    {tr("正在保存通知设置…")}
                  </p>
                )}
                {backgroundNotifications.problem && (
                  <p className="cba-settings-error" role="alert">
                    {backgroundNotifications.problem}
                  </p>
                )}
              </section>
            </>,
          )}
          {panel(
            "display",
            <>
              <section
                className="cba-settings-card cba-settings-group"
                aria-label={tr("主题预览")}
              >
                <SettingRow
                  title={tr("主题")}
                  description={tr(
                    "使用浅色、深色或跟随系统，仅在当前设备生效。",
                  )}
                >
                  <div
                    className="cba-settings-themes"
                    role="group"
                    aria-label={tr("主题")}
                  >
                    {themes.map((choice) => (
                      <button
                        type="button"
                        key={choice.id}
                        aria-pressed={theme === choice.id}
                        onClick={() => onTheme(choice.id)}
                      >
                        <Icon n={choice.icon} size={14} />
                        {tr(choice.label)}
                      </button>
                    ))}
                  </div>
                </SettingRow>
                <AppearancePreview />
              </section>
              <section
                className="cba-settings-area"
                aria-labelledby="settings-font-title"
              >
                <div className="cba-settings-group-head cba-settings-heading-with-action">
                  <h3 id="settings-font-title">{tr("字号")}</h3>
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
                    {tr("恢复默认字号")}
                  </button>
                </div>
                <div className="cba-settings-card cba-settings-group">
                  <SettingRow
                    title={tr("界面与正文字号")}
                    input="settings-ui-font"
                    description={tr("调整对话正文、输入框和设置文字的字号。")}
                  >
                    <FontSizeControl
                      id="settings-ui-font"
                      range={uiFont}
                      value={preferences.uiFontSize ?? uiFont.default}
                      change={(value) => onPreferences({ uiFontSize: value })}
                    />
                  </SettingRow>
                  <SettingRow
                    title={tr("代码字号")}
                    input="settings-code-font"
                    description={tr("独立调整代码和差异视图的字号。")}
                  >
                    <FontSizeControl
                      id="settings-code-font"
                      range={codeFont}
                      value={preferences.codeFontSize ?? codeFont.default}
                      change={(value) => onPreferences({ codeFontSize: value })}
                    />
                  </SettingRow>
                </div>
              </section>
              <section
                className="cba-settings-area"
                aria-labelledby="settings-conversation-display"
              >
                <div className="cba-settings-group-head">
                  <h3 id="settings-conversation-display">{tr("对话显示")}</h3>
                </div>
                <div className="cba-settings-card cba-settings-group">
                  <SettingRow
                    title={tr("在输入框显示上下文用量")}
                    input="settings-context-usage"
                    description={tr(
                      "只隐藏显示，不改变上下文容量、压缩或用量统计。",
                    )}
                  >
                    <input
                      id="settings-context-usage"
                      className="cba-settings-switch"
                      data-testid="settings-context-usage"
                      type="checkbox"
                      checked={preferences.showContext !== false}
                      onChange={(event) =>
                        onPreferences({ showContext: event.target.checked })
                      }
                    />
                  </SettingRow>
                </div>
              </section>
            </>,
          )}
          {panel(
            "shortcuts",
            <section
              className="cba-settings-area cba-settings-keyboard"
              aria-label={tr("本机快捷键")}
            >
              <SettingsFilter
                id="settings-shortcut-search"
                label={tr("查找快捷键")}
                placeholder={t(
                  `输入命令名称或键序，如 ${modifier}+F`,
                  `Command or shortcut, e.g. ${modifier}+F`,
                  `輸入命令名稱或按鍵組合，如 ${modifier}+F`,
                )}
                value={shortcutQuery}
                onChange={setShortcutQuery}
                describedBy="settings-shortcut-scope"
              />
              <div className="cba-settings-shortcut-results">
                <table className="cba-settings-shortcuts">
                  <thead>
                    <tr>
                      <th scope="col">{tr("命令")}</th>
                      <th scope="col">{tr("快捷键")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {shortcuts.map(({ command, explanation, bindings }) => (
                      <tr className="cba-settings-shortcut-row" key={command}>
                        <th scope="row">
                          {command}
                          <small>{explanation}</small>
                        </th>
                        <td>
                          <div className="cba-settings-keybindings">
                            {bindings.map((keys) => (
                              <kbd
                                key={keys.join("+")}
                                title={keys.join(" + ")}
                              >
                                {keys
                                  .map((key) =>
                                    mac && key === "Shift" ? "⇧" : key,
                                  )
                                  .join(mac ? "" : " + ")}
                              </kbd>
                            ))}
                          </div>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {!shortcuts.length && (
                  <p
                    className="cba-settings-empty cba-settings-shortcuts-empty"
                    role="status"
                  >
                    {tr("没有匹配的快捷键。")}
                  </p>
                )}
              </div>
              <p className="cba-settings-footnote" id="settings-shortcut-scope">
                {tr("按命令或当前键序查找，不改变按键绑定。")}
              </p>
            </section>,
          )}
          {panel("archives", section === "archives" ? archiveContent : null)}
          {panel(
            "workspaces",
            section === "workspaces" ? (
              <SettingsWorkspaces
                projects={projects}
                currentId={project?.id}
                opening={openingWorkspace}
                disabled={closeDisabled}
                openProblem={workspaceOpenProblem}
                open={onOpenWorkspace}
                rename={onRenameProject}
              />
            ) : null,
          )}
          {panel(
            "permissions",
            <>
              <section
                className="cba-settings-area"
                aria-labelledby="cba-settings-permission"
                aria-busy={permissionBusy || undefined}
              >
                <div className="cba-settings-group-head">
                  <h3 id="cba-settings-permission">{tr("共享默认权限")}</h3>
                </div>
                <div className="cba-settings-card cba-settings-group">
                  <SettingRow
                    title={tr("默认权限")}
                    input={
                      project && permission
                        ? "settings-default-permission"
                        : undefined
                    }
                    description={tr(
                      "与 CLI/TUI 共用，只影响新建会话。提高权限前会再次确认。",
                    )}
                  >
                    {!project ? (
                      <span className="cba-settings-row-value">
                        {tr("未选择工作区")}
                      </span>
                    ) : permission ? (
                      <select
                        id="settings-default-permission"
                        className="cba-settings-select"
                        value={permission}
                        disabled={permissionBusy}
                        onChange={(event) => {
                          const choice = permissions.find(
                            (item) => item.mode === event.target.value,
                          );
                          if (choice) onPermission(choice.mode);
                        }}
                      >
                        {!permissions.some(
                          (item) => item.mode === permission,
                        ) ? (
                          <option value={permission} disabled>
                            {tr("未知")}
                          </option>
                        ) : null}
                        {permissions.map((choice) => (
                          <option key={choice.mode} value={choice.mode}>
                            {tr(choice.label)}
                          </option>
                        ))}
                      </select>
                    ) : permissionBusy ? (
                      <span className="cba-settings-row-value" role="status">
                        {tr("正在读取本机配置…")}
                      </span>
                    ) : null}
                  </SettingRow>
                </div>
                {!project ? (
                  <p className="cba-settings-footnote">
                    {tr("返回工作台打开一个文件夹后，即可查看和修改默认权限。")}
                  </p>
                ) : null}
                {permissionError ? (
                  <div className="cba-settings-error" role="alert">
                    <p>{permissionError}</p>
                    <button
                      type="button"
                      className="cba-settings-secondary"
                      disabled={permissionBusy}
                      onClick={retryPermission}
                    >
                      {tr("重新读取")}
                    </button>
                  </div>
                ) : null}
              </section>
              {section === "permissions" && (
                <PermissionFacts
                  project={
                    project && { label: project.name, path: project.path }
                  }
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
