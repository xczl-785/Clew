import { useEffect, useMemo, useState } from "react";
import {
  ProtectedKeyField,
  type ProtectedKeyFieldAPI,
} from "./ProtectedKeyField";
import { PluginStatusBadge as Badge } from "./PluginStatusBadge";
import { settingsText as st } from "./settings-locales";
import { pluginNetworkFailure } from "./plugin-ux-surface";
import {
  ExternalPane,
  PackageFacts,
  ExternalPolicyNotice,
  isExternalPolicyDenied,
} from "./ExternalPluginSettings";
import type {
  ExternalPackage as PackageInfo,
  ExternalProbe,
  PluginSettings,
} from "../shared";

export function ExternalDetails({
  item,
  pending,
  projectId,
  version,
  back,
  action,
  restore,
  problem,
  pluginStatus,
  initialUninstall = false,
  installed,
  enabled,
  cleanupPending,
  update,
  onWorking,
  openPolicy,
  policyDenied,
  completion,
}: {
  item: PackageInfo;
  pending: boolean;
  projectId?: string;
  version: string;
  pluginStatus: string;
  initialUninstall?: boolean;
  openPolicy?: () => void;
  policyDenied?: boolean;
  completion?: string;
  installed: boolean;
  enabled: boolean;
  cleanupPending?: boolean;
  back: () => void;
  action: (action: "enable" | "disable" | "uninstall") => Promise<boolean>;
  restore: () => void;
  update: (state: PluginSettings) => void;
  onWorking: (working: boolean) => void;
  problem: (error: unknown) => void;
}) {
  const [remove, setRemove] = useState(initialUninstall);
  const [working, setWorking] = useState(false);
  const [busyId, setBusyId] = useState("");
  const [busyOperation, setBusyOperation] = useState<"probe" | "save">();
  const [probes, setProbes] = useState<Record<string, ExternalProbe>>({});
  const [selections, setSelections] = useState<Record<string, string[]>>({});
  const [notice, setNotice] = useState("");
  const [noticeId, setNoticeId] = useState("");
  const [policyId, setPolicyId] = useState("");
  const packageMissing =
    installed &&
    (item.packageReady === false ||
      (item.packageReady == null && pluginStatus === "needs_setup"));
  const [credentialService, setCredentialService] = useState<string>();
  const [editingKey, setEditingKey] = useState<string>();
  const [hasKey, setHasKey] = useState(false);
  const [oauthTicket, setOAuthTicket] = useState<{
    id: string;
    server: string;
  }>();
  const protectedAPI = useMemo<ProtectedKeyFieldAPI>(
    () => ({
      ...window.clew,
      protectedKeyMount: (project, revision, _draft, field, bounds) => {
        if (!editingKey) return Promise.reject(Error("invalid_plugin_request"));
        return window.clew.pluginsExternalKeyMount(
          project,
          revision,
          item.id,
          editingKey,
          field,
          bounds,
        );
      },
    }),
    [editingKey, item.id],
  );

  // Selection drafts are observations at exactly one config revision.
  useEffect(() => {
    setProbes({});
    setSelections({});
    setEditingKey(undefined);
    setHasKey(false);
  }, [version]);
  const operating = pending || working;
  async function probe(server: PackageInfo["services"][number]) {
    if (!projectId || operating) return;
    setWorking(true);
    onWorking(true);
    setBusyId(server.id);
    setBusyOperation("probe");
    setNoticeId(server.id);
    setPolicyId("");
    setNotice("");
    try {
      const result = await window.clew.pluginsExternalProbe(
        projectId,
        version,
        item.id,
        server.id,
      );
      setProbes((existing) => ({ ...existing, [server.id]: result }));
      setSelections((existing) => ({
        ...existing,
        [server.id]: server.enabledTools.filter((name) =>
          result.tools.some((tool) => tool.name === name),
        ),
      }));
      if (result.status === "needs_authorization")
        setCredentialService(server.id);
      if (
        result.status === "policy_denied" &&
        result.diagnostic === "plugin_network_denied"
      ) {
        setPolicyId(server.id);
        return;
      }
      const message = (
        {
          needs_authorization: "此服务需要认证。认证后重新发现工具。",
          policy_denied: "访问为当前服务所禁止。请检查项目权限或服务安全设置。",
          insufficient_scope: "当前授权范围不足，未启用新工具。",
          unavailable: "未返回工具。请检查服务连接与认证。",
          cancelled: "已取消发现工具。",
        } as Record<string, string>
      )[result.status];
      setNotice(
        st(
          pluginNetworkFailure(result.diagnostic) ??
            message ??
            (result.tools.length
              ? "已发现工具。未启用任何新工具。"
              : "服务没有返回可用工具。"),
        ),
      );
    } catch (error) {
      const connectionFailure = pluginNetworkFailure(error);
      if (isExternalPolicyDenied(error)) setPolicyId(server.id);
      else if (connectionFailure) setNotice(st(connectionFailure));
      else problem(error);
    } finally {
      setWorking(false);
      onWorking(false);
      setBusyId("");
      setBusyOperation(undefined);
    }
  }
  async function save(server: PackageInfo["services"][number], clear = false) {
    if (!projectId || operating) return;
    setWorking(true);
    onWorking(true);
    setBusyId(server.id);
    setBusyOperation("save");
    setNoticeId(server.id);
    setPolicyId("");
    setNotice("");
    try {
      const result = await window.clew.pluginsExternalSetTools(
        projectId,
        version,
        item.id,
        server.id,
        clear ? [] : (selections[server.id] ?? []),
      );
      // The parent owns the shared Desktop/TUI settings snapshot.
      update(result);
      setNotice(st("工具白名单已保存。"));
      setProbes((before) =>
        Object.fromEntries(
          Object.entries(before).filter(([id]) => id !== server.id),
        ),
      );
    } catch (error) {
      problem(error);
    } finally {
      setWorking(false);
      onWorking(false);
      setBusyId("");
      setBusyOperation(undefined);
    }
  }
  async function auth(
    service: string,
    operation: "oauth" | "oauth_disconnect" | "bearer_save" | "clear",
  ) {
    if (operating || (operation === "oauth" && !projectId)) return;
    setWorking(true);
    onWorking(true);
    setNotice("");
    setNoticeId(service);
    setPolicyId("");
    try {
      const attempt = operation === "oauth" ? crypto.randomUUID() : undefined;
      if (attempt) setOAuthTicket({ id: attempt, server: service });
      const result =
        operation === "oauth"
          ? await window.clew.pluginsExternalOAuthStart(
              projectId!,
              version,
              item.id,
              service,
              attempt!,
            )
          : await window.clew.pluginsExternalAuth(
              projectId,
              version,
              item.id,
              service,
              operation,
            );
      update(result);
      setNotice(
        st(
          operation === "oauth"
            ? "已完成授权。"
            : operation === "bearer_save"
              ? "凭证已保存。"
              : "凭证已清除。",
        ),
      );
      setProbes({});
      setSelections({});
      setEditingKey(undefined);
      setHasKey(false);
    } catch (error) {
      if (
        error instanceof Error &&
        /oauth_cancelled|confirmation_cancelled/.test(error.message)
      )
        setNotice(st("已取消授权。"));
      else if (isExternalPolicyDenied(error)) setPolicyId(service);
      else {
        const connectionFailure = pluginNetworkFailure(error);
        if (connectionFailure) setNotice(st(connectionFailure));
        else problem(error);
      }
    } finally {
      setWorking(false);
      onWorking(false);
      setOAuthTicket(undefined);
    }
  }

  return (
    <ExternalPane
      title={item.name}
      intro={item.description}
      back={back}
      pending={operating}
    >
      <div
        className="clew-plugin-external-head"
        data-testid="external-plugin-detail"
      >
        <span>
          <Badge text={st("外部插件")} />{" "}
          {installed && (
            <Badge
              text={st(
                packageMissing
                  ? enabled
                    ? "期望启用"
                    : "期望停用"
                  : enabled
                    ? "已启用"
                    : "已停用",
              )}
            />
          )}{" "}
          <Badge
            text={st(
              cleanupPending
                ? "清理未完成"
                : packageMissing
                  ? "本机待恢复"
                  : "本机已安装",
            )}
            warning={cleanupPending || packageMissing}
            positive={installed && !packageMissing && !cleanupPending}
          />
        </span>
        <button
          className="cba-settings-danger"
          type="button"
          disabled={operating}
          onClick={() =>
            cleanupPending ? void action("uninstall") : setRemove(true)
          }
        >
          {st(cleanupPending ? "重试卸载" : "卸载插件")}
        </button>
      </div>
      {remove && (
        <section className="clew-plugin-confirm" aria-label={st("卸载插件")}>
          <h3>{st("卸载插件")}</h3>
          <p>{st("将移除此插件及它自己的工具和技能。手动配置不受影响。")}</p>
          <div className="clew-plugin-actions">
            <button
              type="button"
              className="cba-settings-secondary"
              disabled={operating}
              onClick={() => setRemove(false)}
            >
              {st("取消")}
            </button>
            <button
              type="button"
              className="cba-settings-danger"
              disabled={operating}
              onClick={() => void action("uninstall")}
            >
              {st("确认卸载")}
            </button>
          </div>
        </section>
      )}
      {completion && (
        <p className="cba-settings-footnote" role="status">
          {completion}
        </p>
      )}
      {packageMissing && !cleanupPending && (
        <section className="cba-settings-area">
          <div className="cba-settings-card cba-settings-row">
            <p className="cba-settings-row-description">
              {st("此设备尚无与锁定版本相符的插件包。")}
            </p>
            <button
              type="button"
              className="cba-settings-primary"
              aria-busy={pending}
              disabled={operating}
              onClick={restore}
            >
              {st(pending ? "正在读取…" : "恢复插件包")}
            </button>
          </div>
          <p className="cba-settings-footnote">
            {st("恢复后才能查看此插件声明的组件。")}
          </p>
          {policyDenied && <ExternalPolicyNotice openPolicy={openPolicy} />}
        </section>
      )}
      <PackageFacts
        item={packageMissing ? { ...item, packageReady: false } : item}
      />
      {item.services
        .filter((service) => !service.blockedReason)
        .map((service) => {
          const result = probes[service.id];
          const chosen = selections[service.id] ?? [];
          return (
            <section
              className="cba-settings-area"
              key={service.id}
              data-testid={"external-tools-" + service.id}
            >
              <h3>
                {st("允许的工具")} · {service.id}
              </h3>
              <div className="cba-settings-card clew-plugin-external-facts">
                <p className="cba-settings-row-description">
                  {st("认证")} ·{" "}
                  {st(
                    service.status === "auth_expired" ||
                      service.authorization === "expired"
                      ? "授权已失效"
                      : service.status === "needs_setup" ||
                          result?.status === "needs_authorization"
                        ? "待认证"
                        : service.hasCredential ||
                            service.authorization === "authorized"
                          ? "已保存凭证"
                          : "连接时检查认证",
                  )}
                  {" · "}
                  {st("工具发现")} ·{" "}
                  {st(result?.tools.length ? "本次已发现" : "本次尚未发现")}
                </p>
                {service.enabledTools.length ? (
                  <ul className="clew-plugin-tool-tokens">
                    {service.enabledTools.map((name) => (
                      <li key={name}>
                        <code>{name}</code>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="cba-settings-row-description">
                    {st("尚未允许任何工具。发现工具不会启用它们。")}
                  </p>
                )}
                {!!service.desiredTools?.length &&
                  !service.enabledTools.length && (
                    <p className="cba-settings-row-description">
                      {st("上次确认过，当前尚未启用：")}{" "}
                      <code>{service.desiredTools.join(", ")}</code>
                    </p>
                  )}
                {result?.tools.length ? (
                  <fieldset className="clew-plugin-option" disabled={operating}>
                    <legend>{st("选择允许的工具")}</legend>
                    <div className="clew-plugin-external-tools">
                      {result.tools.map((tool) => (
                        <label key={tool.name}>
                          <input
                            type="checkbox"
                            checked={chosen.includes(tool.name)}
                            disabled={
                              chosen.length >= 32 && !chosen.includes(tool.name)
                            }
                            onChange={(event) => {
                              const next = event.currentTarget.checked
                                ? [...chosen, tool.name]
                                : chosen.filter((name) => name !== tool.name);
                              setSelections((items) => ({
                                ...items,
                                [service.id]: next,
                              }));
                            }}
                          />
                          <span>
                            <code>{tool.name}</code>
                            {tool.description && (
                              <small>{tool.description}</small>
                            )}
                          </span>
                        </label>
                      ))}
                    </div>
                  </fieldset>
                ) : null}
                {enabled &&
                  (service.auth !== "not_applicable" ||
                    service.hasCredential) && (
                    <div className="clew-plugin-external-auth">
                      <button
                        type="button"
                        aria-expanded={credentialService === service.id}
                        className="clew-plugin-guide-link"
                        disabled={operating}
                        onClick={() => {
                          setEditingKey(undefined);
                          setHasKey(false);
                          setCredentialService(
                            credentialService === service.id
                              ? undefined
                              : service.id,
                          );
                        }}
                      >
                        {st("配置服务认证")}
                      </button>
                      {oauthTicket?.server === service.id && (
                        <button
                          className="cba-settings-secondary"
                          type="button"
                          onClick={() =>
                            void window.clew
                              .pluginsExternalOAuthCancel(oauthTicket.id)
                              .catch(problem)
                          }
                        >
                          {st("取消授权")}
                        </button>
                      )}
                      {credentialService === service.id && !oauthTicket && (
                        <>
                          {service.hasCredential && (
                            <p className="cba-settings-row-description">
                              {st(
                                service.authorization === "expired"
                                  ? "授权已失效"
                                  : "已保存凭证",
                              )}
                            </p>
                          )}
                          {editingKey === service.id ? (
                            <form
                              className="clew-plugin-key"
                              onSubmit={(event) => {
                                event.preventDefault();
                                if (hasKey)
                                  void auth(service.id, "bearer_save");
                              }}
                            >
                              <ProtectedKeyField
                                api={protectedAPI}
                                bearer
                                projectId={projectId}
                                version={version}
                                draft={{ serviceId: service.id }}
                                disabled={operating}
                                onChange={setHasKey}
                              />
                              <div className="clew-plugin-actions">
                                <button
                                  type="button"
                                  className="cba-settings-secondary"
                                  disabled={operating}
                                  onClick={() => setEditingKey(undefined)}
                                >
                                  {st("取消")}
                                </button>
                                <button
                                  type="submit"
                                  className="cba-settings-primary"
                                  disabled={operating || !hasKey}
                                >
                                  {st("保存凭证")}
                                </button>
                              </div>
                            </form>
                          ) : (
                            <div className="clew-plugin-actions">
                              <button
                                type="button"
                                className="cba-settings-secondary"
                                disabled={
                                  operating ||
                                  !projectId ||
                                  service.authorization === "authorized"
                                }
                                onClick={() => void auth(service.id, "oauth")}
                              >
                                {st("登录并授权")}
                              </button>
                              <button
                                type="button"
                                className="cba-settings-secondary"
                                disabled={operating}
                                onClick={() => setEditingKey(service.id)}
                              >
                                {st("输入 Bearer 令牌")}
                              </button>
                              {service.hasCredential && (
                                <button
                                  type="button"
                                  className="cba-settings-secondary"
                                  disabled={operating}
                                  onClick={() =>
                                    void auth(
                                      service.id,
                                      service.authMode === "oauth"
                                        ? "oauth_disconnect"
                                        : "clear",
                                    )
                                  }
                                >
                                  {st("清除凭证")}
                                </button>
                              )}
                            </div>
                          )}
                        </>
                      )}
                    </div>
                  )}
                {!projectId && (
                  <p className="cba-settings-footnote">
                    {st("打开一个项目后可以连接外部 MCP 服务。")}
                  </p>
                )}
                <div className="clew-plugin-actions">
                  {service.enabledTools.length > 0 && (
                    <button
                      type="button"
                      className="cba-settings-secondary"
                      disabled={operating || !projectId}
                      onClick={() => void save(service, true)}
                    >
                      {st("清除工具白名单")}
                    </button>
                  )}
                  <button
                    type="button"
                    className="cba-settings-secondary"
                    disabled={!projectId || !enabled || operating}
                    aria-busy={
                      busyId === service.id && busyOperation === "probe"
                    }
                    onClick={() => void probe(service)}
                  >
                    {st(
                      busyId === service.id && busyOperation === "probe"
                        ? "正在处理…"
                        : "发现工具",
                    )}
                  </button>
                  {result?.tools.length ? (
                    <button
                      type="button"
                      className="cba-settings-primary"
                      disabled={operating || !projectId}
                      aria-busy={
                        busyId === service.id && busyOperation === "save"
                      }
                      onClick={() => void save(service)}
                    >
                      {st(
                        busyId === service.id && busyOperation === "save"
                          ? "正在保存…"
                          : "保存工具白名单",
                      )}
                    </button>
                  ) : null}
                </div>
                {policyId === service.id ? (
                  <ExternalPolicyNotice openPolicy={openPolicy} />
                ) : noticeId === service.id && notice ? (
                  <p className="cba-settings-footnote" role="status">
                    {notice}
                  </p>
                ) : null}
              </div>
            </section>
          );
        })}
      <div className="clew-plugin-actions">
        <button
          type="button"
          className={
            enabled ? "cba-settings-secondary" : "cba-settings-primary"
          }
          disabled={operating || !installed || cleanupPending || packageMissing}
          onClick={() => void action(enabled ? "disable" : "enable")}
        >
          {st(enabled ? "停用插件" : "启用插件")}
        </button>
      </div>
    </ExternalPane>
  );
}
