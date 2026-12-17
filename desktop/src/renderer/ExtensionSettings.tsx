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
} from "../shared";
import { languageState, useI18n } from "./i18n";
import { settingsText as st } from "./settings-locales";
import { Icon } from "./parts";
import { GuidedPluginSetup } from "./GuidedPluginSetup";
import { PluginStatusBadge as Badge } from "./PluginStatusBadge";
import { McpSettingsPane } from "./McpSettingsPane";
import { ProtectedKeyField } from "./ProtectedKeyField";
import { Skills } from "./SkillsPanel";
import { builtinPluginSkillDescription } from "./builtin-plugin-skill-copy";
import { InstallExternal, TransferPlugins } from "./ExternalPluginSettings";
import { ExternalDetails } from "./ExternalPluginDetails";
import "./extension-settings.css";

const tabs = [
  { id: "plugins", title: "插件" },
  { id: "skills", title: "技能" },
  { id: "mcp", title: "MCP 服务" },
] as const;
export type ExtensionTab = (typeof tabs)[number]["id"];
type Plugin = PluginSettings["items"][number];
type DetailAction = PluginAction | "probe_gh";

const authLabels = {
  optionalKey: "API Key 可选",
  requiredKey: "需要 PAT",
  oauth: "OAuth 授权",
  guidedCli: "本机 CLI",
  none: "外部插件",
} as const;
const ghLabels = {
  notChecked: "尚未检查",
  notInstalled: "未找到 gh CLI",
  notAuthenticated: "gh 尚未登录",
  authenticated: "gh 已登录",
  unavailable: "无法读取 gh 状态",
  networkDenied: "项目禁止联网，未检查 gh 状态",
} as const;

const catalogText = (copy: string, zh?: string) =>
  languageState().locale === "en" ? copy : (zh ?? copy);
const pluginCopy = (plugin: Plugin) =>
  catalogText(plugin.description, plugin.descriptionZh);

function PluginIcon({ name }: { name: string }) {
  return (
    <span className="clew-plugin-icon" aria-hidden="true">
      <svg
        viewBox="0 0 24 24"
        width="18"
        height="18"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        {name === "github" ? (
          <>
            <path d="M9 19c-4 1-4-2-5-2m10 4v-3a3 3 0 0 0-1-2c3-.3 5-1.4 5-5a4 4 0 0 0-1-3 4 4 0 0 0-.1-3s-1-.3-3 1a10 10 0 0 0-5 0C7 5 6 5 6 5a4 4 0 0 0 0 3 4 4 0 0 0-1 3c0 3.6 2.2 4.7 5 5a3 3 0 0 0-1 2v3" />
            <circle cx="12" cy="12" r="11" />
          </>
        ) : name === "notion" ? (
          <>
            <rect x="4" y="4" width="16" height="16" rx="2" />
            <path d="M9 16V8l6 8V8" />
          </>
        ) : name === "google-workspace" ? (
          <path d="M4 4h7v7H4zm9 0h7v7h-7zm-9 9h7v7H4zm9 0h7v7h-7z" />
        ) : name === "documentation" ||
          name === "book" ||
          name === "context7" ? (
          <path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20" />
        ) : (
          <path d="M9 7V3m6 4V3M6 7h12m-2 0v4a4 4 0 0 1-8 0V7m4 8v6" />
        )}
      </svg>
    </span>
  );
}

const pluginStates = {
  not_installed: "未安装",
  enabled: "已启用",
  connected: "已连接",
  ready: "已就绪",
  disabled: "已停用",
  error: "连接有问题",
  needs_setup: "待配置",
  auth_expired: "授权已失效",
} as const;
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
  return (
    <Badge
      text={
        value.cleanupPending || value.diagnostic === "plugin_cleanup_pending"
          ? "清理未完成"
          : pluginStates[value.status]
      }
      positive={["connected", "ready", "enabled"].includes(value.status)}
      warning={
        value.cleanupPending ||
        ["error", "needs_setup", "auth_expired"].includes(value.status)
      }
    />
  );
}

const networkDenied =
  "当前项目禁止联网。未发送测试请求。请开启项目的网络访问后重试。";
function checkMessage(plugin?: Plugin) {
  if (plugin?.guided) {
    if (plugin.diagnostic === "plugin_mcp_owner_conflict")
      return st("同名的手动 MCP 服务仍在使用。没有修改该服务。");
    if (plugin.diagnostic === "McpAccessDenied") return st(networkDenied);
    return ""; // The checklist projects the classified results in their own rows.
  }
  if (plugin?.mcpStatus === "connected") return st("连接测试通过。");
  if (plugin?.status === "needs_setup") return st("请先完成鉴权，再测试连接。");
  if (plugin?.status === "auth_expired") return st("授权已失效，请重新授权。");
  if (plugin?.diagnostic === "McpAccessDenied") return st(networkDenied);
  if (plugin?.diagnostic === "plugin_mcp_owner_conflict")
    return st("同名的手动 MCP 服务仍在使用。没有修改该服务。");
  return st("连接测试未通过。可重试或检查网络与 API Key。");
}

function messageFor(error: unknown, checking: boolean) {
  const code = error instanceof Error ? error.message : "";
  if (code.includes("McpAccessDenied")) return st(networkDenied);
  if (code.includes("version_conflict"))
    return st("共享配置已更改，已重新读取。请核对后再操作。");
  if (
    /credential_.*(?:unavailable|unsupported)|protected_credential/.test(code)
  )
    return st("本机受保护的凭证存储不可用。");
  if (/plugin_.*collision|mcp_server_exists/.test(code))
    return st("同名的手动 MCP 服务仍在使用。没有修改该服务。");
  return checking ? st("未能完成检查，请重试。") : st("未能保存更改，请重试。");
}

function PluginDetails({
  plugin,
  version,
  projectId,
  pending,
  checking,
  action,
  check,
  authorize,
  cancelAuthorization,
  disconnectAuthorization,
  authorizing,
  back,
}: {
  plugin: Plugin & { mcp: NonNullable<Plugin["mcp"]> };
  version: string;
  projectId?: string;
  pending: boolean;
  checking: boolean;
  action: (
    kind: DetailAction,
    options?: Record<string, PluginOptionValue>,
  ) => Promise<boolean>;
  check: () => Promise<boolean>;
  authorize: () => void;
  cancelAuthorization: () => void;
  disconnectAuthorization: () => void;
  authorizing: boolean;
  back: () => void;
}) {
  const api = window.clew;
  const required = plugin.authKind === "requiredKey";
  const credentialName = required ? "PAT" : "API Key";
  const oauth = plugin.authKind === "oauth";
  const guided = plugin.guided;
  const guidedEnabled = (service: "drive" | "gmail") =>
    plugin.options.some(
      (option) =>
        option.kind === "toggle" && option.id === service && option.value,
    );
  const enabledGuidedServices =
    Number(guidedEnabled("drive")) + Number(guidedEnabled("gmail"));
  const writeRows = {
    disabled: "服务未启用",
    readOnly: "仅允许读取",
    writable: "写入已就绪",
    recheck: "写入待检测",
    scopeInsufficient: "写入权限不足",
  } as const;
  const connected =
    (plugin.authorization === "authorized" ||
      (plugin.authorization === undefined && plugin.hasCredential)) &&
    plugin.status !== "auth_expired";
  const expired =
    plugin.authorization === "expired" || plugin.status === "auth_expired";
  const oauthUnavailable = plugin.authorization === "unavailable";
  const canStartOAuth =
    plugin.authorization === "signedOut" || plugin.authorization === "expired";
  const authTitle = authorizing
    ? "正在等待浏览器授权…"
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
  const [confirmUninstall, setConfirmUninstall] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => heading.current?.focus({ preventScroll: true }), []);
  const protectedAPI = useMemo(
    () => ({
      protectedKeyMount: (
        project: string | undefined,
        expected: string,
        _target: unknown,
        field: string,
        bounds: Parameters<typeof api.pluginProtectedKeyMount>[4],
      ) =>
        api.pluginProtectedKeyMount(
          project,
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

  return (
    <div className="clew-plugin-detail" data-testid="plugin-details">
      <div className="clew-plugin-detail-top">
        <button
          type="button"
          className="clew-plugin-back"
          onClick={back}
          disabled={pending}
        >
          <Icon n="back" size={15} />
          {st("返回扩展与插件")}
        </button>
        {guided && !plugin.installed && !plugin.cleanupPending && (
          <button
            type="button"
            className="cba-settings-primary"
            disabled={pending}
            onClick={() => void action("install")}
          >
            {st("安装插件")}
          </button>
        )}
        {(plugin.installed || plugin.cleanupPending) && (
          <button
            type="button"
            className="cba-settings-danger"
            onClick={() => setConfirmUninstall(true)}
            disabled={pending || confirmUninstall}
          >
            {st(plugin.cleanupPending ? "重试清理" : "卸载插件")}
          </button>
        )}
      </div>
      <header className="clew-plugin-heading">
        <PluginIcon name={plugin.icon} />
        <div>
          <div className="clew-plugin-title">
            <h2 tabIndex={-1} ref={heading}>
              {plugin.name}
            </h2>
            <Badge text={authLabels[plugin.authKind]} />
            <span className="clew-plugin-muted">v{plugin.version}</span>
          </div>
          <p className="cba-settings-row-description">{pluginCopy(plugin)}</p>
          <PluginBadge value={plugin} />
        </div>
      </header>

      {confirmUninstall && (
        <section
          className="clew-plugin-confirm"
          aria-label={st("确认卸载插件")}
        >
          <h3>{st("确认卸载插件")}</h3>
          <p>
            {st(
              guided
                ? "将移除插件及其托管能力。不会更改本机 CLI 的授权。"
                : "将移除插件、托管的 MCP 服务、配套技能和已保存的凭证。手动配置不受影响。",
            )}
          </p>
          <div className="clew-plugin-actions">
            <button
              type="button"
              className="cba-settings-secondary"
              disabled={pending}
              onClick={() => setConfirmUninstall(false)}
            >
              {st("取消")}
            </button>
            <button
              type="button"
              className="cba-settings-danger"
              disabled={pending}
              onClick={() => void action("uninstall")}
            >
              {st("确认卸载")}
            </button>
          </div>
        </section>
      )}

      {guided && (
        <GuidedPluginSetup
          plugin={plugin}
          setup={guided}
          projectId={projectId}
          pending={pending}
          checking={checking}
          onCheck={() => void check()}
        />
      )}

      <section className="cba-settings-area">
        <h3>{st("包含能力")}</h3>
        <div className="cba-settings-card cba-settings-group">
          <div className="cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">
                MCP · <code>{plugin.mcp.id}</code>
              </div>
              <p className="cba-settings-row-description clew-plugin-endpoint">
                {plugin.mcp.transport === "streamable_http"
                  ? "Streamable HTTP · " + plugin.mcp.endpoint
                  : st("本机命令行") + (guided ? " · " + guided.cli : "")}
              </p>
            </div>
            <Badge
              text={plugin.installed ? mcpStates[plugin.mcpStatus] : "未安装"}
              positive={["connected", "ready"].includes(plugin.mcpStatus)}
              warning={["error", "needs_setup", "auth_expired"].includes(
                plugin.mcpStatus,
              )}
            />
          </div>
          {plugin.skill && (
            <div className="cba-settings-row">
              <div className="cba-settings-row-copy">
                <div className="cba-settings-row-title">
                  Skill · <code>{"$" + plugin.skill.name}</code>
                </div>
                <p className="cba-settings-row-description">
                  {builtinPluginSkillDescription(
                    plugin.skill,
                    plugin.id,
                    languageState().locale,
                  )}
                </p>
              </div>
              <Badge
                text={skillStates[plugin.skillStatus]}
                positive={plugin.skillStatus === "mounted"}
                warning={plugin.skillStatus === "error"}
              />
            </div>
          )}
        </div>
        {plugin.diagnostic === "plugin_mcp_owner_conflict" && (
          <p className="cba-settings-footnote">
            {st("同名的手动 MCP 服务仍在使用。没有修改该服务。")}
          </p>
        )}
        {(plugin.cleanupPending ||
          plugin.diagnostic === "plugin_cleanup_pending") && (
          <p className="cba-settings-footnote">
            {st("清理未完成，可重新执行卸载。")}
          </p>
        )}
        {plugin.enabled &&
          ["error", "needs_setup", "auth_expired"].includes(plugin.mcpStatus) &&
          plugin.skillStatus === "mounted" && (
            <p className="cba-settings-footnote">
              {st(
                guided
                  ? "尚未完成本机设置，配套技能仍可使用。"
                  : "MCP 未连接，配套技能仍可使用。",
              )}
            </p>
          )}
      </section>

      {!oauth && !guided && (
        <section className="cba-settings-area" data-testid="plugin-key-section">
          <h3>{st(required ? "个人访问令牌（PAT）" : "API Key（可选）")}</h3>
          <div className="cba-settings-card cba-settings-group">
            <div className="cba-settings-row">
              <div className="cba-settings-row-copy">
                <div className="cba-settings-row-title">
                  {st(
                    plugin.hasCredential
                      ? required
                        ? "已保存 PAT"
                        : "已保存 API Key"
                      : required
                        ? "尚未配置 PAT"
                        : "使用匿名连接",
                  )}
                </div>
                <p className="cba-settings-row-description">
                  {st(
                    required
                      ? "建议使用细粒度 PAT，仅授予所需仓库与权限。PAT 会存入系统的受保护凭据库。"
                      : "不填也能连接。添加 API Key 可提高限额。",
                  )}
                </p>
              </div>
              {plugin.installed && !editingKey && (
                <div className="cba-settings-row-control">
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    disabled={pending}
                    onClick={() => setEditingKey(true)}
                  >
                    {st(plugin.hasCredential ? "更换" : "添加")}{" "}
                    {credentialName}
                  </button>
                  {plugin.hasCredential && (
                    <button
                      type="button"
                      className="clew-plugin-back"
                      disabled={pending}
                      onClick={() => void action("credential_clear")}
                    >
                      {st("移除")} {credentialName}
                    </button>
                  )}
                </div>
              )}
            </div>
            {editingKey && plugin.installed && (
              <form
                className="clew-plugin-key"
                onSubmit={(event) => void saveKey(event)}
              >
                <div className="clew-plugin-key-field">
                  <ProtectedKeyField
                    api={protectedAPI}
                    projectId={projectId}
                    version={version}
                    draft={{ serviceId: plugin.id }}
                    pat={required}
                    disabled={pending}
                    onChange={setHasDraft}
                  />
                </div>
                <div className="clew-plugin-actions">
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    disabled={pending}
                    onClick={() => {
                      setEditingKey(false);
                      setHasDraft(false);
                    }}
                  >
                    {st("取消")}
                  </button>
                  <button
                    type="submit"
                    className="cba-settings-primary"
                    disabled={!hasDraft || pending}
                  >
                    {st("保存")} {credentialName}
                  </button>
                </div>
              </form>
            )}
          </div>
        </section>
      )}

      {ghStatus && (
        <section className="cba-settings-area" data-testid="plugin-gh-section">
          <h3>{st("本机 gh CLI")}</h3>
          <div className="cba-settings-card cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">
                {st(ghLabels[ghStatus])}
              </div>
              <p className="cba-settings-row-description">
                {st("检查可能联网，不会登录或更改 gh 配置。")}
              </p>
            </div>
            <button
              type="button"
              className="cba-settings-secondary"
              disabled={pending || !plugin.installed}
              onClick={() => void action("probe_gh")}
            >
              {st("检查 gh 状态")}
            </button>
          </div>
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
                {st(
                  !projectId
                    ? "打开项目后可以授权。"
                    : "通过系统浏览器授权，可在此断开。",
                )}
              </p>
            </div>
            <div className="cba-settings-row-control">
              {authorizing ? (
                <button
                  type="button"
                  className="cba-settings-secondary"
                  onClick={cancelAuthorization}
                >
                  {st("取消授权")}
                </button>
              ) : (
                <>
                  {!connected && (
                    <button
                      type="button"
                      className="cba-settings-secondary"
                      disabled={
                        pending ||
                        !projectId ||
                        !plugin.installed ||
                        !plugin.enabled ||
                        !canStartOAuth
                      }
                      onClick={authorize}
                    >
                      {st(expired ? "重新连接" : "登录并授权")}
                    </button>
                  )}
                  {(connected || expired) && (
                    <button
                      type="button"
                      className="cba-settings-secondary"
                      disabled={pending}
                      onClick={disconnectAuthorization}
                    >
                      {st("断开授权")}
                    </button>
                  )}
                </>
              )}
            </div>
          </div>
        </section>
      )}

      {plugin.options.length > 0 && (
        <section
          className="cba-settings-area"
          data-testid="plugin-option-section"
        >
          <h3>{st("插件选项")}</h3>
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
              const serviceOff =
                !!guided && !!service && !guidedEnabled(service);
              const lastService =
                !!guided &&
                (option.id === "drive" || option.id === "gmail") &&
                option.value === true &&
                enabledGuidedServices < 2;
              return option.kind === "toggle" ? (
                <div
                  className="cba-settings-row"
                  key={option.id}
                  data-testid={
                    guided ? "guided-option-" + option.id : undefined
                  }
                >
                  <div className="cba-settings-row-copy">
                    <div className="cba-settings-row-title">
                      {catalogText(option.label, option.labelZh)}
                    </div>
                    {option.description && (
                      <p className="cba-settings-row-description">
                        {catalogText(option.description, option.descriptionZh)}
                      </p>
                    )}
                  </div>
                  <div className="cba-settings-row-control">
                    {writeState &&
                      writeState !== "disabled" &&
                      writeState !== "readOnly" && (
                        <span role="status">
                          <Badge
                            text={writeRows[writeState]}
                            positive={writeState === "writable"}
                            warning={writeState === "scopeInsufficient"}
                          />
                        </span>
                      )}
                    <input
                      type="checkbox"
                      role="switch"
                      className="cba-settings-switch"
                      aria-label={catalogText(option.label, option.labelZh)}
                      checked={option.value}
                      disabled={
                        pending ||
                        !plugin.installed ||
                        lastService ||
                        serviceOff
                      }
                      title={
                        lastService
                          ? st("至少保留一项服务。")
                          : serviceOff
                            ? st("先启用对应服务。")
                            : undefined
                      }
                      onChange={(event) =>
                        void action("set_options", {
                          [option.id]: event.currentTarget.checked,
                        })
                      }
                    />
                  </div>
                </div>
              ) : (
                <fieldset
                  className="clew-plugin-option"
                  key={option.id}
                  disabled={pending || !plugin.installed}
                >
                  <legend>{catalogText(option.label, option.labelZh)}</legend>
                  {option.description && (
                    <p className="cba-settings-row-description">
                      {catalogText(option.description, option.descriptionZh)}
                    </p>
                  )}
                  <div className="clew-plugin-option-choices">
                    {option.choices.map((choice) => (
                      <label key={choice.id}>
                        <input
                          type="checkbox"
                          checked={option.value.includes(choice.id)}
                          onChange={(event) =>
                            void action("set_options", {
                              [option.id]: event.currentTarget.checked
                                ? [...option.value, choice.id]
                                : option.value.filter((id) => id !== choice.id),
                            })
                          }
                        />
                        {catalogText(choice.label, choice.labelZh)}
                      </label>
                    ))}
                  </div>
                </fieldset>
              );
            })}
          </div>
          {guided && (
            <p className="cba-settings-footnote">
              {st(
                "Clew 默认仅允许读取。可按需打开写入开关；写入仍遵循当前会话的权限模式。",
              )}
            </p>
          )}
        </section>
      )}

      <section className="cba-settings-area">
        <h3>{st("允许的工具")}</h3>
        <div className="cba-settings-card clew-plugin-tools">
          <ul>
            {plugin.mcp.enabledTools.map((tool) => (
              <li key={tool}>
                <code>{tool}</code>
              </li>
            ))}
          </ul>
        </div>
      </section>

      {plugin.enabled && !projectId && !guided && (
        <p className="cba-settings-footnote">
          {st("打开一个项目后可以测试连接。")}
        </p>
      )}
      <div className="clew-plugin-footer">
        {plugin.enabled && !guided && (
          <button
            type="button"
            className="cba-settings-secondary"
            disabled={pending || !projectId}
            onClick={() => void check()}
          >
            {st("测试连接")}
          </button>
        )}
        {(plugin.cleanupPending || guided) &&
        !plugin.installed ? null : !plugin.installed ? (
          <button
            type="button"
            className="cba-settings-primary"
            disabled={pending}
            onClick={() => void action("install")}
          >
            {st(plugin.authKind === "optionalKey" ? "安装并启用" : "安装插件")}
          </button>
        ) : (
          <button
            type="button"
            className={
              plugin.enabled ? "cba-settings-secondary" : "cba-settings-primary"
            }
            disabled={pending}
            onClick={() => void action(plugin.enabled ? "disable" : "enable")}
          >
            {st(plugin.enabled ? "停用插件" : "启用插件")}
          </button>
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
  const selected = useRef<string | undefined>(undefined);
  const [state, setState] = useState<PluginSettings>();
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const [loading, setLoading] = useState(true);
  const [pending, setPending] = useState(false);
  const [checking, setChecking] = useState(false);
  const [authorizing, setAuthorizing] = useState(false);
  const oauthAttempt = useRef<{ id: string; cancelled: boolean } | undefined>(
    undefined,
  );
  const [gh, setGh] = useState<Record<string, PluginGhStatus>>({});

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
  const [workflow, setWorkflow] = useState<"install" | "import" | "export">();
  const [externalPreview, setExternalPreview] =
    useState<ExternalInstallPreview>();
  const [portablePreview, setPortablePreview] = useState<PluginImportPreview>();

  useEffect(() => {
    let active = true;
    void api
      .pluginsSettings(projectId)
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
  }, [api, projectId, retry]);

  useEffect(() => {
    writing.current(pending || childBusy);
    return () => writing.current(false);
  }, [pending, childBusy]);

  const selectedPlugin = state?.items.find((item) => item.id === selectedId);
  const plugin =
    selectedPlugin && gh[selectedPlugin.id]
      ? { ...selectedPlugin, ghStatus: gh[selectedPlugin.id] }
      : selectedPlugin;
  function openDetail(id: string, origin?: HTMLElement) {
    if (busy.current || childBusy) return;
    source.current = origin?.dataset.testid;
    normalScroll.current =
      pane.current?.closest(".cba-settings-main")?.scrollTop ?? 0;
    selected.current = id;
    setSelectedId(id);
    setError("");
    setMessage("");
  }
  function closeDetail() {
    if (busy.current || childBusy) return;
    selected.current = undefined;
    restoring.current = true;
    setSelectedId(undefined);
    setWorkflow(undefined);
    setExternalPreview(undefined);
    setPortablePreview(undefined);
    setMessage("");
    setError("");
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
    next: "install" | "import" | "export",
    origin: HTMLElement,
  ) {
    if (busy.current || childBusy) return;
    source.current = origin.dataset.testid;
    normalScroll.current =
      pane.current?.closest(".cba-settings-main")?.scrollTop ?? 0;
    setSelectedId(undefined);
    selected.current = undefined;
    setWorkflow(next);
    setExternalPreview(undefined);
    setPortablePreview(undefined);
    setError("");
    setMessage("");
  }

  function externalProblem(problem: unknown) {
    const code = problem instanceof Error ? problem.message : "";
    if (code.includes("confirmation_cancelled")) return;
    if (code.includes("version_conflict")) {
      setExternalPreview(undefined);
      setPortablePreview(undefined);
      void api.pluginsSettings(projectId).then(setState, () => {});
      setError(messageFor(problem, false));
      return;
    }
    const copy: [RegExp, string][] = [
      [
        /McpAccessDenied|mcp_access_denied|network_denied|network_disabled/i,
        "当前项目禁止联网。未发出请求。",
      ],
      [/plugin_review_expired/, "此预览已过期，请重新读取。"],
      [/plugin_export_exists/, "文件已存在。请另选一个文件名。"],
      [/plugin_import_too_large/, "JSON 文件超过允许大小。"],
      [/mcp_project_required/, "打开一个项目后可以连接外部 MCP 服务。"],
      [
        /owner_conflict|collision|mcp_server_exists/,
        "插件或服务的标识冲突。未覆盖现有设置。",
      ],
      [
        /invalid|unsupported|digest|manifest|source_changed/,
        "无法使用此文件或插件来源。请核对格式与锁定版本。",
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
    if (kind !== "local" && !projectId) {
      setError(st("打开一个项目后可以连接外部 MCP 服务。"));
      return;
    }
    setExternalPreview(undefined);
    void runExternal(
      () =>
        api.pluginsExternalPreview(
          projectId,
          state!.version,
          kind,
          kind === "local" ? undefined : url,
        ),
      (result) => {
        if (result) setExternalPreview(result);
      },
    );
  }

  function pickPortable() {
    void runExternal(
      () => api.pluginsPortablePreview(projectId, state!.version),
      (result) => {
        if (result) setPortablePreview(result);
      },
    );
  }

  function restorePlugin() {
    const origin = plugin?.external?.source;
    if (!origin) return;
    setWorkflow("install");
    setExternalPreview(undefined);
    if (origin.kind === "local") inspect("local");
    else
      inspect(
        "github",
        origin.repository.replace(/\/$/, "") + "/tree/" + origin.commit,
      );
  }

  async function change(
    item: Plugin,
    kind: DetailAction | "check",
    options?: Record<string, PluginOptionValue>,
  ) {
    if (busy.current || !state || (kind === "check" && !projectId))
      return false;
    busy.current = true;
    setPending(true);
    setChecking(kind === "check");
    setError("");
    setMessage("");
    try {
      if (kind === "probe_gh") {
        const result = await api.pluginsGhStatus(
          projectId,
          state.version,
          item.id,
        );
        setGh((previous) => ({ ...previous, [item.id]: result.status }));
        return true;
      }
      const next =
        kind === "check"
          ? await api.pluginsCheck(projectId!, state.version, item.id)
          : options
            ? await api.pluginsWrite(
                projectId,
                state.version,
                item.id,
                kind,
                options,
              )
            : await api.pluginsWrite(projectId, state.version, item.id, kind);
      setState(next);
      const result = next.items.find((e) => e.id === item.id);
      if (kind === "uninstall" && result?.cleanupPending) {
        setError(st("清理未完成，可重新执行卸载。"));
        return false;
      }
      if (kind === "uninstall" && selected.current === item.id) {
        busy.current = false;
        closeDetail();
      }
      if (kind === "check") {
        setMessage(checkMessage(result));
      } else {
        setMessage(
          st(
            {
              install: "插件已安装并启用。",
              enable: "插件已启用。",
              disable: item.guided
                ? "插件已停用。本机 CLI 的授权未更改。"
                : "插件已停用。保存的凭证已保留。",
              uninstall: "插件已卸载。",
              credential_save:
                item.authKind === "requiredKey"
                  ? "PAT 已保存。"
                  : "API Key 已保存。",
              credential_clear:
                item.authKind === "optionalKey"
                  ? "已移除 API Key，将使用匿名连接。"
                  : "已移除 PAT。",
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
        const actual = await api.pluginsSettings(projectId).catch(() => null);
        if (actual) setState(actual);
      }
      setError(messageFor(problem, kind === "check"));
      return false;
    } finally {
      busy.current = false;
      setPending(false);
      setChecking(false);
    }
  }

  async function startAuthorization(item: Plugin) {
    if (!state || !projectId || busy.current) return;
    const attempt = { id: crypto.randomUUID(), cancelled: false };
    oauthAttempt.current = attempt;
    busy.current = true;
    setPending(true);
    setAuthorizing(true);
    setError("");
    setMessage("");
    try {
      const next = await api.pluginsOAuthStart(
        projectId,
        state.version,
        item.id,
        attempt.id,
      );
      if (attempt.cancelled) return;
      setState(next);
      const actual = next.items.find((row) => row.id === item.id);
      if (actual?.authorization === "authorized" || actual?.hasCredential)
        setMessage(st("已完成授权。"));
      else setError(st("未能完成授权，请重试。"));
    } catch (problem) {
      if (
        attempt.cancelled ||
        (problem instanceof Error &&
          /(?:confirmation|oauth)_cancelled/.test(problem.message))
      )
        setMessage(st("已取消授权。"));
      else if (
        problem instanceof Error &&
        problem.message.includes("version_conflict")
      ) {
        const next = await api.pluginsSettings(projectId).catch(() => null);
        if (next) setState(next);
        setError(messageFor(problem, false));
      } else setError(st("未能完成授权，请重试。"));
    } finally {
      oauthAttempt.current = undefined;
      busy.current = false;
      setPending(false);
      setAuthorizing(false);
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
      setError(st("未能取消授权。"));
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

  const visible = (state?.items ?? []).filter((item) => {
    const needle = query.trim().toLocaleLowerCase();
    return (
      (!installedOnly || item.installed) &&
      (!needle ||
        [
          item.name,
          item.description,
          pluginCopy(item),
          item.mcp?.id ?? "",
          ...(item.external?.services.map((service) => service.id) ?? []),
        ].some((value) => value.toLocaleLowerCase().includes(needle)))
    );
  });
  const installed = visible.filter(
    (item) => item.installed || (item.external && item.cleanupPending),
  );

  return (
    <div
      ref={pane}
      className="clew-extension-settings"
      data-testid="extension-settings"
    >
      {workflow && state ? (
        workflow === "install" ? (
          <InstallExternal
            preview={externalPreview}
            pending={pending}
            back={closeDetail}
            inspect={inspect}
            choose={(entry) => {
              if (!externalPreview) return;
              void runExternal(
                () =>
                  api.pluginsExternalChoose(
                    projectId,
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
                  api.pluginsExternalInstall(projectId, externalPreview.ticket),
                (next) => {
                  if (!next) return;
                  setState(next);
                  setWorkflow(undefined);
                  setExternalPreview(undefined);
                  const id = externalPreview.package.id;
                  if (next.items.some((item) => item.id === id)) openDetail(id);
                  setMessage(st("插件已安装。"));
                },
              );
            }}
          />
        ) : (
          <TransferPlugins
            key={workflow}
            mode={workflow}
            preview={portablePreview}
            pending={pending}
            back={closeDetail}
            choose={pickPortable}
            apply={() => {
              if (!portablePreview) return;
              void runExternal(
                () =>
                  api.pluginsPortableImport(projectId, portablePreview.ticket),
                (next) => {
                  if (!next) return;
                  setState(next);
                  closeDetail();
                  setMessage(st("插件期望状态已导入。"));
                },
              );
            }}
            save={() =>
              void runExternal(
                () => api.pluginsPortableExport(projectId, state.version),
                (saved) => {
                  if (saved) setMessage(st("期望状态已保存为 JSON。"));
                },
              )
            }
          />
        )
      ) : !plugin ? (
        <>
          <header className="cba-settings-heading">
            <h2>{st("扩展与插件")}</h2>
            <p>{st("管理本机插件、技能和 MCP 服务。")}</p>
          </header>
          <div
            className="clew-extension-tabs"
            role="tablist"
            aria-label={st("扩展与插件")}
          >
            {tabs.map((item, index) => (
              <button
                type="button"
                role="tab"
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
              </button>
            ))}
          </div>
          <div
            role="tabpanel"
            id={uid + "-panel"}
            aria-labelledby={uid + "-" + tab}
          >
            {tab === "plugins" && (
              <>
                <div className="clew-plugin-toolbar">
                  <label className="search-box">
                    <Icon n="search" size={15} />
                    <input
                      aria-label={st("搜索插件")}
                      placeholder={st("搜索插件名称或能力…")}
                      value={query}
                      onChange={(event) => setQuery(event.target.value)}
                    />
                  </label>
                  <div
                    aria-label={st("筛选插件")}
                    className="clew-plugin-filters"
                  >
                    <button
                      type="button"
                      aria-pressed={!installedOnly}
                      onClick={() => setInstalledOnly(false)}
                    >
                      {st("全部")}
                    </button>
                    <button
                      type="button"
                      aria-pressed={installedOnly}
                      onClick={() => setInstalledOnly(true)}
                    >
                      {st("已安装")}
                    </button>
                  </div>
                </div>
                {loading ? (
                  <p role="status" className="cba-settings-footnote">
                    {st("正在读取插件目录…")}
                  </p>
                ) : !state ? (
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    onClick={() => {
                      setError("");
                      setLoading(true);
                      setRetry((n) => n + 1);
                    }}
                  >
                    {st("重试")}
                  </button>
                ) : (
                  <>
                    <div className="clew-plugin-external-panes">
                      {(
                        [
                          ["install", "安装外部插件"],
                          ["export", "导出期望状态"],
                          ["import", "导入期望状态"],
                        ] as const
                      ).map(([kind, label]) => (
                        <button
                          key={kind}
                          type="button"
                          className="cba-settings-secondary"
                          disabled={pending}
                          data-testid={"plugin-workflow-" + kind}
                          onClick={(event) =>
                            openWorkflow(kind, event.currentTarget)
                          }
                        >
                          {st(label)}
                        </button>
                      ))}
                    </div>
                    {installed.length > 0 && (
                      <section className="cba-settings-area">
                        <h3>{st("已安装")}</h3>
                        <div className="cba-settings-card cba-settings-group">
                          {installed.map((item) => (
                            <div
                              className="cba-settings-row clew-plugin-row"
                              key={item.id}
                            >
                              <button
                                type="button"
                                className="clew-plugin-item"
                                disabled={pending}
                                onClick={(event) =>
                                  openDetail(item.id, event.currentTarget)
                                }
                              >
                                <PluginIcon name={item.icon} />
                                <span className="clew-plugin-copy">
                                  <span className="clew-plugin-title">
                                    <strong>{item.name}</strong>
                                    <PluginBadge value={item} />
                                    <Badge
                                      text={st(authLabels[item.authKind])}
                                    />
                                  </span>
                                  <span className="cba-settings-row-description">
                                    {pluginCopy(item)}
                                  </span>
                                </span>
                              </button>
                              <div className="cba-settings-row-control">
                                <button
                                  type="button"
                                  className="cba-settings-secondary"
                                  disabled={pending}
                                  onClick={(event) =>
                                    openDetail(item.id, event.currentTarget)
                                  }
                                >
                                  {st("配置")}
                                </button>
                                <input
                                  type="checkbox"
                                  role="switch"
                                  className="cba-settings-switch"
                                  aria-label={st("启用 ") + item.name}
                                  checked={item.enabled}
                                  disabled={pending}
                                  onChange={() =>
                                    void change(
                                      item,
                                      item.enabled ? "disable" : "enable",
                                    )
                                  }
                                />
                              </div>
                            </div>
                          ))}
                        </div>
                      </section>
                    )}
                    {!installedOnly && (
                      <section className="cba-settings-area">
                        <h3>{st("内置目录")}</h3>
                        <div className="clew-plugin-catalog">
                          {visible
                            .filter((item) => !item.external)
                            .map((item) => (
                              <button
                                type="button"
                                className="cba-settings-card clew-plugin-catalog-card"
                                data-testid={"plugin-catalog-" + item.id}
                                key={item.id}
                                disabled={pending}
                                onClick={(event) =>
                                  openDetail(item.id, event.currentTarget)
                                }
                              >
                                <span className="clew-plugin-card-ident">
                                  <PluginIcon name={item.icon} />
                                  <span>
                                    <strong>{item.name}</strong>
                                    <small>
                                      {item.skill ? "1 MCP · 1 Skill" : "1 MCP"}
                                    </small>
                                  </span>
                                  <span className="clew-plugin-card-action">
                                    {item.cleanupPending || item.installed ? (
                                      <PluginBadge value={item} />
                                    ) : (
                                      st("安装")
                                    )}
                                  </span>
                                </span>
                                <span className="cba-settings-row-description">
                                  {pluginCopy(item)}
                                </span>
                                <span className="clew-plugin-card-foot">
                                  <Badge text={st(authLabels[item.authKind])} />
                                  <span>v{item.version}</span>
                                </span>
                              </button>
                            ))}
                        </div>
                      </section>
                    )}
                    {!visible.length && (
                      <p className="cba-settings-footnote">
                        {st("没有匹配的插件。")}
                      </p>
                    )}
                  </>
                )}
              </>
            )}
            {tab === "skills" &&
              (projectId ? (
                <Skills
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
                            <button
                              type="button"
                              className="cba-settings-secondary"
                              onClick={(event) =>
                                openDetail(item.id, event.currentTarget)
                              }
                            >
                              {st("管理插件")}
                            </button>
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
                        <button
                          type="button"
                          className="cba-settings-secondary"
                          onClick={(event) =>
                            openDetail(item.id, event.currentTarget)
                          }
                        >
                          {st("管理插件")}
                        </button>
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
            key={plugin.id}
            item={plugin.external}
            version={state.version}
            projectId={projectId}
            pending={pending}
            installed={plugin.installed}
            enabled={plugin.enabled}
            cleanupPending={plugin.cleanupPending}
            pluginStatus={plugin.status}
            problem={externalProblem}
            update={setState}
            restore={restorePlugin}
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
              projectId={projectId}
              pending={pending}
              checking={checking}
              action={(kind, options) => change(plugin, kind, options)}
              authorize={() => void startAuthorization(plugin)}
              cancelAuthorization={() => void cancelAuthorization()}
              disconnectAuthorization={() =>
                void change(plugin, "oauth_disconnect")
              }
              authorizing={authorizing}
              check={() => change(plugin, "check")}
              back={closeDetail}
            />
          )
        ))
      )}
      {pending && (
        <p className="cba-settings-footnote" role="status">
          {st("正在处理…")}
        </p>
      )}
      {error && (
        <p className="cba-settings-error" role="alert">
          {error}
        </p>
      )}
      {message && (
        <p className="cba-settings-footnote" role="status">
          {message}
        </p>
      )}
    </div>
  );
}
