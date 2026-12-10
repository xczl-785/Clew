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
  sendKeyLabel,
  sendKeys,
  uiFont,
} from "../desktop-preferences";
import { GlobalRulesSettings } from "./GlobalRulesSettings";
import { Icon } from "./parts";
import { settingsShortcuts } from "./settings-search";
import { ConfigurationSources } from "./SettingsWorkspaces";
import "./settings-pane.css";

const sections = [
  { id: "general", title: "通用", icon: "settings" },
  { id: "display", title: "外观", icon: "sun" },
  { id: "rules", title: "全局指令", icon: "rules" },
  { id: "models", title: "模型与接入", icon: "layers" },
  { id: "mcp", title: "MCP 服务", icon: "plug" },
  { id: "permissions", title: "权限与安全", icon: "lock" },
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
const permissions: {
  mode: SettingsPermissionMode;
  label: string;
  description: string;
}[] = [
  {
    mode: "ask",
    label: "每次需要时询问",
    description: "编辑文件、执行命令或访问工作区外内容前先征求确认，最稳妥。",
  },
  {
    mode: "auto",
    label: "自动审核",
    description: "常规开发操作自动放行，高风险或越界操作仍会询问确认。",
  },
  {
    mode: "full_access",
    label: "完全访问",
    description:
      "跳过常规审批直接执行，适合受信任的本地环境（切换前需二次确认）。",
  },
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
  if (icon !== "archive" && icon !== "plug" && icon !== "rules")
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
      ) : icon === "rules" ? (
        <>
          <path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" />
          <path d="M14 3v5h5M9 13h6M9 17h4" />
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
    <span className="cba-settings-stepper">
      <button
        type="button"
        className="cba-settings-step-btn"
        aria-label={tr("减小字号")}
        disabled={value <= range.min}
        onClick={() => change(Math.max(range.min, value - 1))}
      >
        −
      </button>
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
            if (
              Number.isInteger(next) &&
              next >= range.min &&
              next <= range.max
            )
              change(next);
          }}
          onBlur={() => setDraft(String(value))}
        />
        <span aria-hidden="true">px</span>
      </span>
      <button
        type="button"
        className="cba-settings-step-btn"
        aria-label={tr("增大字号")}
        disabled={value >= range.max}
        onClick={() => change(Math.min(range.max, value + 1))}
      >
        +
      </button>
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
  peerThreads,
  archiveContent,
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
  peerThreads?: {
    enabled: boolean;
    available: boolean;
    saving: boolean;
    problem: string;
    change: (enabled: boolean) => void;
  };
  archiveContent: ReactNode;
}) {
  const notificationUnavailable =
    backgroundNotifications.saving || !backgroundNotifications.available;
  const mac = /mac/i.test(navigator.platform);
  useI18n();
  const shortcuts = settingsShortcuts(mac, preferences.sendKey ?? "enter", tr);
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
                      "选择按 Enter 直接发送，或使用组合键发送消息。",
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
                    title={tr("回复期间发送消息")}
                    input="settings-follow-up"
                    description={tr(
                      "当 Agent 正在执行时，新消息是立即插话引导，还是排队等本轮结束。",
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
                      <option value="steer">{tr("立即插话引导")}</option>
                      <option value="queue">{tr("排队等本轮结束")}</option>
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
                        {tr("应用位于后台时，在任务完成或需要审批时发送通知。")}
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
              {peerThreads && (
                <section
                  className="cba-settings-area"
                  aria-labelledby="settings-peer-threads-title"
                >
                  <div className="cba-settings-group-head">
                    <h3 id="settings-peer-threads-title">{tr("会话协作")}</h3>
                  </div>
                  <div className="cba-settings-card cba-settings-group">
                    <SettingRow
                      title={tr("跨会话编排")}
                      input="settings-peer-threads"
                      description={tr(
                        "允许 Agent 在已登记的工作区创建独立会话、发送协作消息并读取本次委派结果。不会读取旧会话正文或提升权限；关闭后不再唤醒待处理协作。",
                      )}
                    >
                      <input
                        id="settings-peer-threads"
                        data-testid="settings-peer-threads"
                        className="cba-settings-switch"
                        type="checkbox"
                        checked={peerThreads.enabled}
                        disabled={!peerThreads.available || peerThreads.saving}
                        onChange={(e) => peerThreads.change(e.target.checked)}
                      />
                    </SettingRow>
                  </div>
                  {peerThreads.saving && <p role="status">{tr("正在保存…")}</p>}
                  {peerThreads.problem && (
                    <p className="cba-settings-error" role="alert">
                      {peerThreads.problem}
                    </p>
                  )}
                </section>
              )}
              <section
                className="cba-settings-area"
                aria-labelledby="settings-shortcuts-title"
              >
                <details className="cba-settings-advanced">
                  <summary id="settings-shortcuts-title">
                    {tr("快捷键一览")}
                  </summary>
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
                          <tr
                            className="cba-settings-shortcut-row"
                            key={command}
                          >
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
                  </div>
                </details>
              </section>
              <ConfigurationSources />
            </>,
          )}
          {panel("rules", section === "rules" ? <GlobalRulesSettings /> : null)}
          {panel(
            "display",
            <>
              <section
                className="cba-settings-card cba-settings-group"
                aria-label={tr("主题预览")}
              >
                <SettingRow
                  title={tr("主题")}
                  description={tr("选择浅色、深色，或跟随系统外观。")}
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
                  <h3 id="settings-conversation-display">{tr("显示选项")}</h3>
                </div>
                <div className="cba-settings-card cba-settings-group">
                  <SettingRow
                    title={tr("显示上下文用量")}
                    input="settings-context-usage"
                    description={tr("在输入框旁显示当前上下文占用比例。")}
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
          {panel("archives", section === "archives" ? archiveContent : null)}
          {panel(
            "permissions",
            <>
              <section
                className="cba-settings-area"
                aria-labelledby="cba-settings-permission"
                aria-busy={permissionBusy || undefined}
              >
                <div className="cba-settings-group-head">
                  <h3 id="cba-settings-permission">{tr("默认权限模式")}</h3>
                  <p>
                    {tr(
                      "决定新建会话中 Agent 执行读写与命令时的审批级别；已有会话可在输入框下方单独调整。",
                    )}
                  </p>
                </div>
                {!project ? (
                  <div className="cba-settings-card cba-settings-permission-empty">
                    <p>
                      {tr("打开一个项目文件夹后，即可查看并调整默认权限。")}
                    </p>
                    <button
                      type="button"
                      className="cba-settings-secondary"
                      data-testid="settings-open-workspace"
                      disabled={closeDisabled || openingWorkspace}
                      onClick={onOpenWorkspace}
                    >
                      {openingWorkspace ? tr("正在打开…") : tr("打开文件夹…")}
                    </button>
                    {workspaceOpenProblem && (
                      <p className="cba-settings-error" role="alert">
                        {workspaceOpenProblem}
                      </p>
                    )}
                  </div>
                ) : permission ? (
                  <div
                    className="cba-settings-card cba-settings-group cba-settings-permission-list"
                    role="radiogroup"
                    aria-labelledby="cba-settings-permission"
                  >
                    {permissions.map((choice) => {
                      const active = permission === choice.mode;
                      return (
                        <button
                          key={choice.mode}
                          type="button"
                          role="radio"
                          aria-checked={active}
                          className="cba-settings-row cba-settings-permission-option"
                          data-testid={`settings-permission-${choice.mode}`}
                          disabled={permissionBusy}
                          onClick={() => {
                            if (!active) onPermission(choice.mode);
                          }}
                        >
                          <span className="cba-settings-row-copy">
                            <span className="cba-settings-row-title">
                              {tr(choice.label)}
                            </span>
                            <span className="cba-settings-row-description">
                              {tr(choice.description)}
                            </span>
                          </span>
                          <span
                            className="cba-settings-radio-dot"
                            aria-hidden="true"
                          />
                        </button>
                      );
                    })}
                  </div>
                ) : permissionBusy ? (
                  <div className="cba-settings-card">
                    <span className="cba-settings-row-value" role="status">
                      {tr("正在读取权限配置…")}
                    </span>
                  </div>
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
            </>,
          )}
        </div>
      </div>
    </section>
  );
}
