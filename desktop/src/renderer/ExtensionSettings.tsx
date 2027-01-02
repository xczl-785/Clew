import {
  type FormEvent,
  type KeyboardEvent,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type {
  PluginAction,
  ExternalInstallPreview,
  ExternalSourceKind,
  PluginImportPreview,
  PluginGhStatus,
  PluginOptionValue,
  PluginSettings,
  PluginCatalogSnapshot,
  PluginCatalogKind,
} from "../shared";
import { languageState, useI18n } from "./i18n";
import { settingsText as st } from "./settings-locales";
import {
  ArrowLeft,
  BookOpen,
  Grid2X2,
  Plug,
  Plus,
  RefreshCw,
  Search,
  NotebookText,
  GitBranch,
} from "lucide-react";
import {
  Button,
  IconButton,
  Input,
  Switch,
  Checkbox,
  Disclosure,
  DisclosureTrigger,
  DisclosureContent,
  cn,
} from "./ui";
import type { GithubLoginProgress, GoogleClientInput } from "../shared";
import {
  isPluginInstalled,
  localAuthUnavailable,
  pluginCheckBlocked,
  compareGithubUpdate,
  githubSourcePinned,
  pluginNetworkFailure,
  pluginGroups,
  pluginOverview,
} from "./plugin-ux-surface";
import { GoogleWorkspaceSetup } from "./GoogleWorkspaceSetup";
import { PluginStatusBadge as Badge } from "./PluginStatusBadge";
import { PluginActionMenu } from "./PluginActionMenu";
import { McpSettingsPane, stdioProjectRequired } from "./McpSettingsPane";
import { ProtectedKeyField } from "./ProtectedKeyField";
import { Skills } from "./SkillsPanel";
import { builtinPluginSkillDescription } from "./builtin-plugin-skill-copy";
import { InstallExternal, TransferPlugins } from "./ExternalPluginSettings";
import { PluginMarketplace } from "./PluginMarketplace";
import { ExternalDetails } from "./ExternalPluginDetails";

const tabs = [
  { id: "plugins", title: "插件" },
  { id: "skills", title: "技能" },
  { id: "mcp", title: "MCP 服务" },
] as const;
export type ExtensionTab = (typeof tabs)[number]["id"];
type Plugin = PluginSettings["items"][number];
type DetailAction = PluginAction | "probe_gh";
type AuthorizationPhase = "requesting" | GithubLoginProgress["phase"];
const githubLoginCopy = {
  requesting: {
    title: "正在向 GitHub 申请设备码…",
    detail: "取得设备码后，Clew 会弹窗提示。",
  },
  confirming: {
    title: "请在弹窗中确认打开 GitHub",
    detail: "记下弹窗中的设备码，前往 GitHub 完成授权。",
  },
  browser: {
    title: "正在等待浏览器授权…",
    detail: "请在浏览器中输入设备码并确认授权。",
  },
} as const;

const authLabels = {
  optionalKey: "API Key 可选",
  githubDevice: "登录 GitHub",
  oauth: "OAuth 授权",
  googleWorkspace: "Google OAuth",
  none: "外部插件",
} as const;
const ghLabels = {
  notChecked: "尚未检查",
  notInstalled: "未找到 gh CLI",
  notAuthenticated: "gh 尚未登录",
  authenticated: "gh 已登录",
  unavailable: "无法读取 gh 状态",
} as const;

const catalogText = (copy: string, zh?: string) =>
  languageState().locale === "en" || !zh ? copy : st(zh);
const pluginCopy = (plugin: Plugin) =>
  plugin.external
    ? languageState().locale === "en"
      ? plugin.description
      : (plugin.descriptionZh ?? plugin.description)
    : catalogText(plugin.description, plugin.descriptionZh);

const catalogSummaries: Record<string, string> = {
  context7: "免配置查阅最新官方文档和代码示例",
  github: "查看仓库、Issue 和 PR",
  notion: "搜索和读取 Notion 工作区",
  "google-workspace": "搜索和读取 Drive 文件与 Gmail 邮件",
};
const catalogSummary = (plugin: Plugin) =>
  Object.hasOwn(catalogSummaries, plugin.id)
    ? st(catalogSummaries[plugin.id]!)
    : pluginCopy(plugin);

const builtinCapabilities: Record<string, [tools: string, skill: string]> = {
  context7: ["文档查询", "文档查阅指南"],
  github: ["GitHub 远程工具", "GitHub 工作流技能"],
  notion: ["Notion 工作区工具", "Notion 使用指南"],
  "google-workspace": ["Google Workspace 工具", "Google Workspace 使用指南"],
};

function PluginIcon({ name }: { name: string }) {
  const Glyph =
    name === "github"
      ? GitBranch
      : name === "notion"
        ? NotebookText
        : name === "google-workspace"
          ? Grid2X2
          : ["documentation", "book", "context7"].includes(name)
            ? BookOpen
            : Plug;
  return (
    <span
      className="clew-plugin-icon inline-grid size-[34px] shrink-0 place-items-center rounded-[9px] bg-surface text-primary"
      aria-hidden="true"
    >
      <Glyph size={18} strokeWidth={1.6} />
    </span>
  );
}

const mcpStates = {
  unavailable: "不可用",
  not_checked: "尚未测试",
  connected: "已连接",
  ready: "已就绪",
  error: "连接失败",
  disabled: "已停用",
  needs_setup: "待配置",
  auth_expired: "授权已失效",
} as const;
const skillStates = {
  unavailable: "不可用",
  mounted: "已加载",
  disabled: "已停用",
  not_installed: "未安装",
  error: "加载失败",
} as const;

function PluginBadge({ value }: { value: Plugin }) {
  const { text, tone } = pluginOverview(value);
  return (
    <Badge
      text={text}
      positive={tone === "positive"}
      warning={tone === "warning"}
    />
  );
}

type SetupAction = DetailAction | "check" | "authorize";
type InlineResult = {
  pluginId: string;
  action: SetupAction;
  optionId?: string;
  phase: "working" | "success" | "failure";
  text: string;
};

function ActionResult({
  result,
  actions,
  optionId,
}: {
  result?: InlineResult;
  actions: readonly SetupAction[];
  optionId?: string;
}) {
  if (
    !result ||
    !actions.includes(result.action) ||
    result.optionId !== optionId
  )
    return null;
  if (
    !result.text ||
    (result.phase === "working" &&
      (result.action === "check" || result.action === "probe_gh"))
  )
    return null;
  return (
    <p
      className={cn(
        "clew-plugin-inline-result mt-1 mb-0 text-muted [&_p]:mt-0 [&_p]:mb-1",
        result.phase === "failure" && "warning text-warn",
      )}
      role={result.phase === "failure" ? "alert" : "status"}
    >
      {result.text}
    </p>
  );
}

const lifecycleActions = [
  "install",
  "enable",
  "disable",
  "uninstall",
  "retry_cleanup",
] as const;
const credentialActions = ["credential_save", "credential_clear"] as const;
const authorizeActions = [
  "authorize",
  "oauth_disconnect",
  "credential_clear",
] as const;

function checkMessage(plugin?: Plugin) {
  if (plugin?.google) {
    if (plugin.diagnostic === "plugin_mcp_owner_conflict")
      return st("同名的手动 MCP 服务仍在使用。没有修改该服务。");
    return ""; // The checklist projects the classified results in their own rows.
  }
  if (plugin?.mcpStatus === "connected")
    return st(pluginNetworkFailure(plugin.diagnostic) ?? "连接测试通过。");
  if (
    plugin?.diagnostic === "plugin_credential_required" ||
    plugin?.status === "needs_setup"
  )
    return st("请先登录服务，再测试连接。");
  if (plugin?.status === "auth_expired") return st("授权已失效，请重新授权。");
  if (plugin?.diagnostic === "plugin_mcp_owner_conflict")
    return st("同名的手动 MCP 服务仍在使用。没有修改该服务。");
  const connectionFailure = pluginNetworkFailure(plugin?.diagnostic);
  return st(
    connectionFailure ?? "连接测试未通过。可重试或检查网络与 API Key。",
  );
}

function messageFor(error: unknown, checking: boolean) {
  const code = error instanceof Error ? error.message : "";
  const connectionFailure = pluginNetworkFailure(code);
  if (connectionFailure) return st(connectionFailure);
  if (/\bmcp_project_required\b/.test(code)) return st(stdioProjectRequired);
  if (code.includes("version_conflict"))
    return st("共享配置已更改，已重新读取。请核对后再操作。");
  if (
    /credential_.*(?:unavailable|unsupported)|protected_credential/.test(code)
  )
    return st("暂时无法从系统读取或保存凭证。");
  if (/plugin_.*collision|mcp_server_exists/.test(code))
    return st("同名的手动 MCP 服务仍在使用。没有修改该服务。");
  return checking ? st("未能完成检查，请重试。") : st("未能保存更改，请重试。");
}

function PluginDetails({
  plugin,
  version,
  pending,
  checking,
  action,
  check,
  authorize,
  cancelAuthorization,
  disconnectAuthorization,
  authorizationPhase,
  outcome,
  initialUninstall,
  back,
}: {
  plugin: Plugin & { mcp: NonNullable<Plugin["mcp"]> };
  version: string;
  pending: boolean;
  checking: boolean;
  action: (
    kind: DetailAction,
    options?: Record<string, PluginOptionValue>,
  ) => Promise<boolean>;
  check: () => Promise<boolean>;
  authorize: (client?: GoogleClientInput) => void;
  cancelAuthorization: () => void;
  disconnectAuthorization: () => void;
  authorizationPhase?: AuthorizationPhase;
  outcome?: InlineResult;
  initialUninstall: boolean;
  back: () => void;
}) {
  const api = window.clew;
  const github = plugin.id === "github";
  const githubLogin = github && !!plugin.githubDeviceLogin;
  const githubConnected = github && !!plugin.githubDeviceConnected;
  const credentialName = "API Key";
  const oauth = plugin.authKind === "oauth";
  const guided = plugin.google;
  const guidedEnabled = (service: "drive" | "gmail") =>
    plugin.options.some(
      (option) =>
        option.kind === "toggle" && option.id === service && option.value,
    );
  const enabledGuidedServices =
    Number(guidedEnabled("drive")) + Number(guidedEnabled("gmail"));

  const connected =
    (github
      ? githubConnected
      : plugin.authorization === "authorized" ||
        (plugin.authorization === undefined && plugin.hasCredential)) &&
    plugin.status !== "auth_expired";
  const expired =
    plugin.authorization === "expired" || plugin.status === "auth_expired";
  const oauthUnavailable = localAuthUnavailable(plugin);
  const checkBlocked = pluginCheckBlocked(plugin);
  const checkOutcome = outcome?.action === "check" ? outcome : undefined;

  const canStartOAuth =
    plugin.authorization === "signedOut" || plugin.authorization === "expired";
  const authorizing = authorizationPhase !== undefined;
  const githubProgress =
    github && authorizationPhase
      ? githubLoginCopy[authorizationPhase]
      : undefined;
  const authTitle = authorizing
    ? (githubProgress?.title ?? "正在等待浏览器授权…")
    : oauthUnavailable
      ? plugin.diagnostic === "plugin_oauth_platform_unsupported"
        ? "当前平台不支持 OAuth 登录"
        : "本机授权不可用"
      : expired
        ? "授权已失效"
        : connected
          ? "已授权"
          : "尚未授权";

  const ghStatus = plugin.localCli
    ? (plugin.ghStatus ?? "notChecked")
    : undefined;
  const [editingKey, setEditingKey] = useState(false);
  const [hasDraft, setHasDraft] = useState(false);
  const [confirmUninstall, setConfirmUninstall] = useState(initialUninstall);
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => heading.current?.focus({ preventScroll: true }), []);
  const protectedAPI = useMemo(
    () => ({
      protectedKeyMount: (
        _project: string | undefined,
        expected: string,
        _target: unknown,
        field: string,
        bounds: Parameters<typeof api.pluginProtectedKeyMount>[4],
      ) =>
        api.pluginProtectedKeyMount(
          undefined,
          expected,
          plugin.id,
          field,
          bounds,
        ),
      protectedKeyPosition: api.protectedKeyPosition,
      protectedKeyClear: api.protectedKeyClear,
      protectedKeyUnmount: api.protectedKeyUnmount,
      protectedKeyStatus: api.protectedKeyStatus,
      protectedKeyFocus: api.protectedKeyFocus,
      protectedKeyTheme: api.protectedKeyTheme,
      onProtectedKeyTab: api.onProtectedKeyTab,
    }),
    [api, plugin.id],
  );

  async function saveKey(event: FormEvent) {
    event.preventDefault();
    if (!hasDraft || pending) return;
    if (await action("credential_save")) setEditingKey(false);
  }

  const optionsSection = plugin.options.length > 0 && (
    <section className="cba-settings-area" data-testid="plugin-option-section">
      <h3>
        {st(guided ? "服务与权限" : github ? "远程工具权限" : "插件选项")}
      </h3>
      <div className="cba-settings-card cba-settings-group">
        {plugin.options.map((option) => {
          const service =
            option.id === "drive_write"
              ? "drive"
              : option.id === "gmail_write"
                ? "gmail"
                : undefined;
          const writeState =
            guided && service && plugin.enabled
              ? guided.writeState[service]
              : undefined;
          const serviceOff = !!guided && !!service && !guidedEnabled(service);
          const lastService =
            !!guided &&
            (option.id === "drive" || option.id === "gmail") &&
            option.value === true &&
            enabledGuidedServices < 2;
          return option.kind === "toggle" ? (
            <div
              className="cba-settings-row"
              key={option.id}
              data-testid={guided ? "guided-option-" + option.id : undefined}
            >
              <div className="cba-settings-row-copy">
                <div className="cba-settings-row-title">
                  {catalogText(option.label, option.labelZh)}
                </div>
                {github && option.id === "readonly" ? (
                  <p className="cba-settings-row-description">
                    {st(
                      "关闭只读后，Agent 可在所选类别内创建或编辑 Issue 和 PR，仍需 GitHub 授予相应写入权限。",
                    )}
                  </p>
                ) : (
                  option.description && (
                    <p className="cba-settings-row-description">
                      {catalogText(option.description, option.descriptionZh)}
                    </p>
                  )
                )}

                <ActionResult
                  result={outcome}
                  actions={["set_options"]}
                  optionId={option.id}
                />
              </div>
              <div className="cba-settings-row-control">
                {writeState && option.value && !serviceOff && (
                  <Badge
                    text={writeState === "ready" ? "写入已就绪" : "写入待授权"}
                    positive={writeState === "ready"}
                    warning={writeState !== "ready"}
                  />
                )}
                <Switch
                  className="cba-settings-switch"
                  aria-label={
                    github && option.id === "readonly"
                      ? st("只读模式")
                      : catalogText(option.label, option.labelZh)
                  }
                  data-testid={
                    github && option.id === "readonly"
                      ? "github-readonly"
                      : undefined
                  }
                  checked={option.value}
                  disabled={
                    pending || !plugin.installed || lastService || serviceOff
                  }
                  title={
                    lastService
                      ? st("至少保留一项服务。")
                      : serviceOff
                        ? st("先启用对应服务。")
                        : undefined
                  }
                  onCheckedChange={(checked) =>
                    void action("set_options", {
                      [option.id]: checked,
                    })
                  }
                />
              </div>
            </div>
          ) : (
            <fieldset
              className="clew-plugin-option m-0 min-w-0 border-0 px-3.5 pt-2.5 pb-[13px] [&_legend]:p-0 [&_legend]:font-[550]"
              key={option.id}
              disabled={pending || !plugin.installed}
            >
              <legend>
                {github && option.id === "toolsets"
                  ? st("可用类别")
                  : catalogText(option.label, option.labelZh)}
              </legend>
              {option.description && (
                <p className="cba-settings-row-description">
                  {catalogText(option.description, option.descriptionZh)}
                </p>
              )}
              <div className="clew-plugin-option-choices mt-[7px] flex flex-wrap gap-x-4 gap-y-1.5 [&_label]:inline-flex [&_label]:items-center [&_label]:gap-1.5">
                {option.choices.map((choice) => (
                  <label key={choice.id}>
                    <Checkbox
                      disabled={pending || !plugin.installed}
                      checked={option.value.includes(choice.id)}
                      onCheckedChange={(checked) =>
                        void action("set_options", {
                          [option.id]:
                            checked === true
                              ? [...option.value, choice.id]
                              : option.value.filter((id) => id !== choice.id),
                        })
                      }
                    />
                    {catalogText(choice.label, choice.labelZh)}
                  </label>
                ))}
              </div>
              <ActionResult
                result={outcome}
                actions={["set_options"]}
                optionId={option.id}
              />
            </fieldset>
          );
        })}
      </div>
      {guided && (
        <p className="cba-settings-footnote">
          {st("默认只读。开启写入后，操作仍按当前会话权限处理。")}
        </p>
      )}
    </section>
  );
  return (
    <div
      className="clew-plugin-detail grid min-w-0 gap-4 [&_.cba-settings-area>h3]:m-0 [&_.cba-settings-area>h3]:mb-[7px] [&_.cba-settings-row-control]:flex-wrap [&_.cba-settings-row-control]:gap-2"
      data-testid="plugin-details"
    >
      <div className="clew-plugin-detail-top flex items-center justify-between gap-2">
        <Button
          type="button"
          variant="ghost"
          className="clew-plugin-back h-auto justify-start gap-1.5 px-0 py-[5px] font-normal hover:bg-transparent hover:underline"
          onClick={back}
          disabled={pending}
        >
          <ArrowLeft size={15} aria-hidden="true" />
          {st("返回扩展与插件")}
        </Button>
        {guided && !plugin.installed && !plugin.cleanupPending && (
          <Button
            type="button"
            variant="primary"
            className="cba-settings-primary justify-self-start aria-busy:cursor-progress"
            disabled={pending}
            onClick={() => void action("install")}
          >
            {st(
              outcome?.action === "install" && outcome.phase === "working"
                ? "正在安装…"
                : "安装插件",
            )}
          </Button>
        )}
        {plugin.installed &&
          (plugin.skillStatus === "error" ||
            plugin.diagnostic === "plugin_mcp_package_invalid") && (
            <Button
              type="button"
              variant="secondary"
              disabled={pending}
              onClick={() => void action("install")}
            >
              {st("修复插件包")}
            </Button>
          )}
        {plugin.cleanupPending && (
          <Button
            type="button"
            variant="secondary"
            disabled={pending}
            onClick={() => void action("retry_cleanup")}
          >
            {st("重试清理")}
          </Button>
        )}
        {plugin.installed && (
          <Button
            type="button"
            variant="danger"
            className="cba-settings-danger"
            onClick={() => setConfirmUninstall(true)}
            disabled={pending || confirmUninstall}
          >
            {st("卸载插件")}
          </Button>
        )}
      </div>
      <header className="clew-plugin-heading flex items-start gap-3 py-[7px] [&_h2]:m-0 [&_p]:mt-1 [&_p]:mb-[5px]">
        <PluginIcon name={plugin.icon} />
        <div>
          <div className="clew-plugin-title flex min-w-0 flex-wrap items-center gap-2">
            <h2 tabIndex={-1} ref={heading}>
              {plugin.name}
            </h2>
            {!github && (
              <span className="clew-plugin-muted text-muted">
                {st(authLabels[plugin.authKind])}
              </span>
            )}
            <span className="clew-plugin-muted text-muted">
              v{plugin.version}
            </span>
          </div>
          <p className="cba-settings-row-description">{pluginCopy(plugin)}</p>
          {(!github ||
            !plugin.installed ||
            !plugin.enabled ||
            plugin.cleanupPending) && <PluginBadge value={plugin} />}
          {guided && outcome?.phase !== "working" && (
            <ActionResult result={outcome} actions={["install"]} />
          )}
        </div>
      </header>

      {confirmUninstall && (
        <section
          className="clew-plugin-confirm rounded-control border border-solid border-danger bg-danger-tint px-3 py-2.5 [&_h3]:mt-0 [&_h3]:mb-1.5 [&_p]:mt-0 [&_p]:mb-1.5"
          aria-label={st("确认卸载插件")}
        >
          <h3>{st("确认卸载插件")}</h3>
          <p>
            {st("将删除这个插件的服务、技能和凭证。手动添加的服务不受影响。")}
          </p>
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              type="button"
              variant="secondary"
              className="cba-settings-secondary aria-busy:cursor-progress"
              disabled={pending}
              onClick={() => setConfirmUninstall(false)}
            >
              {st("取消")}
            </Button>
            <Button
              type="button"
              variant="danger"
              className="cba-settings-danger"
              disabled={pending}
              onClick={() => void action("uninstall")}
            >
              {st("确认卸载")}
            </Button>
          </div>
          <ActionResult result={outcome} actions={["uninstall"]} />
        </section>
      )}

      {guided && optionsSection}
      {guided && plugin.installed && plugin.enabled && oauthUnavailable && (
        <p className="cba-settings-footnote">{st(authTitle)}</p>
      )}
      {guided && plugin.installed && plugin.enabled && !oauthUnavailable && (
        <>
          <GoogleWorkspaceSetup
            plugin={plugin}
            setup={guided}
            pending={pending}
            authorize={authorize}
            authorizing={authorizing}
            cancel={cancelAuthorization}
            disconnect={disconnectAuthorization}
            clear={() => void action("credential_clear")}
          />
          <ActionResult
            result={outcome}
            actions={["authorize", "oauth_disconnect", "credential_clear"]}
          />
        </>
      )}

      {github && plugin.installed && (
        <section
          className="cba-settings-area"
          data-testid="github-device-section"
        >
          <h3>{st("登录 GitHub")}</h3>
          <div className="cba-settings-card cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">{st(authTitle)}</div>
              <p className="cba-settings-row-description">
                {!oauthUnavailable &&
                  st(
                    githubProgress?.detail ??
                      (connected
                        ? "已通过 GitHub App 设备登录（Device Flow）连接，可在此断开。"
                        : "记下弹窗中的设备码，前往 GitHub 完成授权。"),
                  )}
              </p>
            </div>
            <div className="cba-settings-row-control">
              {authorizing ? (
                <Button
                  variant="secondary"
                  className="cba-settings-secondary aria-busy:cursor-progress"
                  type="button"
                  onClick={cancelAuthorization}
                >
                  {st("取消授权")}
                </Button>
              ) : (
                <>
                  {githubLogin &&
                    !oauthUnavailable &&
                    (!githubConnected || expired) && (
                      <Button
                        variant="primary"
                        className="cba-settings-primary justify-self-start aria-busy:cursor-progress"
                        type="button"
                        disabled={!plugin.enabled || pending || editingKey}
                        onClick={() => authorize()}
                      >
                        {st(expired ? "重新连接" : "登录 GitHub")}
                      </Button>
                    )}
                  {plugin.hasCredential && !oauthUnavailable && (
                    <Button
                      type="button"
                      variant="secondary"
                      className="cba-settings-secondary aria-busy:cursor-progress"
                      disabled={pending}
                      onClick={() => void action("credential_clear")}
                    >
                      {st("断开授权")}
                    </Button>
                  )}
                </>
              )}
            </div>
          </div>
          <ActionResult result={outcome} actions={authorizeActions} />
        </section>
      )}

      {plugin.authKind === "optionalKey" && (
        <section className="cba-settings-area" data-testid="plugin-key-section">
          <h3>{st("API Key（可选）")}</h3>
          <div className="cba-settings-card cba-settings-group">
            <div className="cba-settings-row">
              <div className="cba-settings-row-copy">
                <div className="cba-settings-row-title">
                  {st(plugin.hasCredential ? "已保存 API Key" : "使用匿名连接")}
                </div>
                <p className="cba-settings-row-description">
                  {st("不填也能连接。添加 API Key 可提高限额。")}
                </p>
              </div>
              {plugin.installed && !editingKey && (
                <div className="cba-settings-row-control">
                  <Button
                    type="button"
                    variant="secondary"
                    className="cba-settings-secondary aria-busy:cursor-progress"
                    disabled={pending}
                    onClick={() => setEditingKey(true)}
                  >
                    {st(plugin.hasCredential ? "更换" : "添加")}{" "}
                    {credentialName}
                  </Button>
                  {plugin.hasCredential && (
                    <Button
                      type="button"
                      variant="ghost"
                      className="clew-plugin-back h-auto justify-start gap-1.5 px-0 py-[5px] font-normal hover:bg-transparent hover:underline"
                      disabled={pending}
                      onClick={() => void action("credential_clear")}
                    >
                      {st("移除")} {credentialName}
                    </Button>
                  )}
                </div>
              )}
            </div>
            {editingKey && plugin.installed && (
              <form
                className="clew-plugin-key grid gap-2 px-3 py-2.5"
                onSubmit={(event) => void saveKey(event)}
              >
                <div className="clew-plugin-key-field min-w-0">
                  <ProtectedKeyField
                    api={protectedAPI}
                    version={version}
                    draft={{ serviceId: plugin.id }}
                    disabled={pending}
                    onChange={setHasDraft}
                  />
                </div>
                <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
                  <Button
                    type="button"
                    variant="secondary"
                    className="cba-settings-secondary aria-busy:cursor-progress"
                    disabled={pending}
                    onClick={() => {
                      setEditingKey(false);
                      setHasDraft(false);
                    }}
                  >
                    {st("取消")}
                  </Button>
                  <Button
                    type="submit"
                    variant="primary"
                    className="cba-settings-primary justify-self-start aria-busy:cursor-progress"
                    disabled={!hasDraft || pending}
                  >
                    {st("保存")} {credentialName}
                  </Button>
                </div>
              </form>
            )}
            <ActionResult result={outcome} actions={credentialActions} />
          </div>
        </section>
      )}

      {ghStatus && (
        <section className="cba-settings-area" data-testid="plugin-gh-section">
          <h3>{st("备选方式：本机 gh 命令行")}</h3>
          <div className="cba-settings-card cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">
                {st(ghLabels[ghStatus])}
              </div>
              <p className="cba-settings-row-description">
                {st(
                  "gh 与插件独立登录。插件登录或断开不会更改本机 gh 的账号。",
                )}
              </p>
              <p className="cba-settings-row-description">
                {st(
                  "让 Clew 使用 gh 时，请在对话中说明。受限命令默认断网，可只为这条命令批准联网。",
                )}
              </p>
            </div>
            <Button
              type="button"
              variant="secondary"
              className="cba-settings-secondary aria-busy:cursor-progress"
              disabled={pending || !plugin.installed}
              aria-busy={
                outcome?.action === "probe_gh" && outcome.phase === "working"
              }
              onClick={() => void action("probe_gh")}
            >
              {st(
                outcome?.action === "probe_gh" && outcome.phase === "working"
                  ? "检测中…"
                  : "检查 gh 状态",
              )}
            </Button>
          </div>
          <ActionResult result={outcome} actions={["probe_gh"]} />
        </section>
      )}

      {oauth && (
        <section
          className="cba-settings-area"
          data-testid="plugin-oauth-section"
        >
          <h3>{st("OAuth 授权")}</h3>
          <div className="cba-settings-card cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">{st(authTitle)}</div>
              <p className="cba-settings-row-description">
                {st("通过系统浏览器授权，可在此断开。")}
              </p>
            </div>
            <div className="cba-settings-row-control">
              {authorizing ? (
                <Button
                  type="button"
                  variant="secondary"
                  className="cba-settings-secondary aria-busy:cursor-progress"
                  onClick={cancelAuthorization}
                >
                  {st("取消授权")}
                </Button>
              ) : (
                <>
                  {!connected && (
                    <Button
                      type="button"
                      variant="primary"
                      className="cba-settings-primary justify-self-start aria-busy:cursor-progress"
                      disabled={
                        pending ||
                        !plugin.installed ||
                        !plugin.enabled ||
                        !canStartOAuth
                      }
                      onClick={() => authorize()}
                    >
                      {st(expired ? "重新连接" : "登录并授权")}
                    </Button>
                  )}
                  {(connected || expired) && (
                    <Button
                      type="button"
                      variant="secondary"
                      className="cba-settings-secondary aria-busy:cursor-progress"
                      disabled={pending}
                      onClick={disconnectAuthorization}
                    >
                      {st("断开授权")}
                    </Button>
                  )}
                </>
              )}
            </div>
          </div>
          <ActionResult result={outcome} actions={authorizeActions} />
        </section>
      )}

      <section className="cba-settings-area">
        <h3>{st("包含能力")}</h3>
        <div className="cba-settings-card cba-settings-group">
          <div className="cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">
                {st(builtinCapabilities[plugin.id]?.[0] ?? "插件工具")}
              </div>
              <p className="cba-settings-row-description">
                {catalogSummary(plugin)}
              </p>
            </div>
            <Badge
              text={
                !plugin.installed
                  ? "未安装"
                  : plugin.diagnostic === "McpPartialTools"
                    ? "部分工具可用"
                    : mcpStates[plugin.mcpStatus]
              }
              positive={
                plugin.diagnostic !== "McpPartialTools" &&
                ["connected", "ready"].includes(plugin.mcpStatus)
              }
              warning={
                plugin.diagnostic === "McpPartialTools" ||
                ["error", "needs_setup", "auth_expired"].includes(
                  plugin.mcpStatus,
                )
              }
            />
          </div>
          {plugin.skill && (
            <div className="cba-settings-row">
              <div className="cba-settings-row-copy">
                <div className="cba-settings-row-title">
                  {st(builtinCapabilities[plugin.id]?.[1] ?? "配套技能")}
                </div>
                <p className="cba-settings-row-description">
                  {builtinPluginSkillDescription(
                    plugin.skill,
                    plugin.id,
                    languageState().locale,
                  )}
                </p>
                {guided && (
                  <p className="cba-settings-row-description">
                    {st("需要创建或更改内容时，请在下方开启相应权限。")}
                  </p>
                )}
              </div>
              <Badge
                text={skillStates[plugin.skillStatus]}
                positive={plugin.skillStatus === "mounted"}
                warning={plugin.skillStatus === "error"}
              />
            </div>
          )}
        </div>
        {!!plugin.toolDiagnostics?.length && (
          <div
            role="status"
            className="clew-plugin-inline-result warning mt-1 mb-0 text-warn [&_p]:mt-0 [&_p]:mb-1"
          >
            <p>{st("以下所选工具未加载，其余可用工具不受影响：")}</p>
            <ul>
              {plugin.toolDiagnostics.map((tool) => (
                <li key={tool.name}>
                  <b>{tool.name}</b>
                  {" · "}
                  {tool.diagnostic?.code} {tool.diagnostic?.path || "/"}
                </li>
              ))}
            </ul>
          </div>
        )}
        {plugin.diagnostic === "plugin_mcp_owner_conflict" && (
          <p className="cba-settings-footnote">
            {st("同名的手动 MCP 服务仍在使用。没有修改该服务。")}
          </p>
        )}
        {(plugin.cleanupPending ||
          plugin.diagnostic === "plugin_cleanup_pending") && (
          <p className="cba-settings-footnote">
            {st("旧资源清理未完成，请重试清理。")}
          </p>
        )}
        {plugin.enabled &&
          ["error", "needs_setup", "auth_expired"].includes(plugin.mcpStatus) &&
          plugin.skillStatus === "mounted" && (
            <p className="cba-settings-footnote">
              {st(
                guided
                  ? "尚未完成本机设置，配套技能仍可使用。"
                  : "远程工具未连接，仍可使用配套技能。",
              )}
            </p>
          )}
      </section>

      {!guided && optionsSection}
      {plugin.enabled && !guided && (
        <section
          className="cba-settings-area"
          data-testid="plugin-network-check"
        >
          <div className="cba-settings-card cba-settings-row">
            <div className="cba-settings-row-copy">
              <h3 className="cba-settings-row-title">{st("连接测试")}</h3>
              <p
                className="cba-settings-row-description"
                id="clew-plugin-check-reason"
              >
                {st(
                  checkBlocked ??
                    (checkOutcome
                      ? undefined
                      : pluginNetworkFailure(plugin.diagnostic)) ??
                    "查看服务和工具是否可用。",
                )}
              </p>
              <ActionResult result={checkOutcome} actions={["check"]} />
            </div>
            <Button
              type="button"
              variant={checkBlocked ? "secondary" : "primary"}
              className={
                checkBlocked
                  ? "cba-settings-secondary"
                  : "cba-settings-primary justify-self-start aria-busy:cursor-progress"
              }
              disabled={pending || !!checkBlocked}
              aria-describedby="clew-plugin-check-reason"
              aria-busy={checking}
              onClick={() => void check()}
            >
              {st(checking ? "检测中…" : "测试连接")}
            </Button>
          </div>
        </section>
      )}
      <Disclosure
        className="cba-settings-card clew-plugin-technical text-xs text-muted"
        data-testid="plugin-technical-details"
      >
        <DisclosureTrigger className="w-fit min-h-0 p-0 text-xs font-normal text-muted hover:bg-transparent">
          {st("技术信息")}
        </DisclosureTrigger>
        <DisclosureContent className="grid gap-2 p-0">
          <p className="cba-settings-row-description clew-plugin-endpoint wrap-anywhere">
            <code>{plugin.mcp.id}</code>
            {" · "}
            {plugin.mcp.transport === "streamable_http"
              ? "Streamable HTTP · " + plugin.mcp.endpoint
              : "Google REST"}
          </p>
          {plugin.skill && (
            <p className="cba-settings-row-description">
              {st("技能")}: <code>{"$" + plugin.skill.name}</code>
            </p>
          )}
          <div className="clew-plugin-tools wrap-anywhere [&_ul]:m-0 [&_ul]:flex [&_ul]:list-none [&_ul]:flex-wrap [&_ul]:gap-x-5 [&_ul]:gap-y-[7px] [&_ul]:p-0 [&_li]:m-0">
            <p className="cba-settings-row-description">{st("允许的工具")}</p>
            <ul>
              {plugin.mcp.enabledTools.map((tool) => (
                <li key={tool}>
                  <code>{tool}</code>
                </li>
              ))}
            </ul>
          </div>
        </DisclosureContent>
      </Disclosure>

      <div className="clew-plugin-footer flex items-center justify-between gap-2 [&>:last-child]:ml-auto">
        {!confirmUninstall && (
          <ActionResult
            result={outcome}
            actions={
              guided ? ["enable", "disable", "retry_cleanup"] : lifecycleActions
            }
          />
        )}
        {(plugin.cleanupPending || guided) &&
        !plugin.installed ? null : !plugin.installed ? (
          <Button
            type="button"
            variant="primary"
            className="cba-settings-primary justify-self-start aria-busy:cursor-progress"
            disabled={pending}
            onClick={() => void action("install")}
          >
            {st(plugin.authKind === "optionalKey" ? "安装并启用" : "安装插件")}
          </Button>
        ) : (
          <Button
            type="button"
            variant={plugin.enabled ? "secondary" : "primary"}
            className={
              plugin.enabled
                ? "cba-settings-secondary"
                : "cba-settings-primary justify-self-start"
            }
            disabled={pending}
            onClick={() => void action(plugin.enabled ? "disable" : "enable")}
          >
            {st(plugin.enabled ? "停用插件" : "启用插件")}
          </Button>
        )}
      </div>
    </div>
  );
}

export function ExtensionSettings({
  projectId,
  sessionId,
  initialTab = "plugins",
  onWriting,
}: {
  projectId?: string;
  sessionId?: string;
  initialTab?: ExtensionTab;
  onWriting: (value: boolean) => void;
}) {
  useI18n();
  const api = window.clew;
  const [tab, setTab] = useState(initialTab);
  const [selectedId, setSelectedId] = useState<string>();
  const [initialUninstall, setInitialUninstall] = useState(false);
  const selected = useRef<string | undefined>(undefined);
  const [state, setState] = useState<PluginSettings>();
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [outcome, setOutcome] = useState<InlineResult>();
  const [loading, setLoading] = useState(true);
  const [pending, setPending] = useState(false);
  const [checking, setChecking] = useState(false);
  const [authorizationPhase, setAuthorizationPhase] =
    useState<AuthorizationPhase>();
  const oauthAttempt = useRef<{ id: string; cancelled: boolean } | undefined>(
    undefined,
  );
  const [gh, setGh] = useState<Record<string, PluginGhStatus>>({});
  const [updateNotices, setUpdateNotices] = useState<{
    version: string;
    ids: ReadonlySet<string>;
  }>();

  const busy = useRef(false);
  const writing = useRef(onWriting);
  writing.current = onWriting;
  const [childBusy, setChildBusy] = useState(false);
  const pane = useRef<HTMLDivElement>(null);
  const source = useRef<string | undefined>(undefined);
  const normalScroll = useRef(0);
  const restoring = useRef(false);
  const uid = useId();
  const [query, setQuery] = useState("");
  const [installedOnly, setInstalledOnly] = useState(false);
  const [retry, setRetry] = useState(0);
  const [workflow, setWorkflow] = useState<
    "install" | "update" | "import" | "export" | "marketplace"
  >();
  const [externalPreview, setExternalPreview] =
    useState<ExternalInstallPreview>();
  const [catalog, setCatalog] = useState<PluginCatalogSnapshot>();
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [catalogInstall, setCatalogInstall] = useState(false);
  const [portablePreview, setPortablePreview] = useState<PluginImportPreview>();

  useEffect(() => {
    let active = true;
    void api
      .pluginsSettings()
      .then(
        (result) => {
          if (active) setState(result);
        },
        () => {
          if (active) setError(st("无法读取插件目录。"));
        },
      )
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [api, retry]);

  const version = state?.version;
  useEffect(() => {
    if (workflow !== "marketplace" || !version) return;
    let active = true;
    setCatalogLoading(true);
    void api
      .pluginsCatalogList()
      .then(async (result) => {
        const settings =
          result.version === version ? undefined : await api.pluginsSettings();
        return { result, settings };
      })
      .then(
        ({ result, settings }) => {
          if (!active) return;
          setCatalog(result);
          if (settings) setState(settings);
          setCatalogLoading(false);
        },
        () => {
          if (!active) return;
          setError(st("无法读取插件目录。"));
          setCatalogLoading(false);
        },
      );
    return () => {
      active = false;
    };
  }, [api, version, workflow]);
  useEffect(() => {
    if (tab !== "plugins" || !version) return;
    let active = true;
    void api.pluginsExternalUpdateStatus(version).then(
      (items) => {
        if (active)
          setUpdateNotices({
            version,
            ids: new Set(
              items
                .filter(({ status }) => status === "available")
                .map(({ id }) => id),
            ),
          });
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [api, tab, version]);

  useEffect(() => {
    writing.current(pending || childBusy);
    return () => writing.current(false);
  }, [pending, childBusy]);

  const selectedPlugin = state?.items.find((item) => item.id === selectedId);
  const ghStatus = selectedPlugin && gh[selectedPlugin.id];
  const plugin =
    selectedPlugin && ghStatus
      ? { ...selectedPlugin, ghStatus }
      : selectedPlugin;
  function openDetail(id: string, origin?: HTMLElement, remove = false) {
    if (busy.current || childBusy) return;
    source.current = origin?.dataset.testid;
    normalScroll.current =
      pane.current?.closest(".cba-settings-main")?.scrollTop ?? 0;
    selected.current = id;
    setInitialUninstall(remove);
    setSelectedId(id);
    setError("");
    setOutcome(undefined);
    setMessage("");
  }
  function closeDetail() {
    if (busy.current || childBusy) return;
    if (workflow === "install" && catalogInstall) {
      setCatalogInstall(false);
      setWorkflow("marketplace");
      setExternalPreview(undefined);
      setError("");
      return;
    }
    if (workflow === "update") {
      setWorkflow(undefined);
      setExternalPreview(undefined);
      setError("");
      return;
    }
    selected.current = undefined;
    setInitialUninstall(false);
    restoring.current = true;
    setSelectedId(undefined);
    setWorkflow(undefined);
    setExternalPreview(undefined);
    setPortablePreview(undefined);
    setMessage("");
    setError("");
    setOutcome(undefined);
  }
  useLayoutEffect(() => {
    const scroll = pane.current?.closest(".cba-settings-main");
    if (selectedId || workflow) {
      scroll?.scrollTo({ top: 0, behavior: "instant" });
      return;
    }
    if (!restoring.current) return;
    scroll?.scrollTo({ top: normalScroll.current, behavior: "instant" });
    restoring.current = false;
    const original = source.current
      ? pane.current?.querySelector<HTMLElement>(
          `[data-testid="${CSS.escape(source.current)}"]`,
        )
      : undefined;
    (
      original ??
      pane.current?.querySelector<HTMLElement>(
        '[role="tab"][aria-selected="true"]',
      )
    )?.focus({ preventScroll: true });
  }, [selectedId, workflow, tab]);
  useEffect(() => {
    if (!selectedId && !workflow) return;
    const escape = (event: globalThis.KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.isComposing ||
        event.keyCode === 229 ||
        event.defaultPrevented
      )
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
      closeDetail();
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [selectedId, workflow, childBusy]);

  function openWorkflow(
    next: "install" | "import" | "export" | "marketplace",
    origin: HTMLElement,
  ) {
    if (busy.current || childBusy) return;
    source.current = origin.dataset.testid;
    normalScroll.current =
      pane.current?.closest(".cba-settings-main")?.scrollTop ?? 0;
    setSelectedId(undefined);
    selected.current = undefined;
    setWorkflow(next);
    if (next === "marketplace") {
      setCatalog(undefined);
      setCatalogLoading(true);
    }
    setCatalogInstall(false);
    setExternalPreview(undefined);
    setPortablePreview(undefined);
    setError("");
    setOutcome(undefined);
    setMessage("");
  }

  function externalProblem(problem: unknown) {
    const code = problem instanceof Error ? problem.message : "";
    if (code.includes("confirmation_cancelled")) return;
    if (code.includes("version_conflict")) {
      if (workflow === "update") setWorkflow(undefined);
      if (workflow === "marketplace") setCatalog(undefined);
      setExternalPreview(undefined);
      setPortablePreview(undefined);
      void api.pluginsSettings().then(setState, () => {});
      setError(messageFor(problem, false));
      return;
    }
    const size =
      /plugin_package_too_large:(file_bytes|bundle_bytes|entries|scan_entries|response_bytes|skills):(\d{1,20}):(\d{1,20})\b/.exec(
        code,
      );
    if (size) {
      const labels: Record<string, string> = {
        file_bytes: "单文件大小（字节）",
        bundle_bytes: "插件包总大小（字节）",
        entries: "插件包文件数",
        scan_entries: "已扫描目录条目数",
        response_bytes: "已读取远端数据大小（字节）",
        skills: "插件技能数量",
      };
      setError(
        st("{item}超限：已发现 {actual}，上限 {limit}。")
          .replace("{item}", st(labels[size[1]]))
          .replace("{actual}", size[2])
          .replace("{limit}", size[3]),
      );
      return;
    }
    const connectionFailure = pluginNetworkFailure(code);
    if (connectionFailure) {
      setError(st(connectionFailure));
      return;
    }
    const copy: [RegExp, string][] = [
      [/oauth_policy_denied/, "无法连接这个服务，请检查地址和访问设置。"],
      [/plugin_review_expired/, "此预览已过期，请重新读取。"],
      [/plugin_catalog_exists/, "这个市场来源已添加。"],
      [/plugin_catalog_limit/, "市场来源已达上限。请先移除不需要的来源。"],
      [
        /plugin_catalog_missing|plugin_catalog_entry_missing/,
        "市场来源或条目已变化，请重新打开市场。",
      ],
      [
        /mcp_runner_unavailable/,
        "找不到插件所需的运行器。请安装对应运行器并检查 PATH。",
      ],
      [/plugin_launch_changed/, "启动命令已变化，请重新检查并确认。"],
      [/plugin_unsafe_path/, "插件脚本或工作目录不在安全的安装目录内。"],
      [/plugin_export_exists/, "文件已存在。请另选一个文件名。"],
      [/plugin_import_too_large/, "JSON 文件超过允许大小。"],
      [/plugin_package_too_large/, "插件包超过来源或大小限制。"],
      [/\bmcp_project_required\b/, stdioProjectRequired],
      [
        /owner_conflict|collision|mcp_server_exists/,
        "插件或服务的标识冲突。未覆盖现有设置。",
      ],
      [
        /invalid|unsupported|digest|manifest|source_changed/,
        "无法读取这个插件或配置文件。请核对来源和版本。",
      ],
    ];
    setError(
      st(
        copy.find(([match]) => match.test(code))?.[1] ??
          "未能完成此操作，请重试。",
      ),
    );
  }

  async function runExternal<T>(
    request: () => Promise<T>,
    receive: (result: T) => void,
  ) {
    if (!state || busy.current || childBusy) return;
    busy.current = true;
    setPending(true);
    setError("");
    setMessage("");
    try {
      const result = await request();
      busy.current = false;
      receive(result);
    } catch (problem) {
      externalProblem(problem);
    } finally {
      busy.current = false;
      setPending(false);
    }
  }

  function inspect(kind: ExternalSourceKind, url?: string) {
    setExternalPreview(undefined);
    void runExternal(
      () =>
        api.pluginsExternalPreview(
          undefined,
          state!.version,
          kind,
          kind === "local" ? undefined : url,
        ),
      (result) => {
        if (result) setExternalPreview(result);
      },
    );
  }

  function manageCatalog(
    request: (version: string) => Promise<PluginCatalogSnapshot | null>,
  ) {
    if (!catalog || catalog.version !== state?.version) return;
    void runExternal(
      async () => {
        const result = await request(catalog.version);
        if (!result) return null;
        return { catalog: result, plugins: await api.pluginsSettings() };
      },
      (result) => {
        if (!result) return;
        setCatalog(result.catalog);
        setState(result.plugins);
      },
    );
  }

  function startCatalogInstall(id: string, entry: string) {
    if (!catalog || catalog.version !== state?.version) return;
    void runExternal(
      () => api.pluginsCatalogSelect(catalog.version, id, entry),
      (result) => {
        setExternalPreview(result);
        setCatalogInstall(true);
        setWorkflow("install");
      },
    );
  }

  function pickPortable() {
    void runExternal(
      () => api.pluginsPortablePreview(undefined, state!.version),
      (result) => {
        if (result) setPortablePreview(result);
      },
    );
  }

  function checkUpdate(item = plugin) {
    const current = item?.external;
    const origin = current?.source;
    if (!state || !current || origin?.kind !== "github") return;
    if (githubSourcePinned(origin)) {
      setMessage(st("此插件已固定在指定提交，不会跟踪更新。"));
      return;
    }
    void runExternal(
      () =>
        api.pluginsExternalPreview(
          undefined,
          state.version,
          "github",
          origin.repository,
          origin.reference,
          origin.subdirectory,
        ),
      (result) => {
        if (result?.kind !== "package") {
          setError(st("无法读取这个插件或配置文件。请核对来源和版本。"));
          return;
        }
        switch (compareGithubUpdate(current, result.package)) {
          case "invalid":
            setError(
              st("跟踪版本的插件标识、来源或内容校验不匹配，无法更新。"),
            );
            return;
          case "unchanged":
            setUpdateNotices((previous) => {
              if (previous?.version !== state.version) return previous;
              const ids = new Set(previous.ids);
              ids.delete(current.id);
              return { ...previous, ids };
            });
            setMessage(st("跟踪版本与已安装的插件内容相同。"));
            return;
          case "changed":
            setExternalPreview(result);
            setWorkflow("update");
        }
      },
    );
  }

  function restorePlugin() {
    const expected = plugin?.external;
    const origin = expected?.source;
    if (!origin || !state) return;
    setWorkflow("install");
    setExternalPreview(undefined);
    void runExternal(
      () =>
        origin.kind === "local"
          ? api.pluginsExternalPreview(undefined, state.version, "local")
          : api.pluginsExternalPreview(
              undefined,
              state.version,
              "github",
              origin.repository,
              origin.commit,
              origin.subdirectory,
            ),
      (result) => {
        if (!result) return;
        if (
          result.kind !== "package" ||
          result.package.id !== expected.id ||
          result.package.digest !== expected.digest
        ) {
          setError(st("跟踪版本的插件标识、来源或内容校验不匹配，无法更新。"));
          return;
        }
        setExternalPreview(result);
      },
    );
  }

  async function change(
    item: Plugin,
    kind: DetailAction | "check",
    options?: Record<string, PluginOptionValue>,
  ) {
    if (busy.current || !state) return false;
    busy.current = true;
    setPending(true);
    setChecking(kind === "check");
    setError("");
    setMessage("");
    const optionId = options && Object.keys(options)[0];
    const feedback = (phase: InlineResult["phase"], text: string) => {
      if (!item.external) {
        setOutcome({ pluginId: item.id, action: kind, optionId, phase, text });
      } else if (phase === "failure") {
        setError(text);
      } else if (phase === "success") {
        setMessage(text);
      }
    };
    feedback(
      "working",
      st(
        kind === "check" || kind === "probe_gh"
          ? "检测中…"
          : kind === "install"
            ? "正在安装…"
            : kind === "uninstall"
              ? "正在卸载…"
              : "正在保存…",
      ),
    );
    try {
      if (kind === "probe_gh") {
        const result = await api.pluginsGhStatus(
          undefined,
          state.version,
          item.id,
        );
        setGh((previous) => ({ ...previous, [item.id]: result.status }));
        feedback("success", "");
        return true;
      }
      const next =
        kind === "check"
          ? await api.pluginsCheck(undefined, state.version, item.id)
          : options
            ? await api.pluginsWrite(
                undefined,
                state.version,
                item.id,
                kind,
                options,
              )
            : await api.pluginsWrite(undefined, state.version, item.id, kind);
      setState(next);
      const result = next.items.find((e) => e.id === item.id);
      if (
        (kind === "uninstall" || kind === "retry_cleanup") &&
        result?.cleanupPending
      ) {
        feedback("failure", st("旧资源清理未完成，请重试清理。"));
        return false;
      }
      if (kind === "retry_cleanup" && !result?.installed) {
        busy.current = false;
        closeDetail();
        setMessage(st("旧资源已清理。"));
        return true;
      }
      if (kind === "uninstall" && selected.current === item.id) {
        busy.current = false;
        closeDetail();
        setMessage(st("插件已卸载。"));
        return true;
      }
      if (kind === "check") {
        const ok =
          result?.mcpStatus === "connected" || result?.mcpStatus === "ready";
        feedback(ok ? "success" : "failure", checkMessage(result));
      } else {
        feedback(
          "success",
          st(
            {
              install: item.installed ? "插件包已修复。" : "插件已安装并启用。",
              retry_cleanup: "旧资源已清理。",
              restore: "已恢复前版。请检查服务授权和工具权限。",
              enable: "插件已启用。",
              disable: "插件已停用。保存的凭证已保留。",

              uninstall: "插件已卸载。",
              credential_save: "API Key 已保存。",
              credential_clear:
                item.authKind === "optionalKey"
                  ? "已移除 API Key，将使用匿名连接。"
                  : "已断开授权。",
              set_options: "插件选项已保存。",
              oauth_disconnect: "已断开授权。",
            }[kind],
          ),
        );
      }
      return true;
    } catch (problem) {
      if (
        problem instanceof Error &&
        problem.message.includes("version_conflict")
      ) {
        const actual = await api.pluginsSettings().catch(() => null);
        if (actual) setState(actual);
      }
      feedback("failure", messageFor(problem, kind === "check"));
      return false;
    } finally {
      busy.current = false;
      setPending(false);
      setChecking(false);
    }
  }

  async function startAuthorization(item: Plugin, client?: GoogleClientInput) {
    if (!state || busy.current) return;
    const attempt = { id: crypto.randomUUID(), cancelled: false };
    oauthAttempt.current = attempt;
    busy.current = true;
    setPending(true);
    setAuthorizationPhase(item.id === "github" ? "requesting" : "browser");
    setError("");
    setMessage("");
    const feedback = (phase: InlineResult["phase"], text: string) =>
      setOutcome({ pluginId: item.id, action: "authorize", phase, text });
    feedback("working", "");
    let unsubscribe: (() => void) | undefined;
    try {
      if (item.id === "github")
        unsubscribe = api.onGithubLoginProgress(({ attemptId, phase }) => {
          if (attempt.id === attemptId && !attempt.cancelled)
            setAuthorizationPhase(phase);
        });
      const next = await api.pluginsOAuthStart(
        undefined,
        state.version,
        item.id,
        attempt.id,
        ...(client ? [client] : []),
      );
      if (attempt.cancelled) {
        feedback("success", st("已取消授权。"));
        return;
      }
      setState(next);
      const actual = next.items.find((row) => row.id === item.id);
      if (
        item.id === "github"
          ? actual?.githubDeviceConnected
          : actual?.google?.email || actual?.authorization === "authorized"
      )
        feedback("success", st("已完成授权。"));
      else feedback("failure", st("未能完成授权，请重试。"));
    } catch (problem) {
      if (
        attempt.cancelled ||
        (problem instanceof Error &&
          /(?:confirmation|oauth)_cancelled/.test(problem.message))
      )
        feedback("success", st("已取消授权。"));
      else if (
        item.google &&
        problem instanceof Error &&
        problem.message.includes("google_")
      ) {
        const errors: Record<string, string> = {
          google_callback_busy:
            "本机回调端口 42863 已占用，请结束其他授权后重试。",
          google_api_disabled:
            "服务 API 尚未启用，请在下方启用所选 API 后重试。",
          google_missing_scope: "没有获得所选权限，请重新授权。",
          google_refresh_required: "未获得独立刷新令牌，请重新授权。",
          google_invalid_client: "请检查 Web 客户端 ID 和密钥。",
          google_account_mismatch: "账号不一致，原连接已保留。请先断开再换号。",
          google_expired: "授权已过期，请重试。",
        };
        feedback(
          "failure",
          st(
            Object.entries(errors).find(([key]) =>
              problem.message.includes(key),
            )?.[1] ?? "未能完成授权，请重试。",
          ),
        );
      } else if (
        problem instanceof Error &&
        problem.message.includes("version_conflict")
      ) {
        const next = await api.pluginsSettings().catch(() => null);
        if (next) setState(next);
        feedback("failure", messageFor(problem, false));
      } else if (
        problem instanceof Error &&
        /\boauth_policy_denied\b/.test(problem.message)
      )
        feedback("failure", st("无法连接这个服务，请检查地址和访问设置。"));
      else if (
        problem instanceof Error &&
        /\bgithub_device_expired\b/.test(problem.message)
      )
        feedback("failure", st("设备码已过期，请重新登录 GitHub。"));
      else if (
        problem instanceof Error &&
        /github_device_denied/.test(problem.message)
      )
        feedback("failure", st("GitHub 授权被拒绝。"));
      else if (
        problem instanceof Error &&
        /github_device_(?:disabled|invalid_client)/.test(problem.message)
      )
        feedback("failure", st("GitHub 应用未启用设备登录或客户端 ID 无效。"));
      else
        feedback(
          "failure",
          st(pluginNetworkFailure(problem) ?? "未能完成授权，请重试。"),
        );
    } finally {
      unsubscribe?.();
      oauthAttempt.current = undefined;
      busy.current = false;
      setPending(false);
      setAuthorizationPhase(undefined);
    }
  }

  async function cancelAuthorization() {
    const attempt = oauthAttempt.current;
    if (!attempt || attempt.cancelled) return;
    attempt.cancelled = true;
    try {
      await api.pluginsOAuthCancel(attempt.id);
    } catch {
      attempt.cancelled = false;
      if (selected.current)
        setOutcome({
          pluginId: selected.current,
          action: "authorize",
          phase: "failure",
          text: st("未能取消授权。"),
        });
    }
  }

  function tabKey(event: KeyboardEvent, index: number) {
    if (pending || childBusy) return;
    const next = {
      ArrowRight: (index + 1) % tabs.length,
      ArrowLeft: (index + tabs.length - 1) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    setTab(tabs[next].id);
    pane.current
      ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
      [next]?.focus();
  }

  const { installed, builtin, external, empty } = pluginGroups(
    state?.items ?? [],
    query,
    installedOnly,
  );
  // Marketplace listing IDs are local to their registry. Match the actual package only after preview.
  const candidate =
    externalPreview?.kind === "package" ? externalPreview.package : undefined;
  const previous = candidate
    ? state?.items.find((row) => row.installed && row.id === candidate.id)
        ?.external
    : undefined;
  const repair = !!previous && previous.digest === candidate?.digest;
  const replacing = previous && !repair ? previous : undefined;
  const updateAvailable = (item: Plugin) =>
    item.installed &&
    !item.cleanupPending &&
    item.external?.packageReady !== false &&
    updateNotices?.version === state?.version &&
    !!updateNotices?.ids.has(item.id);

  return (
    <div
      ref={pane}
      className="clew-extension-settings grid min-w-0 gap-[15px] [&>[role=tabpanel]>.cba-settings-area+.cba-settings-area]:mt-4 [&_.cba-settings-group>.clew-plugin-inline-result]:px-3 [&_.cba-settings-group>.clew-plugin-inline-result]:pb-2 [&_.clew-plugin-key+.clew-plugin-inline-result]:px-3 [&_.clew-plugin-key+.clew-plugin-inline-result]:pb-2"
      data-testid="extension-settings"
    >
      {workflow && state ? (
        workflow === "marketplace" ? (
          <PluginMarketplace
            snapshot={catalog?.version === version ? catalog : undefined}
            pending={pending || catalogLoading}
            back={closeDetail}
            retry={() =>
              void runExternal(
                async () => {
                  const result = await api.pluginsCatalogList();
                  const settings =
                    result.version === version
                      ? undefined
                      : await api.pluginsSettings();
                  return { result, settings };
                },
                ({ result, settings }) => {
                  setCatalog(result);
                  if (settings) setState(settings);
                },
              )
            }
            add={(kind: PluginCatalogKind, url) =>
              manageCatalog((version) =>
                api.pluginsCatalogAdd(version, kind, url),
              )
            }
            refresh={(id) =>
              manageCatalog((version) => api.pluginsCatalogRefresh(version, id))
            }
            remove={(id) =>
              manageCatalog((version) => api.pluginsCatalogRemove(version, id))
            }
            install={startCatalogInstall}
          />
        ) : workflow === "install" || workflow === "update" ? (
          <InstallExternal
            updating={replacing}
            repair={repair}
            preview={externalPreview}
            pending={pending}
            completion={message}
            back={closeDetail}
            inspect={inspect}
            choose={(entry) => {
              if (!externalPreview) return;
              void runExternal(
                () =>
                  api.pluginsExternalChoose(
                    undefined,
                    externalPreview.ticket,
                    entry,
                  ),
                setExternalPreview,
              );
            }}
            apply={() => {
              if (externalPreview?.kind !== "package") return;
              void runExternal(
                () =>
                  api.pluginsExternalInstall(undefined, externalPreview.ticket),
                (next) => {
                  if (!next) return;
                  setState(next);
                  setWorkflow(undefined);
                  setExternalPreview(undefined);
                  const id = externalPreview.package.id;
                  setCatalogInstall(false);
                  const actual = next.items.find((item) => item.id === id);
                  if (
                    !actual?.installed ||
                    !actual.external?.packageReady ||
                    actual.external.digest !== externalPreview.package.digest
                  ) {
                    setError(st("未能确认插件包已就绪，请检查插件状态。"));
                    return;
                  }
                  if (workflow !== "update") openDetail(id);
                  setMessage(
                    st(
                      actual.cleanupPending
                        ? "插件已更新，旧资源待清理。"
                        : repair
                          ? "插件包已修复。"
                          : replacing
                            ? "插件已更新。"
                            : "插件已安装。",
                    ),
                  );
                },
              );
            }}
          />
        ) : (
          <TransferPlugins
            key={workflow}
            mode={workflow}
            preview={portablePreview}
            reviewUpdate={(row) => {
              const source = row.desired?.source;
              if (!source) return;
              void runExternal(
                () =>
                  source.kind === "local"
                    ? api.pluginsExternalPreview(
                        undefined,
                        state.version,
                        "local",
                      )
                    : api.pluginsExternalPreview(
                        undefined,
                        state.version,
                        "github",
                        source.repository,
                        source.commit,
                        source.subdirectory,
                        source.reference,
                      ),
                (result) => {
                  if (!result) return;
                  if (
                    result.kind !== "package" ||
                    result.package.id !== row.id ||
                    result.package.digest !== source.digest
                  ) {
                    setError(
                      st(
                        "跟踪版本的插件标识、来源或内容校验不匹配，无法更新。",
                      ),
                    );
                    return;
                  }
                  setExternalPreview(result);
                  setWorkflow("update");
                },
              );
            }}
            pending={pending}
            completion={message}
            back={closeDetail}
            choose={pickPortable}
            apply={() => {
              if (!portablePreview) return;
              void runExternal(
                () =>
                  api.pluginsPortableImport(undefined, portablePreview.ticket),
                (next) => {
                  if (!next) return;
                  setState(next);
                  setPortablePreview(undefined);
                  setMessage(st("已导入插件配置。"));
                },
              );
            }}
            save={() =>
              void runExternal(
                () => api.pluginsPortableExport(undefined, state.version),
                (saved) => {
                  if (saved) setMessage(st("插件配置已保存为 JSON 文件。"));
                },
              )
            }
          />
        )
      ) : !plugin ? (
        <>
          <header className="cba-settings-heading [&_h2]:m-0 [&_p]:mt-[5px] [&_p]:mb-0 [&_p]:text-muted">
            <h2>{st("扩展与插件")}</h2>
            <p>{st("管理本机插件、技能和 MCP 服务。")}</p>
          </header>
          {!!state?.diagnostics?.length && (
            <div role="status" className="cba-settings-footnote">
              {st("部分插件配置无效，已隔离；其他插件仍可使用。")}
              {state.diagnostics.map((row) => (
                <p key={row.entry}>
                  {row.entry}: {row.code}
                </p>
              ))}
            </div>
          )}
          <div
            className="clew-extension-tabs flex w-fit max-w-full items-center gap-[3px] rounded-[10px] border border-solid border-subtle bg-surface p-1"
            role="tablist"
            aria-label={st("扩展与插件")}
          >
            {tabs.map((item, index) => (
              <Button
                type="button"
                role="tab"
                variant="ghost"
                className="h-auto whitespace-nowrap rounded-[6px] px-3 py-1.5 font-normal text-muted aria-selected:bg-raised aria-selected:text-primary"
                aria-selected={tab === item.id}
                aria-controls={uid + "-panel"}
                aria-disabled={pending || childBusy}
                id={uid + "-" + item.id}
                tabIndex={tab === item.id ? 0 : -1}
                key={item.id}
                onClick={() => {
                  if (!busy.current && !childBusy) setTab(item.id);
                }}
                onKeyDown={(event) => tabKey(event, index)}
              >
                {st(item.title)}
              </Button>
            ))}
          </div>
          <div
            role="tabpanel"
            id={uid + "-panel"}
            aria-labelledby={uid + "-" + tab}
          >
            {tab === "plugins" && (
              <>
                <div className="clew-plugin-toolbar mt-[3px] mb-5 flex flex-wrap items-center gap-2">
                  <label className="relative m-0 block min-w-0 flex-[1_1_160px]">
                    <Search
                      className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-muted"
                      size={15}
                      aria-hidden="true"
                    />
                    <Input
                      className="bg-raised pl-8"
                      aria-label={st("搜索插件")}
                      placeholder={st("搜索插件名称或能力…")}
                      value={query}
                      onChange={(event) => setQuery(event.target.value)}
                    />
                  </label>
                  <div
                    aria-label={st("筛选插件")}
                    className="clew-plugin-filters flex w-fit max-w-full items-center gap-[3px] rounded-[10px] border border-solid border-subtle bg-surface p-0.5"
                  >
                    <Button
                      type="button"
                      variant="ghost"
                      className="h-auto whitespace-nowrap rounded-[6px] px-3 py-1.5 font-normal text-muted aria-pressed:bg-raised aria-pressed:text-primary"
                      aria-pressed={!installedOnly}
                      onClick={() => setInstalledOnly(false)}
                    >
                      {st("全部")}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      className="h-auto whitespace-nowrap rounded-[6px] px-3 py-1.5 font-normal text-muted aria-pressed:bg-raised aria-pressed:text-primary"
                      aria-pressed={installedOnly}
                      onClick={() => setInstalledOnly(true)}
                    >
                      {st("已安装")}
                    </Button>
                  </div>
                  {state && (
                    <PluginActionMenu
                      label={st("插件操作")}
                      triggerText={st("管理")}
                      testId="plugin-manage-menu"
                      disabled={pending}
                      actions={[
                        {
                          id: "plugin-workflow-marketplace",
                          label: st("插件市场"),
                          icon: "folder-open",
                          run: (origin) => openWorkflow("marketplace", origin),
                        },
                        {
                          id: "plugin-workflow-install",
                          label: st("安装外部插件"),
                          icon: "plus",
                          run: (origin) => openWorkflow("install", origin),
                        },
                        {
                          id: "plugin-workflow-export",
                          label: st("导出配置"),
                          icon: "file",
                          run: (origin) => openWorkflow("export", origin),
                        },
                        {
                          id: "plugin-workflow-import",
                          label: st("导入配置"),
                          icon: "folder-open",
                          run: (origin) => openWorkflow("import", origin),
                        },
                      ]}
                    />
                  )}
                </div>
                {loading ? (
                  <p role="status" className="cba-settings-footnote">
                    {st("正在读取插件目录…")}
                  </p>
                ) : !state ? (
                  <Button
                    type="button"
                    variant="secondary"
                    className="cba-settings-secondary aria-busy:cursor-progress"
                    onClick={() => {
                      setError("");
                      setLoading(true);
                      setRetry((n) => n + 1);
                    }}
                  >
                    {st("重试")}
                  </Button>
                ) : (
                  <>
                    {(installedOnly
                      ? [
                          {
                            id: "installed",
                            title: undefined,
                            items: installed,
                          },
                        ]
                      : [
                          { id: "builtin", title: "内置目录", items: builtin },
                          {
                            id: "external",
                            title: "外部插件",
                            items: external,
                          },
                        ]
                    )
                      .filter((group) => group.items.length > 0)
                      .map((group) => (
                        <section
                          className="cba-settings-area clew-plugin-section [&+.clew-plugin-section]:mt-6"
                          key={group.id}
                          data-testid={"plugin-section-" + group.id}
                          aria-label={st(group.title ?? "已安装")}
                        >
                          {group.title && <h3>{st(group.title)}</h3>}
                          <div className="clew-plugin-catalog grid min-w-0 grid-cols-2 items-start gap-x-6 gap-y-1 [@media(max-width:800px)]:gap-x-2">
                            {group.items.map((item) => {
                              const { text, tone } = pluginOverview(item);
                              const isInstalled = isPluginInstalled(item);
                              const showStatus =
                                isInstalled && tone !== "positive";
                              const showUpdate = updateAvailable(item);
                              return (
                                <div
                                  className={cn(
                                    "group clew-plugin-catalog-card clew-plugin-row grid min-h-[62px] min-w-0 grid-cols-[minmax(0,1fr)_var(--ui-control-md)] items-center gap-2 rounded-control px-2 py-1 hover:bg-hover focus-within:bg-hover [@media(max-width:800px)]:gap-x-1 [@media(max-width:800px)]:grid-cols-[minmax(0,1fr)_var(--ui-control-sm)]",
                                    showUpdate &&
                                      "has-update grid-cols-[minmax(0,1fr)_auto_var(--ui-control-md)] [@media(max-width:800px)]:grid-cols-[minmax(0,1fr)_auto_var(--ui-control-sm)]",
                                  )}
                                  key={item.id}
                                  data-plugin-id={item.id}
                                >
                                  <Button
                                    type="button"
                                    variant="ghost"
                                    className="clew-plugin-item grid h-auto min-w-0 grid-cols-[auto_minmax(0,1fr)] items-center gap-3 rounded-control border-0 bg-transparent px-0 py-1 text-left text-primary hover:bg-transparent [@media(max-width:800px)]:[&_.clew-plugin-icon]:size-[30px]"
                                    data-testid={
                                      item.external
                                        ? "plugin-installed-" + item.id
                                        : "plugin-catalog-" + item.id
                                    }
                                    disabled={pending}
                                    aria-label={
                                      st("查看插件：") +
                                      item.name +
                                      " · " +
                                      st(text)
                                    }
                                    onClick={(event) =>
                                      openDetail(item.id, event.currentTarget)
                                    }
                                  >
                                    <PluginIcon name={item.icon} />
                                    <span className="clew-plugin-copy grid min-w-0 gap-0.5 [&_strong]:block [&_strong]:min-w-0 [&_strong]:truncate [&_strong]:font-[575]">
                                      <span className="clew-plugin-title flex min-w-0 flex-nowrap items-center gap-1">
                                        <strong title={item.name}>
                                          {item.name}
                                        </strong>
                                        {showStatus && (
                                          <span
                                            title={st(text)}
                                            className={cn(
                                              "clew-plugin-list-status max-w-1/2 min-w-0 flex-[0_1_auto] truncate text-[11px] leading-[1.3] font-normal",
                                              tone === "warning"
                                                ? "warning text-warn"
                                                : "text-muted",
                                            )}
                                          >
                                            {st(text)}
                                          </span>
                                        )}
                                      </span>
                                      <span
                                        title={pluginCopy(item)}
                                        className="clew-plugin-list-description min-w-0 truncate text-xs text-muted font-normal"
                                      >
                                        {catalogSummary(item)}
                                      </span>
                                    </span>
                                  </Button>
                                  {showUpdate && (
                                    <Button
                                      type="button"
                                      variant="ghost"
                                      className="clew-plugin-update-badge h-auto self-center rounded-control border-0 bg-transparent px-2 py-1 text-[11px] font-normal text-warn hover:bg-hover"
                                      data-testid={"plugin-update-" + item.id}
                                      disabled={pending || childBusy}
                                      onClick={(event) => {
                                        openDetail(
                                          item.id,
                                          event.currentTarget,
                                        );
                                        checkUpdate(item);
                                      }}
                                    >
                                      {st("有更新")}
                                    </Button>
                                  )}
                                  {item.cleanupPending && !item.installed ? (
                                    <IconButton
                                      aria-label={
                                        st("重试清理") + " · " + item.name
                                      }
                                      disabled={pending}
                                      onClick={() =>
                                        void change(item, "retry_cleanup")
                                      }
                                    >
                                      <RefreshCw size={17} aria-hidden="true" />
                                    </IconButton>
                                  ) : isInstalled ? (
                                    <PluginActionMenu
                                      label={st("更多插件操作：") + item.name}
                                      testId={"plugin-more-" + item.id}
                                      disabled={pending}
                                      actions={[
                                        {
                                          label: st(
                                            item.enabled ? "停用" : "启用",
                                          ),
                                          icon: item.enabled ? "stop" : "check",
                                          disabled: item.cleanupPending,
                                          run: () =>
                                            void change(
                                              item,
                                              item.enabled
                                                ? "disable"
                                                : "enable",
                                            ),
                                        },
                                        {
                                          id: "plugin-configure-" + item.id,
                                          label: st("设置"),
                                          icon: "settings",
                                          run: (origin) =>
                                            openDetail(item.id, origin),
                                        },
                                        {
                                          label: st("卸载"),
                                          icon: "trash",
                                          danger: true,
                                          run: (origin) =>
                                            openDetail(item.id, origin, true),
                                        },
                                      ]}
                                    />
                                  ) : (
                                    <IconButton
                                      className="clew-plugin-catalog-add inline-grid size-control-md min-w-0 place-items-center rounded-control border-0 bg-transparent p-0 text-muted group-hover:bg-active group-hover:text-primary [@media(max-width:800px)]:w-control-sm"
                                      data-testid={"plugin-add-" + item.id}
                                      aria-label={st("查看插件：") + item.name}
                                      disabled={pending}
                                      onClick={(event) =>
                                        openDetail(item.id, event.currentTarget)
                                      }
                                    >
                                      <Plus size={17} aria-hidden="true" />
                                    </IconButton>
                                  )}
                                </div>
                              );
                            })}
                          </div>
                        </section>
                      ))}
                    {empty === "first_install" && (
                      <div
                        className="cba-settings-card clew-plugin-list-empty flex flex-wrap items-center gap-2 p-3 text-muted [&_p]:font-semibold [&_p]:text-primary"
                        data-testid="plugin-empty-installed"
                      >
                        <p>{st("尚未安装插件。")}</p>
                        {installedOnly ? (
                          <Button
                            type="button"
                            variant="secondary"
                            className="cba-settings-secondary aria-busy:cursor-progress"
                            onClick={() => setInstalledOnly(false)}
                          >
                            {st("查看内置目录")}
                          </Button>
                        ) : (
                          <span>
                            {st("可在内置目录查看插件，或安装外部插件。")}
                          </span>
                        )}
                      </div>
                    )}
                    {empty === "no_matches" && (
                      <p
                        className="cba-settings-footnote"
                        data-testid="plugin-empty-search"
                      >
                        {st("没有匹配的插件。")}
                      </p>
                    )}
                  </>
                )}
                {message && (
                  <p
                    className="cba-settings-footnote clew-plugin-list-receipt mb-3"
                    role="status"
                  >
                    {message}
                  </p>
                )}
                <ActionResult result={outcome} actions={lifecycleActions} />
              </>
            )}
            {tab === "skills" &&
              (projectId ? (
                <Skills
                  surface="settings"
                  pid={projectId}
                  sessionId={sessionId}
                  onPlugin={openDetail}
                  onWriting={setChildBusy}
                />
              ) : (
                <section className="cba-settings-area">
                  <p className="cba-settings-footnote">
                    {st("打开一个项目后可以查看该项目的技能目录。")}
                  </p>
                  {state?.items.flatMap((item) =>
                    item.installed
                      ? (item.external?.skills ?? []).map((skill) => (
                          <div
                            key={item.id + ":" + skill.name}
                            className="cba-settings-card cba-settings-row"
                          >
                            <div className="cba-settings-row-copy">
                              <strong>{skill.name}</strong>{" "}
                              <Badge text="外部插件" />
                              {skill.description && (
                                <p className="cba-settings-row-description">
                                  {skill.description}
                                </p>
                              )}
                              <span className="cba-settings-row-description">
                                {st(item.enabled ? "仅显式调用" : "已禁用")}
                              </span>
                            </div>
                            <Button
                              type="button"
                              variant="secondary"
                              className="cba-settings-secondary aria-busy:cursor-progress"
                              onClick={(event) =>
                                openDetail(item.id, event.currentTarget)
                              }
                            >
                              {st("管理插件")}
                            </Button>
                          </div>
                        ))
                      : [],
                  )}
                  {state?.items
                    .filter((item) => item.installed && item.skill)
                    .map((item) => (
                      <div
                        key={item.id}
                        className="cba-settings-card cba-settings-row"
                      >
                        <div className="cba-settings-row-copy">
                          <strong>{item.skill?.name}</strong>
                          <p>
                            {item.skill &&
                              builtinPluginSkillDescription(
                                item.skill,
                                item.id,
                                languageState().locale,
                              )}
                          </p>
                        </div>
                        <Button
                          type="button"
                          variant="secondary"
                          className="cba-settings-secondary aria-busy:cursor-progress"
                          onClick={(event) =>
                            openDetail(item.id, event.currentTarget)
                          }
                        >
                          {st("管理插件")}
                        </Button>
                      </div>
                    ))}
                </section>
              ))}
            {tab === "mcp" && (
              <McpSettingsPane
                projectId={projectId}
                sessionId={sessionId}
                onWriting={setChildBusy}
                onPlugin={openDetail}
              />
            )}
          </div>
        </>
      ) : (
        state &&
        (plugin.external ? (
          <ExternalDetails
            key={plugin.id + ":" + (projectId ?? "")}
            projectId={projectId}
            item={plugin.external}
            version={state.version}
            pending={pending}
            installed={plugin.installed}
            enabled={plugin.enabled}
            cleanupPending={plugin.cleanupPending}
            pluginStatus={plugin.status}
            updateAvailable={updateAvailable(plugin)}
            initialUninstall={initialUninstall}
            completion={message}
            problem={externalProblem}
            update={setState}
            restore={restorePlugin}
            checkUpdate={() => checkUpdate()}
            action={(kind) => change(plugin, kind)}
            back={closeDetail}
            onWorking={setChildBusy}
          />
        ) : (
          plugin.mcp && (
            <PluginDetails
              key={plugin.id}
              plugin={{ ...plugin, mcp: plugin.mcp }}
              version={state.version}
              pending={pending}
              checking={checking}
              action={(kind, options) => change(plugin, kind, options)}
              authorize={(client) => void startAuthorization(plugin, client)}
              cancelAuthorization={() => void cancelAuthorization()}
              disconnectAuthorization={() =>
                void change(plugin, "oauth_disconnect")
              }
              authorizationPhase={authorizationPhase}
              outcome={outcome?.pluginId === plugin.id ? outcome : undefined}
              initialUninstall={initialUninstall}
              check={() => change(plugin, "check")}
              back={closeDetail}
            />
          )
        ))
      )}
      {error && (
        <p className="cba-settings-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
