import { VerificationSettings } from "./VerificationSettings";
import { tr, useI18n } from "./i18n";
import { CommandPolicySettings } from "./CommandPolicySettings";
import { settingsText as st } from "./settings-locales";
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
import { MemorySettings } from "./MemorySettings";
import { HooksSettings } from "./HooksSettings";
import { GlobalRulesSettings } from "./GlobalRulesSettings";
import {
  Settings,
  Sun,
  Moon,
  Monitor,
  FileText,
  Layers,
  Plug,
  Lock,
  Archive,
  ArrowLeft,
  ChevronRight,
} from "lucide-react";
import {
  Button,
  Input,
  Switch,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
  cn,
} from "./ui";
import { settingsShortcuts } from "./settings-search";
import { ConfigurationSources } from "./SettingsWorkspaces";
// Common settings row/card layout is owned by the route. Embedded panes keep
// these semantic hooks; their controls use the shared UI primitives.
const settingsLayout = [
  "[&_.cba-settings-area]:grid [&_.cba-settings-area]:min-w-0 [&_.cba-settings-area]:gap-[9px] [&_.cba-settings-section-panel>.cba-settings-area+.cba-settings-area]:mt-2",
  "[&_.cba-settings-card]:grid [&_.cba-settings-card]:min-w-0 [&_.cba-settings-card:not(.cba-global-rules-editor,.cba-settings-group)]:gap-2 [&_.cba-settings-card]:rounded-[11px] [&_.cba-settings-card]:border [&_.cba-settings-card]:border-solid [&_.cba-settings-card]:border-subtle [&_.cba-settings-card:not(.cba-global-rules-editor)]:bg-raised [&_.cba-settings-card:not(.cba-global-rules-editor,.cba-settings-group)]:p-4 [&_.cba-settings-card.cba-settings-group]:gap-0 [&_.cba-settings-card.cba-settings-group]:p-0",
  "[&_.cba-settings-card_h3]:m-0 [&_.cba-settings-card_h3]:text-base [&_.cba-settings-card_h3]:font-[550] [&_.cba-settings-group-head_h3]:m-0 [&_.cba-settings-group-head_h3]:text-base [&_.cba-settings-group-head_h3]:font-[550] [&_.cba-settings-group-head_p]:mt-[3px] [&_.cba-settings-group-head_p]:mb-0 [&_.cba-settings-group-head_p]:text-sm [&_.cba-settings-group-head_p]:text-muted",
  "[&_.cba-settings-card_p]:m-0 [&_.cba-settings-card_p]:text-sm [&_.cba-settings-card_p]:text-muted [&_.cba-settings-footnote]:m-0 [&_.cba-settings-footnote]:text-sm [&_.cba-settings-footnote]:text-muted [&_.cba-settings-area>p]:m-0 [&_.cba-settings-area>p]:text-sm [&_.cba-settings-area>p]:text-muted",
  "[&_.cba-settings-row]:grid [&_.cba-settings-row]:min-h-12 [&_.cba-settings-row]:min-w-0 [&_.cba-settings-row:not(.cba-settings-path-row)]:grid-cols-[minmax(0,1fr)_minmax(0,max-content)] [&_.cba-settings-row]:items-center [&_.cba-settings-row:not(.cba-settings-path-row)]:gap-3.5 [&_.cba-settings-row]:px-4 [&_.cba-settings-row:not(.cba-settings-permission-option)]:py-2 [&_.cba-settings-row+.cba-settings-row]:border-t [&_.cba-settings-row+.cba-settings-row]:border-solid [&_.cba-settings-row+.cba-settings-row]:border-subtle",
  "[&_.cba-settings-row-copy]:min-w-0 [&_.cba-settings-row-copy]:wrap-anywhere [&_.cba-settings-row-title]:block [&_.cba-settings-row-title]:text-base [&_.cba-settings-row-title]:font-[535] [&_.cba-settings-row-title]:text-primary [&_.cba-settings-card_.cba-settings-row-description]:mt-0.5 [&_.cba-settings-card_.cba-settings-row-description]:block [&_.cba-settings-card_.cba-settings-row-description]:text-xs [&_.cba-settings-card_.cba-settings-row-description]:leading-[1.45] [&_.cba-settings-card_.cba-settings-row-description]:text-muted",
  "[&_.cba-settings-row-control]:flex [&_.cba-settings-row-control]:max-w-full [&_.cba-settings-row-control]:min-w-0 [&_.cba-settings-row-control]:justify-end [&_.cba-settings-row-control]:justify-self-end [&_.cba-settings-row-control:has(>.cba-settings-select)]:max-w-[min(230px,100%)] [&_.cba-settings-row-value]:text-sm [&_.cba-settings-row-value]:text-muted",
  "[&_.cba-settings-secondary]:h-auto [&_.cba-settings-secondary]:min-h-[30px] [&_.cba-settings-secondary]:max-w-full [&_.cba-settings-secondary]:justify-self-start [&_.cba-settings-secondary]:rounded-control [&_.cba-settings-secondary]:border-subtle [&_.cba-settings-secondary]:bg-surface [&_.cba-settings-secondary]:px-2.5 [&_.cba-settings-secondary]:py-1 [&_.cba-settings-secondary]:font-normal [&_.cba-settings-secondary]:text-primary [&_.cba-settings-secondary:hover]:bg-active",
  "[&_.cba-settings-select]:h-auto [&_.cba-settings-row-control>.cba-settings-select]:min-h-[30px] [&_.cba-settings-select]:max-w-full [&_.cba-settings-select]:border-subtle [&_.cba-settings-select]:bg-surface [&_.cba-settings-select]:px-[9px] [&_.cba-settings-select]:py-1 [&_.cba-settings-select]:text-primary [&_.cba-settings-select>span]:truncate",
  "[&_.cba-settings-error]:grid [&_.cba-settings-error]:gap-[5px] [&_.cba-settings-error]:text-danger [&_.cba-settings-error>p]:m-0 [&_.cba-settings-error>p]:text-danger [&_p.cba-settings-error]:text-danger [&_.cba-settings-empty]:m-0 [&_.cba-settings-empty]:px-4 [&_.cba-settings-empty]:py-[18px] [&_.cba-settings-empty]:text-center [&_.cba-settings-empty]:text-sm [&_.cba-settings-empty]:leading-normal [&_.cba-settings-empty]:text-muted [&_.cba-settings-empty]:wrap-anywhere",
  "[&_.cba-settings-heading-with-action]:flex [&_.cba-settings-heading-with-action]:flex-wrap [&_.cba-settings-heading-with-action]:items-center [&_.cba-settings-heading-with-action]:justify-between [&_.cba-settings-heading-with-action]:gap-x-4 [&_.cba-settings-heading-with-action]:gap-y-2",
  "[@media(max-width:470px)]:[&_.cba-settings-row:has(.cba-settings-select,.cba-settings-themes)]:grid-cols-1 [@media(max-width:470px)]:[&_.cba-settings-row:has(.cba-settings-select,.cba-settings-themes)]:gap-1.5 [@media(max-width:470px)]:[&_.cba-settings-row-control:has(.cba-settings-select,.cba-settings-themes)]:justify-self-start",
  "ui-scaled:[&_.cba-settings-card_:is(p,label)]:text-[length:var(--desktop-ui-font)] ui-scaled:[&_.cba-settings-card_:is(p,label)]:leading-[1.55] ui-scaled:[&_:is(.cba-settings-facts>div,.cba-settings-shortcut-row,.cba-settings-filter_input,.cba-settings-footnote)]:text-[length:var(--desktop-ui-font)] ui-scaled:[&_:is(.cba-settings-facts>div,.cba-settings-shortcut-row,.cba-settings-filter_input,.cba-settings-footnote)]:leading-[1.55]",
].join(" ");
const themeGlyph = { sun: Sun, moon: Moon, screen: Monitor };
const navGlyph = {
  settings: Settings,
  sun: Sun,
  rules: FileText,
  layers: Layers,
  plug: Plug,
  lock: Lock,
  archive: Archive,
};

const sections = [
  { id: "general", title: "通用", icon: "settings" },
  { id: "display", title: "外观", icon: "sun" },
  { id: "rules", title: "全局指令", icon: "rules" },
  { id: "memory", title: "工作区记忆", icon: "rules" },
  { id: "verification", title: "交付验证", icon: "rules" },
  { id: "hooks", title: "Hooks", icon: "rules" },
  { id: "models", title: "模型与接入", icon: "layers" },
  { id: "mcp", title: "扩展与插件", icon: "plug" },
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
    description:
      "工作区内常规读写直接执行，普通命令在沙箱内免审运行；需要审批时由你确认。",
  },
  {
    mode: "auto",
    label: "自动审核",
    description:
      "与询问模式使用相同的资源范围；需要审批时由模型审核，显式 prompt 规则仍需人工确认。",
  },
  {
    mode: "full_access",
    label: "完全访问",
    description:
      "关闭命令沙箱并允许联网；显式 forbidden、prompt 规则仍拒绝命令，受控文件工具范围不变（启用前需确认）。",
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
  const Glyph = navGlyph[icon];
  return <Glyph size={16} aria-hidden="true" />;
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
    <span className="cba-settings-stepper inline-flex items-center gap-1">
      <Button
        type="button"
        variant="secondary"
        className="cba-settings-step-btn size-7 rounded-md border-subtle bg-surface p-0 text-[15px] leading-none hover:bg-active disabled:opacity-40"
        aria-label={tr("减小字号")}
        disabled={value <= range.min}
        onClick={() => change(Math.max(range.min, value - 1))}
      >
        −
      </Button>
      <span className="cba-settings-number inline-flex items-center gap-[7px] text-xs text-muted">
        <Input
          className="h-7 w-16 rounded-md border-subtle bg-surface px-[5px] py-[3px] text-center text-xs tabular-nums [&::-webkit-inner-spin-button]:opacity-0 hover:[&::-webkit-inner-spin-button]:opacity-100 focus:[&::-webkit-inner-spin-button]:opacity-100"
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
      <Button
        type="button"
        variant="secondary"
        className="cba-settings-step-btn size-7 rounded-md border-subtle bg-surface p-0 text-[15px] leading-none hover:bg-active disabled:opacity-40"
        aria-label={tr("增大字号")}
        disabled={value >= range.max}
        onClick={() => change(Math.min(range.max, value + 1))}
      >
        +
      </Button>
    </span>
  );
}

// Static sample: show both typography and the live palette without reading a project.
function AppearancePreview() {
  return (
    <div className="cba-settings-font-preview @container/cba-settings-preview grid min-w-0 overflow-hidden rounded-b-[10px] border-0 border-t border-solid border-subtle bg-surface text-[length:var(--desktop-ui-font,14px)]">
      <span className="cba-settings-preview-caption px-4 py-1 text-muted wrap-anywhere">
        {tr("对话正文与代码预览")}
      </span>
      <code
        className="cba-settings-preview-diff grid min-w-0 grid-cols-2 border-0 border-t border-solid border-subtle bg-canvas text-[length:var(--desktop-code-font,12px)] leading-[1.4] text-primary @max-[420px]/cba-settings-preview:grid-cols-1"
        data-testid="settings-diff-preview"
        dir="ltr"
      >
        {(["before", "after"] as const).map((side) => {
          const before = side === "before";
          const change = before ? "removed" : "added";
          return (
            <span
              className="cba-settings-preview-side grid min-w-0 [&+.cba-settings-preview-side]:border-s [&+.cba-settings-preview-side]:border-solid [&+.cba-settings-preview-side]:border-subtle @max-[420px]/cba-settings-preview:[&+.cba-settings-preview-side]:border-s-0 @max-[420px]/cba-settings-preview:[&+.cba-settings-preview-side]:border-t"
              data-diff-side={side}
              key={side}
              role="group"
              aria-label={before ? tr("修改前") : tr("修改后")}
            >
              <span className="cba-settings-preview-line grid min-w-0 grid-cols-[3ch_minmax(0,1fr)] items-baseline gap-[0.75ch] border-0 border-s-2 border-solid border-transparent px-2.5 [&>:last-child]:whitespace-pre-wrap [&>:last-child]:wrap-anywhere data-[diff-change=removed]:border-danger data-[diff-change=removed]:bg-diff-del data-[diff-change=added]:border-positive data-[diff-change=added]:bg-diff-add data-[diff-change=removed]:[&_.cba-settings-preview-gutter]:text-danger data-[diff-change=added]:[&_.cba-settings-preview-gutter]:text-positive">
                <span
                  className="cba-settings-preview-gutter whitespace-nowrap text-end text-muted"
                  aria-hidden="true"
                >
                  1
                </span>
                <span>
                  <span className="cba-settings-preview-keyword text-accent">
                    const
                  </span>
                  {" policy = {"}
                </span>
              </span>
              <span
                className="cba-settings-preview-line grid min-w-0 grid-cols-[3ch_minmax(0,1fr)] items-baseline gap-[0.75ch] border-0 border-s-2 border-solid border-transparent px-2.5 [&>:last-child]:whitespace-pre-wrap [&>:last-child]:wrap-anywhere data-[diff-change=removed]:border-danger data-[diff-change=removed]:bg-diff-del data-[diff-change=added]:border-positive data-[diff-change=added]:bg-diff-add data-[diff-change=removed]:[&_.cba-settings-preview-gutter]:text-danger data-[diff-change=added]:[&_.cba-settings-preview-gutter]:text-positive"
                data-diff-change={change}
              >
                <span
                  className="cba-settings-preview-gutter whitespace-nowrap text-end text-muted"
                  aria-hidden="true"
                >
                  {before ? "2 −" : "2 +"}
                </span>
                <span>
                  {"  retries: "}
                  <span className="cba-settings-preview-number text-warn">
                    {before ? "1" : "3"}
                  </span>
                  {","}
                </span>
              </span>
              <span
                className="cba-settings-preview-line grid min-w-0 grid-cols-[3ch_minmax(0,1fr)] items-baseline gap-[0.75ch] border-0 border-s-2 border-solid border-transparent px-2.5 [&>:last-child]:whitespace-pre-wrap [&>:last-child]:wrap-anywhere data-[diff-change=removed]:border-danger data-[diff-change=removed]:bg-diff-del data-[diff-change=added]:border-positive data-[diff-change=added]:bg-diff-add data-[diff-change=removed]:[&_.cba-settings-preview-gutter]:text-danger data-[diff-change=added]:[&_.cba-settings-preview-gutter]:text-positive"
                data-diff-change={change}
              >
                <span
                  className="cba-settings-preview-gutter whitespace-nowrap text-end text-muted"
                  aria-hidden="true"
                >
                  {before ? "3 −" : "3 +"}
                </span>
                <span>
                  {"  delayMs: "}
                  <span className="cba-settings-preview-number text-warn">
                    {before ? "500" : "750"}
                  </span>
                  {","}
                </span>
              </span>
              <span className="cba-settings-preview-line grid min-w-0 grid-cols-[3ch_minmax(0,1fr)] items-baseline gap-[0.75ch] border-0 border-s-2 border-solid border-transparent px-2.5 [&>:last-child]:whitespace-pre-wrap [&>:last-child]:wrap-anywhere data-[diff-change=removed]:border-danger data-[diff-change=removed]:bg-diff-del data-[diff-change=added]:border-positive data-[diff-change=added]:bg-diff-add data-[diff-change=removed]:[&_.cba-settings-preview-gutter]:text-danger data-[diff-change=added]:[&_.cba-settings-preview-gutter]:text-positive">
                <span
                  className="cba-settings-preview-gutter whitespace-nowrap text-end text-muted"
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
        className={cn(
          "cba-settings-section-panel group/panel grid min-w-0 gap-4 focus-visible:outline-none [&[hidden]]:hidden",
          id === "rules" && "h-full grid-rows-[auto_1fr]",
        )}
        role="tabpanel"
        id={"cba-settings-panel-" + id}
        aria-labelledby={"cba-settings-tab-" + id}
        hidden={!selected}
        inert={!selected}
        tabIndex={selected ? 0 : -1}
      >
        {!customHeader && (
          <header className="cba-settings-section-head mb-2 [@media(max-width:680px)]:mb-[3px]">
            <h2
              className={cn(
                "m-0 text-[21px] leading-[1.35] focus:outline-none group-focus-visible/panel:inline-block group-focus-visible/panel:rounded group-focus-visible/panel:outline-2 group-focus-visible/panel:outline-focus group-focus-visible/panel:outline-offset-4 [@media(max-width:680px)]:text-xl",
                id === "models" ? "font-[650]" : "font-[565]",
              )}
              tabIndex={-1}
            >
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
      className={cn(
        "cba-settings-page absolute inset-0 isolate grid min-h-0 grid-cols-[clamp(210px,24.5vw,320px)_minmax(0,1fr)] bg-raised text-primary [@media(max-width:680px)]:grid-cols-1 [@media(max-width:680px)]:grid-rows-[auto_minmax(0,1fr)] win-inset:top-[max(48px,var(--cba-caption-bottom))] [:root[data-cba-window-chrome=inline]:not(:has(dialog[open],[data-ui=dialog-content][data-state=open]))_&]:before:absolute [:root[data-cba-window-chrome=inline]:not(:has(dialog[open],[data-ui=dialog-content][data-state=open]))_&]:before:inset-[0_calc(var(--cba-caption-right)+4px)_auto_0] [:root[data-cba-window-chrome=inline]:not(:has(dialog[open],[data-ui=dialog-content][data-state=open]))_&]:before:h-3 [:root[data-cba-window-chrome=inline]:not(:has(dialog[open],[data-ui=dialog-content][data-state=open]))_&]:before:content-[''] [:root[data-cba-window-chrome=inline]:not(:has(dialog[open],[data-ui=dialog-content][data-state=open]))_&]:before:[app-region:drag]",
        settingsLayout,
      )}
      data-testid="settings-page"
      aria-labelledby="cba-settings-title"
    >
      <aside
        className="cba-settings-navigation flex min-h-0 min-w-0 flex-col overflow-auto border-0 border-r border-solid border-subtle bg-rail px-2.5 pt-7 pb-4 [scrollbar-width:thin] [@media(max-width:680px)]:border-r-0 [@media(max-width:680px)]:border-b [@media(max-width:680px)]:px-3 [@media(max-width:680px)]:pt-2 [@media(max-width:680px)]:pb-0"
        aria-label={tr("设置导航")}
      >
        <Button
          type="button"
          variant="ghost"
          className="cba-settings-return mb-2 h-auto min-h-[30px] justify-start gap-2 self-start rounded-md px-[9px] py-1 text-sm font-normal text-muted hover:text-primary [@media(max-width:680px)]:mb-1"
          data-testid="settings-back"
          disabled={closeDisabled}
          onClick={close}
        >
          <ArrowLeft size={16} aria-hidden="true" />
          {tr("返回 Clew Desktop")}
        </Button>
        {browserActivity}
        <h1
          id="cba-settings-title"
          className="cba-settings-sr sr-only"
          ref={heading}
          tabIndex={-1}
        >
          {tr("设置")}
        </h1>
        <div
          className="cba-settings-tablist grid gap-px [@media(max-width:680px)]:-mx-0.5 [@media(max-width:680px)]:-mt-0.5 [@media(max-width:680px)]:flex [@media(max-width:680px)]:gap-0.5 [@media(max-width:680px)]:overflow-auto [@media(max-width:680px)]:px-0.5 [@media(max-width:680px)]:pt-[3px] [@media(max-width:680px)]:pb-1.5 [scrollbar-width:thin]"
          role="tablist"
          aria-label={tr("设置分类")}
          aria-orientation={compact ? "horizontal" : "vertical"}
          onKeyDown={navigateTabs}
        >
          {sections.map((item) => (
            <Button
              key={item.id}
              variant="ghost"
              className="h-auto min-h-[30px] min-w-0 justify-start gap-[9px] rounded-md border-0 px-[9px] py-1 text-left text-sm font-normal text-muted hover:text-primary aria-selected:bg-active aria-selected:font-medium aria-selected:text-primary aria-disabled:cursor-default aria-disabled:opacity-55 [&>svg]:shrink-0 [@media(max-width:680px)]:shrink-0 [@media(max-width:680px)]:gap-1.5 [@media(max-width:680px)]:px-1.5 [@media(max-width:680px)]:[&>svg]:size-3.5"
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
              <span>{item.id === "mcp" ? st(item.title) : tr(item.title)}</span>
            </Button>
          ))}
        </div>
      </aside>
      <div
        className="cba-settings-main min-h-0 min-w-0 overflow-auto [scrollbar-width:thin]"
        ref={main}
        data-testid="settings-scroll"
      >
        <div className="cba-settings-content mx-auto w-[min(100%,768px)] px-5 pt-14 pb-12 win-inline:pt-[max(56px,var(--cba-caption-bottom))] [@media(max-width:680px)]:px-4 [@media(max-width:680px)]:pt-[22px] [@media(max-width:680px)]:pb-8 [@media(max-width:680px)]:win-inline:pt-[22px] has-[>[id=cba-settings-panel-rules]:not([hidden])]:h-full">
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
                    <Select
                      value={preferences.sendKey ?? "enter"}
                      onValueChange={(value) => {
                        const choice = sendKeys.find((key) => key === value);
                        if (choice) onPreferences({ sendKey: choice });
                      }}
                    >
                      <SelectTrigger
                        className="cba-settings-select"
                        title={tr(
                          sendKeyLabel(preferences.sendKey ?? "enter", mac),
                        )}
                        id="settings-send-key"
                        data-testid="settings-send-key"
                        data-value={preferences.sendKey ?? "enter"}
                      >
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        {sendKeys.map((choice) => (
                          <SelectItem
                            key={choice}
                            value={choice}
                            data-value={choice}
                          >
                            {tr(sendKeyLabel(choice, mac))}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </SettingRow>
                  <SettingRow
                    title={tr("回复期间发送消息")}
                    input="settings-follow-up"
                    description={tr(
                      "当 Agent 正在执行时，新消息是立即插话引导，还是排队等本轮结束。",
                    )}
                  >
                    <Select
                      value={preferences.followUp ?? "steer"}
                      onValueChange={(value) => {
                        if (value === "queue" || value === "steer")
                          onPreferences({ followUp: value });
                      }}
                    >
                      <SelectTrigger
                        className="cba-settings-select"
                        id="settings-follow-up"
                        data-testid="settings-follow-up"
                        data-value={preferences.followUp ?? "steer"}
                      >
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="steer" data-value="steer">
                          {tr("立即插话引导")}
                        </SelectItem>
                        <SelectItem value="queue" data-value="queue">
                          {tr("排队等本轮结束")}
                        </SelectItem>
                      </SelectContent>
                    </Select>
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
                    <Switch
                      id="settings-background-notifications"
                      className="cba-settings-switch"
                      data-testid="settings-background-notifications"
                      aria-describedby="settings-notification-description"
                      checked={backgroundNotifications.enabled}
                      aria-busy={backgroundNotifications.saving || undefined}
                      aria-disabled={notificationUnavailable || undefined}
                      onCheckedChange={(checked) => {
                        if (!notificationUnavailable)
                          backgroundNotifications.change(checked);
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
              <section
                className="cba-settings-area"
                aria-labelledby="settings-shortcuts-title"
              >
                <Disclosure className="cba-settings-advanced grid gap-[9px]">
                  <DisclosureTrigger id="settings-shortcuts-title" asChild>
                    <Button
                      variant="ghost"
                      className="group w-fit justify-start gap-1.5 px-0 text-sm font-medium text-muted hover:text-primary"
                    >
                      <ChevronRight
                        size={15}
                        aria-hidden="true"
                        className="group-data-[state=open]:rotate-90"
                      />
                      {tr("快捷键一览")}
                    </Button>
                  </DisclosureTrigger>
                  <DisclosureContent className="p-0">
                    <div className="cba-settings-shortcut-results min-w-0 rounded-[11px] border border-solid border-subtle">
                      <table className="cba-settings-shortcuts w-full table-fixed border-separate border-spacing-0 text-left text-sm [&_:is(th,td)]:px-4 [&_:is(th,td)]:py-2 [&_:is(th,td)]:align-middle [&_thead_th]:bg-surface [&_thead_th]:font-medium [&_thead_th]:text-muted [&_thead_th:first-child]:w-1/2 [&_thead_th:first-child]:rounded-ss-[10px] [&_thead_th:last-child]:rounded-se-[10px]">
                        <thead>
                          <tr>
                            <th scope="col">{tr("命令")}</th>
                            <th scope="col">{tr("快捷键")}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {shortcuts.map(
                            ({ command, explanation, bindings }) => (
                              <tr
                                className="cba-settings-shortcut-row [&_:is(th,td)]:border-0 [&_:is(th,td)]:border-t [&_:is(th,td)]:border-solid [&_:is(th,td)]:border-subtle [&_th]:font-medium [&_th]:wrap-anywhere [&_th_small]:block [&_th_small]:text-xs [&_th_small]:text-muted"
                                key={command}
                              >
                                <th scope="row">
                                  {command}
                                  <small>{explanation}</small>
                                </th>
                                <td>
                                  <div className="cba-settings-keybindings flex flex-col flex-wrap items-start gap-[5px]">
                                    {bindings.map((keys) => (
                                      <kbd
                                        className="m-0 min-w-[23px] rounded-full bg-active px-[7px] py-px text-center text-xs whitespace-nowrap text-primary"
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
                            ),
                          )}
                        </tbody>
                      </table>
                    </div>
                  </DisclosureContent>
                </Disclosure>
              </section>
              <ConfigurationSources />
            </>,
          )}
          {panel("verification", section === "verification" ? <VerificationSettings projectId={project?.id} /> : null)}
          {panel(
            "hooks",
            section === "hooks" ? (
              <HooksSettings key={project?.id} projectId={project?.id} />
            ) : null,
          )}
          {panel("rules", section === "rules" ? <GlobalRulesSettings /> : null)}
          {panel(
            "memory",
            section === "memory" ? (
              <MemorySettings key={project?.id} project={project} />
            ) : null,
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
                  description={tr("选择浅色、深色，或跟随系统外观。")}
                >
                  <div
                    className="cba-settings-themes flex flex-wrap justify-end gap-0.5"
                    role="group"
                    aria-label={tr("主题")}
                  >
                    {themes.map((choice) => (
                      <Button
                        type="button"
                        variant="ghost"
                        className="h-auto min-h-7 gap-1 rounded-md px-[7px] py-[3px] text-xs font-normal text-muted aria-pressed:bg-active aria-pressed:font-medium aria-pressed:text-primary"
                        key={choice.id}
                        aria-pressed={theme === choice.id}
                        onClick={() => onTheme(choice.id)}
                      >
                        {(() => {
                          const Glyph = themeGlyph[choice.icon];
                          return <Glyph size={14} aria-hidden="true" />;
                        })()}
                        {tr(choice.label)}
                      </Button>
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
                  <Button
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
                  </Button>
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
                    <Switch
                      id="settings-context-usage"
                      className="cba-settings-switch"
                      data-testid="settings-context-usage"
                      checked={preferences.showContext !== false}
                      onCheckedChange={(showContext) =>
                        onPreferences({ showContext })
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
                  <div className="cba-settings-card cba-settings-permission-empty justify-items-start gap-2.5">
                    <p>
                      {tr("打开一个项目文件夹后，即可查看并调整默认权限。")}
                    </p>
                    <Button
                      type="button"
                      className="cba-settings-secondary"
                      data-testid="settings-open-workspace"
                      disabled={closeDisabled || openingWorkspace}
                      onClick={onOpenWorkspace}
                    >
                      {openingWorkspace ? tr("正在打开…") : tr("打开文件夹…")}
                    </Button>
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
                        <Button
                          key={choice.mode}
                          type="button"
                          role="radio"
                          aria-checked={active}
                          variant="ghost"
                          className="cba-settings-row cba-settings-permission-option h-auto w-full justify-start rounded-none border-0 bg-transparent px-4 py-3 text-left whitespace-normal hover:bg-hover aria-checked:bg-surface"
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
                            className="cba-settings-radio-dot inline-grid size-4 shrink-0 box-border place-items-center rounded-full border-[1.5px] border-solid border-muted [button[aria-checked=true]_&]:border-[5px] [button[aria-checked=true]_&]:border-primary"
                            aria-hidden="true"
                          />
                        </Button>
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
                <CommandPolicySettings />
                {permissionError ? (
                  <div className="cba-settings-error" role="alert">
                    <p>{permissionError}</p>
                    <Button
                      type="button"
                      className="cba-settings-secondary"
                      disabled={permissionBusy}
                      onClick={retryPermission}
                    >
                      {tr("重新读取")}
                    </Button>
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
