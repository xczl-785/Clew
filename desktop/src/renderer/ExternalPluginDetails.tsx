import { Button, Checkbox } from "./ui";
import { githubSourcePinned } from "./plugin-ux-surface";
import { useEffect, useMemo, useState } from "react";
import {
  ProtectedKeyField,
  type ProtectedKeyFieldAPI,
} from "./ProtectedKeyField";
import { PluginStatusBadge as Badge } from "./PluginStatusBadge";
import { settingsText as st } from "./settings-locales";
import { pluginNetworkFailure } from "./plugin-ux-surface";
import { ExternalPane, PackageFacts } from "./ExternalPluginSettings";
import type {
  ExternalPackage as PackageInfo,
  ExternalProbe,
  PluginSettings,
} from "../shared";

export function ExternalDetails({
  projectId,
  item,
  pending,
  version,
  back,
  action,
  restore,
  checkUpdate,
  updateAvailable,
  problem,
  pluginStatus,
  initialUninstall = false,
  installed,
  enabled,
  cleanupPending,
  update,
  onWorking,
  completion,
}: {
  item: PackageInfo;
  projectId?: string;
  pending: boolean;
  version: string;
  pluginStatus: string;
  initialUninstall?: boolean;
  completion?: string;
  installed: boolean;
  enabled: boolean;
  cleanupPending?: boolean;
  back: () => void;
  action: (
    action: "enable" | "disable" | "uninstall" | "retry_cleanup" | "restore",
  ) => Promise<boolean>;
  restore: () => void;
  checkUpdate: () => void;
  updateAvailable: boolean;
  update: (state: PluginSettings) => void;
  onWorking: (working: boolean) => void;
  problem: (error: unknown) => void;
}) {
  const [confirm, setConfirm] = useState<"uninstall" | "restore" | undefined>(
    initialUninstall ? "uninstall" : undefined,
  );
  const [working, setWorking] = useState(false);
  const [busyId, setBusyId] = useState("");
  const [busyOperation, setBusyOperation] = useState<"probe" | "save">();
  const [probes, setProbes] = useState<Record<string, ExternalProbe>>({});
  const [selections, setSelections] = useState<Record<string, string[]>>({});
  const [notice, setNotice] = useState("");
  const [noticeId, setNoticeId] = useState("");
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
      protectedKeyMount: (_project, revision, _draft, field, bounds) => {
        if (!editingKey) return Promise.reject(Error("invalid_plugin_request"));
        return window.clew.pluginsExternalKeyMount(
          undefined,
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
    if (operating) return;
    setWorking(true);
    onWorking(true);
    setBusyId(server.id);
    setBusyOperation("probe");
    setNoticeId(server.id);
    setNotice("");
    try {
      const result = await window.clew.pluginsExternalProbe(
        server.transport === "stdio" ? projectId : undefined,
        version,
        item.id,
        server.id,
      );
      setProbes((existing) => ({ ...existing, [server.id]: result }));
      setSelections((existing) => ({
        ...existing,
        [server.id]:
          server.deniedTools ??
          server.enabledTools.filter((name) =>
            result.tools.some(
              (tool) => tool.name === name && tool.schemaSupported,
            ),
          ),
      }));
      if (result.status === "needs_authorization")
        setCredentialService(server.id);
      const message = (
        {
          needs_authorization: "请先登录或添加凭证，再检查工具。",
          policy_denied: "无法连接这个服务，请检查地址和访问设置。",
          insufficient_scope: "权限不足，请检查服务授权。",
          unavailable: "没有找到工具，请检查服务连接和登录状态。",
          cancelled: "已取消检查。",
        } as Record<string, string>
      )[result.status];
      setNotice(
        st(
          pluginNetworkFailure(result.diagnostic) ??
            message ??
            (result.tools.some((tool) => tool.schemaSupported)
              ? server.deniedTools !== undefined
                ? "可用工具默认启用；可以按需关闭单项工具。"
                : "找到工具了。勾选后保存，即可允许 Agent 使用。"
              : "服务没有返回可用工具。"),
        ),
      );
    } catch (error) {
      const connectionFailure = pluginNetworkFailure(error);
      if (connectionFailure) setNotice(st(connectionFailure));
      else problem(error);
    } finally {
      setWorking(false);
      onWorking(false);
      setBusyId("");
      setBusyOperation(undefined);
    }
  }
  async function save(
    server: PackageInfo["services"][number],
    action: "save" | "disable" | "enable" = "save",
  ) {
    if (operating) return;
    setWorking(true);
    onWorking(true);
    setBusyId(server.id);
    setBusyOperation("save");
    setNoticeId(server.id);
    setNotice("");
    try {
      const result = await window.clew.pluginsExternalSetTools(
        server.transport === "stdio" ? projectId : undefined,
        version,
        item.id,
        server.id,
        action === "disable"
          ? []
          : action === "enable"
            ? { deniedTools: server.desiredDeniedTools ?? [] }
            : server.deniedTools !== undefined
              ? { deniedTools: selections[server.id] ?? server.deniedTools }
              : (selections[server.id] ?? server.enabledTools),
      );
      // The parent owns the shared Desktop/TUI settings snapshot.
      update(result);
      setNotice(st("工具设置已保存。"));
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
    if (operating) return;
    setWorking(true);
    onWorking(true);
    setNotice("");
    setNoticeId(service);
    try {
      const attempt = operation === "oauth" ? crypto.randomUUID() : undefined;
      if (attempt) setOAuthTicket({ id: attempt, server: service });
      const result =
        operation === "oauth"
          ? await window.clew.pluginsExternalOAuthStart(
              undefined,
              version,
              item.id,
              service,
              attempt!,
            )
          : await window.clew.pluginsExternalAuth(
              undefined,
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
        className="clew-plugin-external-head flex flex-wrap items-center justify-between gap-2"
        data-testid="external-plugin-detail"
      >
        <span>
          <Badge text={st("外部插件")} />{" "}
          {installed && (
            <Badge
              text={st(
                packageMissing
                  ? enabled
                    ? "恢复后启用"
                    : "恢复后保持停用"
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
        {cleanupPending && (
          <Button
            variant="secondary"
            type="button"
            disabled={operating}
            onClick={() => void action("retry_cleanup")}
          >
            {st("重试清理")}
          </Button>
        )}
        {installed && item.recoveryDigest && (
          <Button
            variant="secondary"
            type="button"
            disabled={operating}
            onClick={() => setConfirm("restore")}
          >
            {st("恢复前版")}
          </Button>
        )}
        {installed && (
          <Button
            variant="danger"
            className="cba-settings-danger"
            type="button"
            disabled={operating}
            onClick={() => setConfirm("uninstall")}
          >
            {st("卸载插件")}
          </Button>
        )}
      </div>
      {confirm === "restore" && item.recoveryDigest && (
        <section className="cba-settings-card" aria-label={st("恢复前版")}>
          <h3>
            {st("恢复前版")} · {item.recoveryDigest.slice(0, 12)}
          </h3>
          <p>
            {st(
              "保留当前启停状态。旧凭证和权限不会恢复，启动命令和工具需要重新批准。",
            )}
          </p>
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              type="button"
              variant="secondary"
              disabled={operating}
              onClick={() => setConfirm(undefined)}
            >
              {st("取消")}
            </Button>
            <Button
              type="button"
              variant="primary"
              disabled={operating}
              onClick={async () => {
                setConfirm(undefined);
                await action("restore");
              }}
            >
              {st("确认恢复前版")}
            </Button>
          </div>
        </section>
      )}
      {confirm === "uninstall" && (
        <section
          className="clew-plugin-confirm rounded-control border border-danger bg-danger-tint px-3 py-2.5 [&_h3]:mt-0 [&_h3]:mb-1.5 [&_p]:mt-0 [&_p]:mb-1.5"
          aria-label={st("卸载插件")}
        >
          <h3>{st("卸载插件")}</h3>
          <p>{st("将移除此插件及它自己的工具和技能。手动配置不受影响。")}</p>
          <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
            <Button
              type="button"
              variant="secondary"
              className="cba-settings-secondary aria-busy:cursor-progress"
              disabled={operating}
              onClick={() => setConfirm(undefined)}
            >
              {st("取消")}
            </Button>
            <Button
              type="button"
              variant="danger"
              className="cba-settings-danger"
              disabled={operating}
              onClick={() => void action("uninstall")}
            >
              {st("确认卸载")}
            </Button>
          </div>
        </section>
      )}
      {installed &&
        item.source?.kind === "github" &&
        !packageMissing &&
        !cleanupPending &&
        !confirm && (
          <section className="cba-settings-area">
            <div className="cba-settings-card cba-settings-row">
              <p className="cba-settings-row-description">
                {st(
                  githubSourcePinned(item.source)
                    ? "此插件已固定在指定提交，不会跟踪更新。"
                    : "比较 GitHub 跟踪版本与当前插件的内容。检查不会更改锁定提交。",
                )}
              </p>
              <Button
                type="button"
                variant="secondary"
                className="cba-settings-secondary aria-busy:cursor-progress"
                data-testid="external-check-update"
                disabled={operating}
                onClick={checkUpdate}
              >
                {st(updateAvailable ? "查看更新" : "检查更新")}
              </Button>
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
              {st("本机插件包缺失或校验失败。请从原来源恢复这个版本。")}
            </p>
            <Button
              type="button"
              variant="primary"
              className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
              aria-busy={pending}
              disabled={operating}
              onClick={restore}
            >
              {st(pending ? "正在读取…" : "恢复插件包")}
            </Button>
          </div>
        </section>
      )}
      <PackageFacts
        item={packageMissing ? { ...item, packageReady: false } : item}
      />
      {item.services
        .filter((service) => !service.blockedReason)
        .map((service) => {
          const result = probes[service.id];
          const defaultAdmission = service.deniedTools !== undefined;
          const chosen =
            selections[service.id] ??
            service.deniedTools ??
            service.enabledTools;
          const missing =
            result?.status === "available"
              ? service.enabledTools.filter(
                  (name) =>
                    !result.tools.some(
                      (tool) => tool.name === name && tool.schemaSupported,
                    ),
                )
              : [];
          return (
            <section
              className="cba-settings-area"
              key={service.id}
              data-testid={"external-tools-" + service.id}
            >
              <h3>
                {st("允许的工具")} · {service.id}
              </h3>
              <div className="cba-settings-card clew-plugin-external-facts m-0 grid gap-2 px-3 py-3 [&>p]:wrap-anywhere">
                {service.transport !== "stdio" && (
                  <p className="cba-settings-row-description">
                    {st("认证")} ·{" "}
                    {st(
                      service.authorization === "unavailable"
                        ? "本机授权不可用"
                        : service.status === "auth_expired" ||
                            service.authorization === "expired"
                          ? "授权已失效"
                          : service.status === "needs_setup" ||
                              result?.status === "needs_authorization"
                            ? "需要登录或凭证"
                            : service.hasCredential ||
                                service.authorization === "authorized"
                              ? "已保存凭证"
                              : "连接时确认登录状态",
                    )}
                  </p>
                )}
                {service.status === "launch_changed" && (
                  <p className="cba-settings-row-description">
                    {st("启动命令已变化，请重新检查并确认。")}
                  </p>
                )}
                {defaultAdmission ? (
                  <p className="cba-settings-row-description">
                    {service.deniedTools?.length
                      ? st("已排除 ") +
                        service.deniedTools.length +
                        st(" 项工具")
                      : st("默认使用可用工具")}
                  </p>
                ) : service.enabledTools.length ? (
                  <ul className="clew-plugin-tool-tokens m-0 flex list-none flex-wrap gap-2 p-0 [&_code]:wrap-anywhere">
                    {service.enabledTools.map((name) => (
                      <li key={name}>
                        <code>{name}</code>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="cba-settings-row-description">
                    {st(
                      service.desiredDeniedTools === undefined
                        ? "该服务的工具未启用。"
                        : "等待本机确认后使用可用工具。",
                    )}
                  </p>
                )}
                {!defaultAdmission &&
                  !!service.desiredTools?.length &&
                  !service.enabledTools.length && (
                    <p className="cba-settings-row-description">
                      {st("上次确认过，当前尚未启用：")}{" "}
                      <code>{service.desiredTools.join(", ")}</code>
                    </p>
                  )}
                {missing.length > 0 && (
                  <p className="cba-settings-row-description">
                    {st(
                      "下列已授权工具本次不可用，保存新选择时将移除这些授权。",
                    )}
                    {missing.map((name) => (
                      <span key={name}>
                        {" "}
                        <code>{name}</code> ·{" "}
                        {st(
                          result.tools.find((tool) => tool.name === name)
                            ?.schemaDiagnostic?.code === "duplicate_tool_name"
                            ? "工具名称重复"
                            : result.tools.some((tool) => tool.name === name)
                              ? "不支持的工具参数结构"
                              : "本次未发现",
                        )}
                      </span>
                    ))}
                  </p>
                )}
                {result?.tools.length ? (
                  <fieldset
                    className="clew-plugin-option m-0 min-w-0 border-0 px-3.5 pt-2.5 pb-[13px] [&_legend]:p-0 [&_legend]:font-[550]"
                    disabled={operating}
                  >
                    <legend>
                      {defaultAdmission ? st("可用工具") : st("选择允许的工具")}
                    </legend>
                    <div className="clew-plugin-external-tools mt-2 grid min-w-0 gap-2 [&_label]:flex [&_label]:items-baseline [&_label]:gap-2 [&_label>span]:grid [&_label>span]:min-w-0 [&_label>span]:wrap-anywhere [&_small]:text-muted">
                      {result.tools.map((tool) => (
                        <label key={tool.name}>
                          <Checkbox
                            checked={
                              tool.schemaSupported &&
                              (defaultAdmission
                                ? !chosen.includes(tool.name)
                                : chosen.includes(tool.name))
                            }
                            disabled={operating || !tool.schemaSupported}
                            onCheckedChange={(checked) => {
                              const enabled = checked === true;
                              const next = new Set(chosen);
                              if (enabled === defaultAdmission)
                                next.delete(tool.name);
                              else next.add(tool.name);
                              setSelections((items) => ({
                                ...items,
                                [service.id]: [...next],
                              }));
                            }}
                          />
                          <span>
                            <code>{tool.name}</code>
                            {tool.description && (
                              <small>{tool.description}</small>
                            )}
                            {!tool.schemaSupported && (
                              <small>
                                {st(
                                  tool.schemaDiagnostic?.code ===
                                    "duplicate_tool_name"
                                    ? "工具名称重复"
                                    : "不支持的工具参数结构",
                                )}{" "}
                                {tool.schemaDiagnostic?.code}{" "}
                                {tool.schemaDiagnostic?.path || "/"}
                              </small>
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
                    <div className="clew-plugin-external-auth grid gap-1 wrap-anywhere">
                      <Button
                        type="button"
                        aria-expanded={credentialService === service.id}
                        variant="ghost"
                        className="clew-plugin-guide-link inline h-auto whitespace-normal justify-start rounded-none border-0 bg-transparent p-0 text-left font-normal text-accent hover:bg-transparent hover:underline"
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
                      </Button>
                      {oauthTicket?.server === service.id && (
                        <Button
                          variant="secondary"
                          className="cba-settings-secondary aria-busy:cursor-progress"
                          type="button"
                          onClick={() =>
                            void window.clew
                              .pluginsExternalOAuthCancel(oauthTicket.id)
                              .catch(problem)
                          }
                        >
                          {st("取消授权")}
                        </Button>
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
                              className="clew-plugin-key grid gap-2 px-3 py-2.5"
                              onSubmit={(event) => {
                                event.preventDefault();
                                if (hasKey)
                                  void auth(service.id, "bearer_save");
                              }}
                            >
                              <ProtectedKeyField
                                api={protectedAPI}
                                bearer
                                version={version}
                                draft={{ serviceId: service.id }}
                                disabled={operating}
                                onChange={setHasKey}
                              />
                              <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
                                <Button
                                  type="button"
                                  variant="secondary"
                                  className="cba-settings-secondary aria-busy:cursor-progress"
                                  disabled={operating}
                                  onClick={() => setEditingKey(undefined)}
                                >
                                  {st("取消")}
                                </Button>
                                <Button
                                  type="submit"
                                  variant="primary"
                                  className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
                                  disabled={operating || !hasKey}
                                >
                                  {st("保存凭证")}
                                </Button>
                              </div>
                            </form>
                          ) : (
                            <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
                              <Button
                                type="button"
                                variant="secondary"
                                className="cba-settings-secondary aria-busy:cursor-progress"
                                disabled={
                                  operating ||
                                  service.authorization === "authorized" ||
                                  service.authorization === "unavailable"
                                }
                                onClick={() => void auth(service.id, "oauth")}
                              >
                                {st("登录并授权")}
                              </Button>
                              <Button
                                type="button"
                                variant="secondary"
                                className="cba-settings-secondary aria-busy:cursor-progress"
                                disabled={operating}
                                onClick={() => setEditingKey(service.id)}
                              >
                                {st("输入 Bearer 令牌")}
                              </Button>
                              {service.hasCredential && (
                                <Button
                                  type="button"
                                  variant="secondary"
                                  className="cba-settings-secondary aria-busy:cursor-progress"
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
                                </Button>
                              )}
                            </div>
                          )}
                        </>
                      )}
                    </div>
                  )}
                <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
                  {(defaultAdmission || service.enabledTools.length > 0) && (
                    <Button
                      type="button"
                      variant="secondary"
                      className="cba-settings-secondary aria-busy:cursor-progress"
                      disabled={operating}
                      onClick={() => void save(service, "disable")}
                    >
                      {st("停用所有工具")}
                    </Button>
                  )}
                  {!defaultAdmission && !service.enabledTools.length && (
                    <Button
                      type="button"
                      variant="secondary"
                      className="cba-settings-secondary aria-busy:cursor-progress"
                      disabled={!enabled || operating}
                      onClick={() => void save(service, "enable")}
                    >
                      {st("默认使用可用工具")}
                    </Button>
                  )}
                  <Button
                    type="button"
                    variant="secondary"
                    className="cba-settings-secondary aria-busy:cursor-progress"
                    disabled={!enabled || operating}
                    aria-busy={
                      busyId === service.id && busyOperation === "probe"
                    }
                    onClick={() => void probe(service)}
                  >
                    {st(
                      busyId === service.id && busyOperation === "probe"
                        ? "正在处理…"
                        : "检查可用工具",
                    )}
                  </Button>
                  {result?.tools.some((tool) => tool.schemaSupported) ? (
                    <Button
                      type="button"
                      variant="primary"
                      className="cba-settings-primary h-auto min-h-control-md justify-self-start px-3 py-1 font-semibold aria-busy:cursor-progress"
                      disabled={operating}
                      aria-busy={
                        busyId === service.id && busyOperation === "save"
                      }
                      onClick={() => void save(service)}
                    >
                      {st(
                        busyId === service.id && busyOperation === "save"
                          ? "正在保存…"
                          : defaultAdmission
                            ? "保存工具"
                            : "保存所选工具",
                      )}
                    </Button>
                  ) : null}
                </div>
                {noticeId === service.id && notice ? (
                  <p className="cba-settings-footnote" role="status">
                    {notice}
                  </p>
                ) : null}
              </div>
            </section>
          );
        })}
      <div className="clew-plugin-actions flex flex-wrap items-center justify-end gap-2">
        <Button
          type="button"
          variant={enabled ? "secondary" : "primary"}
          className={
            enabled ? "cba-settings-secondary" : "cba-settings-primary"
          }
          disabled={operating || !installed || cleanupPending || packageMissing}
          onClick={() => void action(enabled ? "disable" : "enable")}
        >
          {st(enabled ? "停用插件" : "启用插件")}
        </Button>
      </div>
    </ExternalPane>
  );
}
