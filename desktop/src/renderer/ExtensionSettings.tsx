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
import type { PluginAction, PluginSettings } from "../shared";
import { useI18n } from "./i18n";
import { settingsText as st } from "./settings-locales";
import { Icon } from "./parts";
import { McpSettingsPane } from "./McpSettingsPane";
import { ProtectedKeyField } from "./ProtectedKeyField";
import { Skills } from "./SkillsPanel";
import "./extension-settings.css";

const tabs = [
  { id: "plugins", title: "插件" },
  { id: "skills", title: "技能" },
  { id: "mcp", title: "MCP 服务" },
] as const;
export type ExtensionTab = (typeof tabs)[number]["id"];
type Plugin = PluginSettings["items"][number];

const builtinCopy = new Map([
  [
    "Up-to-date documentation and code examples for libraries and frameworks.",
    "提供库和框架的最新文档与代码示例。",
  ],
  [
    "Verify current library APIs, framework behavior and code examples against versioned documentation before making changes.",
    "修改前按对应版本的文档核对库 API、框架行为与代码示例。",
  ],
]);
const catalogCopy = (copy: string) => st(builtinCopy.get(copy) ?? copy);
function PluginIcon() {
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
        <path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20" />
      </svg>
    </span>
  );
}

const pluginStates = {
  not_installed: "未安装",
  enabled: "已启用",
  connected: "已连接",
  disabled: "已停用",
  error: "连接有问题",
} as const;
const mcpStates = {
  unavailable: "不可用",
  not_checked: "尚未测试",
  connected: "已连接",
  error: "连接失败",
  disabled: "已停用",
} as const;
const skillStates = {
  mounted: "已加载",
  disabled: "已停用",
  not_installed: "未安装",
  error: "加载失败",
} as const;

function Badge({
  text,
  positive,
  warning,
}: {
  text: string;
  positive?: boolean;
  warning?: boolean;
}) {
  return (
    <span
      className={
        "clew-plugin-badge" +
        (positive ? " positive" : warning ? " warning" : "")
      }
    >
      {st(text)}
    </span>
  );
}

function PluginBadge({ value }: { value: Plugin }) {
  return (
    <Badge
      text={
        value.diagnostic === "plugin_cleanup_pending"
          ? "清理未完成"
          : pluginStates[value.status]
      }
      positive={value.status === "connected" || value.status === "enabled"}
      warning={value.status === "error"}
    />
  );
}

const networkDenied =
  "当前项目禁止联网。未发送测试请求。请开启项目的网络访问后重试。";
function checkMessage(plugin?: Plugin) {
  if (plugin?.mcpStatus === "connected") return st("连接测试通过。");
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
  action,
  check,
  back,
}: {
  plugin: Plugin;
  version: string;
  projectId?: string;
  pending: boolean;
  action: (kind: PluginAction) => Promise<boolean>;
  check: () => Promise<boolean>;
  back: () => void;
}) {
  const api = window.clew;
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
        {plugin.installed && (
          <button
            type="button"
            className="cba-settings-danger"
            onClick={() => setConfirmUninstall(true)}
            disabled={pending || confirmUninstall}
          >
            {st("卸载插件")}
          </button>
        )}
      </div>
      <header className="clew-plugin-heading">
        <PluginIcon />
        <div>
          <div className="clew-plugin-title">
            <h2 tabIndex={-1} ref={heading}>
              {plugin.name}
            </h2>
            <Badge text="无需 API Key" />
            <span className="clew-plugin-muted">v{plugin.version}</span>
          </div>
          <p className="cba-settings-row-description">
            {catalogCopy(plugin.description)}
          </p>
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
              "将移除插件、托管的 MCP 服务、配套技能和已保存的凭证。手动配置不受影响。",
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

      <section className="cba-settings-area">
        <h3>{st("包含能力")}</h3>
        <div className="cba-settings-card cba-settings-group">
          <div className="cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">
                MCP · <code>{plugin.mcp.id}</code>
              </div>
              <p className="cba-settings-row-description clew-plugin-endpoint">
                Streamable HTTP · {plugin.mcp.endpoint}
              </p>
            </div>
            <Badge
              text={plugin.installed ? mcpStates[plugin.mcpStatus] : "未安装"}
              positive={plugin.mcpStatus === "connected"}
              warning={plugin.mcpStatus === "error"}
            />
          </div>
          <div className="cba-settings-row">
            <div className="cba-settings-row-copy">
              <div className="cba-settings-row-title">
                Skill · <code>{"$" + plugin.skill.name}</code>
              </div>
              <p className="cba-settings-row-description">
                {catalogCopy(plugin.skill.description)}
              </p>
            </div>
            <Badge
              text={skillStates[plugin.skillStatus]}
              positive={plugin.skillStatus === "mounted"}
              warning={plugin.skillStatus === "error"}
            />
          </div>
        </div>
        {plugin.diagnostic === "plugin_mcp_owner_conflict" && (
          <p className="cba-settings-footnote">
            {st("同名的手动 MCP 服务仍在使用。没有修改该服务。")}
          </p>
        )}
        {plugin.diagnostic === "plugin_cleanup_pending" && (
          <p className="cba-settings-footnote">
            {st("清理未完成，可重新执行卸载。")}
          </p>
        )}
        {plugin.enabled &&
          plugin.mcpStatus === "error" &&
          plugin.skillStatus === "mounted" && (
            <p className="cba-settings-footnote">
              {st("MCP 未连接，配套技能仍可使用。")}
            </p>
          )}
      </section>

      <section className="cba-settings-area">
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
                <button
                  type="button"
                  className="cba-settings-secondary"
                  disabled={pending}
                  onClick={() => setEditingKey(true)}
                >
                  {st(plugin.hasCredential ? "更换 API Key" : "添加 API Key")}
                </button>
                {plugin.hasCredential && (
                  <button
                    type="button"
                    className="clew-plugin-back"
                    disabled={pending}
                    onClick={() => void action("credential_clear")}
                  >
                    {st("移除 Key")}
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
                  {st("保存 API Key")}
                </button>
              </div>
            </form>
          )}
        </div>
      </section>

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

      {plugin.enabled && !projectId && (
        <p className="cba-settings-footnote">
          {st("打开一个项目后可以测试连接。")}
        </p>
      )}
      <div className="clew-plugin-footer">
        {plugin.enabled && (
          <button
            type="button"
            className="cba-settings-secondary"
            disabled={pending || !projectId}
            onClick={() => void check()}
          >
            {st("测试连接")}
          </button>
        )}
        {!plugin.installed ? (
          <button
            type="button"
            className="cba-settings-primary"
            disabled={pending}
            onClick={() => void action("install")}
          >
            {st("安装并启用")}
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

  const plugin = state?.items.find((item) => item.id === selectedId);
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
    if (busy.current) return;
    selected.current = undefined;
    restoring.current = true;
    setSelectedId(undefined);
    setMessage("");
    setError("");
  }
  useLayoutEffect(() => {
    const scroll = pane.current?.closest(".cba-settings-main");
    if (selectedId) {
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
  }, [selectedId, tab]);
  useEffect(() => {
    if (!selectedId) return;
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
  }, [selectedId]);

  async function change(item: Plugin, kind: PluginAction | "check") {
    if (busy.current || !state || (kind === "check" && !projectId))
      return false;
    busy.current = true;
    setPending(true);
    setError("");
    setMessage("");
    try {
      const next =
        kind === "check"
          ? await api.pluginsCheck(projectId!, state.version, item.id)
          : await api.pluginsWrite(projectId, state.version, item.id, kind);
      setState(next);
      if (kind === "uninstall" && selected.current === item.id) {
        busy.current = false;
        closeDetail();
      }
      const result = next.items.find((e) => e.id === item.id);
      if (kind === "check") {
        setMessage(checkMessage(result));
      } else {
        setMessage(
          st(
            {
              install: "插件已安装并启用。",
              enable: "插件已启用。",
              disable: "插件已停用。保存的凭证已保留。",
              uninstall: "插件已卸载。",
              credential_save: "API Key 已保存。",
              credential_clear: "已移除 API Key，将使用匿名连接。",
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
          catalogCopy(item.description),
          item.mcp.id,
        ].some((value) => value.toLocaleLowerCase().includes(needle)))
    );
  });
  const installed = visible.filter((item) => item.installed);

  return (
    <div
      ref={pane}
      className="clew-extension-settings"
      data-testid="extension-settings"
    >
      {!plugin ? (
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
                                <PluginIcon />
                                <span className="clew-plugin-copy">
                                  <span className="clew-plugin-title">
                                    <strong>{item.name}</strong>
                                    <PluginBadge value={item} />
                                  </span>
                                  <span className="cba-settings-row-description">
                                    {catalogCopy(item.description)}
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
                          {visible.map((item) => (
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
                                <PluginIcon />
                                <span>
                                  <strong>{item.name}</strong>
                                  <small>1 MCP · 1 Skill</small>
                                </span>
                                <span className="clew-plugin-card-action">
                                  {st(item.installed ? "已安装" : "安装")}
                                </span>
                              </span>
                              <span className="cba-settings-row-description">
                                {catalogCopy(item.description)}
                              </span>
                              <span className="clew-plugin-card-foot">
                                <Badge text="无需 API Key" />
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
                  {state?.items
                    .filter((item) => item.installed)
                    .map((item) => (
                      <div
                        key={item.id}
                        className="cba-settings-card cba-settings-row"
                      >
                        <div className="cba-settings-row-copy">
                          <strong>{item.skill.name}</strong>
                          <p>{catalogCopy(item.skill.description)}</p>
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
        state && (
          <PluginDetails
            key={plugin.id}
            plugin={plugin}
            version={state.version}
            projectId={projectId}
            pending={pending}
            action={(kind) => change(plugin, kind)}
            check={() => change(plugin, "check")}
            back={closeDetail}
          />
        )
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
