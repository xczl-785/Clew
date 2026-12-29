import { Button, Input } from "./ui";
import { settingsText as st } from "./settings-locales";
import { tr, useLanguage } from "./i18n";
import { useEffect, useRef, useState } from "react";
import { accountCredentialProblem } from "../model-credential";
import { Dialog } from "./parts";
import { ManageSiwcUsage } from "./rich";
import { ChatgptAccountPanel } from "./ChatgptAccountPanel";
import { modelAccessFeedback } from "./model-access-feedback";
import { serviceCondition } from "./model-service-condition";
import {
  CATALOG_REFRESH_TTL_MS,
  type Snapshot,
  type Service,
  type Provider,
  type Profile,
  type Notice,
  type Run,
  authLabel,
  errorCode,
  issue,
  connected,
  serviceName,
  Feedback,
} from "./model-management-support";
import { ServiceDialog, CustomServiceDialog } from "./ModelServiceDialogs";
import { ModelProfileDialog } from "./ModelProfileDialog";
import { ServiceRow } from "./ModelCatalog";
import { ModelVisibilityGroup } from "./ModelVisibilityGroup";

export function ModelManagement({
  projectId,
  fromSettings = false,
  embedded = false,
  close,
  accepted,
  onExitBlockedChange,
  refreshVersion,
  initialServiceId,
}: {
  projectId?: string;
  fromSettings?: boolean;
  embedded?: boolean;
  close: () => void;
  accepted: (state: Snapshot) => void;
  onExitBlockedChange?: (blocked: boolean) => void;
  refreshVersion?: string;
  initialServiceId?: string;
}) {
  useLanguage();
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [section, setSection] = useState<"models" | "services">("models");
  const [serviceTarget, setServiceTarget] = useState<{
    serviceId?: string;
    backend?: string;
  }>();
  const serviceOrigin = useRef<HTMLElement | null>(null);
  const closeService = () => {
    setServiceTarget(undefined);
    requestAnimationFrame(
      () => serviceOrigin.current?.isConnected && serviceOrigin.current.focus(),
    );
  };
  const initialRepairShown = useRef(false);
  useEffect(() => {
    if (!initialServiceId || !snapshot || initialRepairShown.current) return;
    initialRepairShown.current = true;
    setSection("services");
    const service = snapshot.services.find(
      (item) => item.id === initialServiceId,
    );
    if (service) setServiceTarget({ serviceId: service.id });
    else
      setNotice({
        kind: "error",
        text: st("原模型或接入已被移除。请选择现有接入，历史记录未改动。"),
      });
  }, [initialServiceId, snapshot]);
  const [addingCustom, setAddingCustom] = useState(false);
  const [profileTarget, setProfileTarget] = useState<{
    service: Service;
    profile?: Profile;
    candidate?: NonNullable<Service["catalogModels"]>[number];
  }>();
  const profileOrigin = useRef<HTMLElement | null>(null);
  const closeProfile = () => {
    setProfileTarget(undefined);
    requestAnimationFrame(
      () => profileOrigin.current?.isConnected && profileOrigin.current.focus(),
    );
  };
  const [query, setQuery] = useState("");
  const [notice, setNotice] = useState<Notice>();
  const [catalogRequestError, setCatalogRequestError] = useState<{
    serviceId: string;
    version: string;
    text: string;
  }>();
  const [busy, setBusy] = useState(true);
  const [refreshingIds, setRefreshingIds] = useState<string[]>([]);
  const refreshingRef = useRef<Set<string>>(new Set());
  const ttlCheckedRef = useRef<Set<string>>(new Set());
  const latestSnapshot = useRef<Snapshot | undefined>(undefined);
  const alive = useRef(true),
    active = useRef(false),
    refreshSeen = useRef(refreshVersion);
  const addButton = useRef<HTMLButtonElement>(null);
  const display = (value: Snapshot) => {
    latestSnapshot.current = value;
    setSnapshot(value);
    accepted(value);
  };
  const canAutoRefresh = (service: Service) =>
    service.backend !== "custom" &&
    service.authKind !== "account" &&
    service.catalogAvailable !== false &&
    connected(service);
  const refreshInBackground = async (
    serviceId: string,
    { silent }: { silent: boolean },
  ) => {
    if (!alive.current || refreshingRef.current.has(serviceId)) return;
    const current = latestSnapshot.current;
    if (!current || current.status === "invalid") return;
    const target = current.services.find((item) => item.id === serviceId);
    if (!target || !canAutoRefresh(target)) return;
    refreshingRef.current.add(serviceId);
    setRefreshingIds(Array.from(refreshingRef.current));
    if (!silent) {
      setCatalogRequestError((prev) =>
        prev?.serviceId === serviceId ? undefined : prev,
      );
    }
    try {
      const value = await window.clew.modelServiceAction(
        projectId,
        current.version,
        { serviceId, action: "refresh" },
      );
      if (alive.current) display(value);
    } catch (error) {
      if (!alive.current || silent) return;
      const code = errorCode(error);
      if (code === "model_setup_busy" || code === "version_conflict") return;
      if (code?.startsWith("catalog_")) {
        setCatalogRequestError({
          serviceId,
          version: latestSnapshot.current?.version ?? current.version,
          text: issue(error).text,
        });
      }
    } finally {
      refreshingRef.current.delete(serviceId);
      if (alive.current) setRefreshingIds(Array.from(refreshingRef.current));
    }
  };
  const scheduleStaleRefreshes = (setup: Snapshot) => {
    if (setup.status === "invalid") return;
    const now = Date.now();
    const staleIds = setup.services
      .filter((service) => {
        if (!canAutoRefresh(service) || ttlCheckedRef.current.has(service.id))
          return false;
        if (!service.catalogAt) return true;
        const parsed = Date.parse(service.catalogAt);
        return Number.isNaN(parsed) || now - parsed >= CATALOG_REFRESH_TTL_MS;
      })
      .map((service) => service.id);
    if (!staleIds.length) return;
    for (const id of staleIds) ttlCheckedRef.current.add(id);
    void (async () => {
      for (const id of staleIds) {
        if (!alive.current) return;
        await refreshInBackground(id, { silent: true });
      }
    })();
  };
  const run: Run = async (action, message, onError) => {
    if (active.current) return { ok: false };
    active.current = true;
    setBusy(true);
    setNotice(undefined);
    onExitBlockedChange?.(true);
    try {
      const result = await action();
      if (alive.current) {
        if (
          result &&
          typeof result === "object" &&
          "profiles" in result &&
          "services" in result
        )
          display(result);
        if (message) setNotice({ kind: "info", text: message });
      }
      return { ok: true };
    } catch (error) {
      if (alive.current && !onError?.(error)) setNotice(issue(error));
      return { ok: false, error };
    } finally {
      active.current = false;
      onExitBlockedChange?.(false);
      if (alive.current) setBusy(false);
    }
  };
  async function reload() {
    if (active.current) return;
    active.current = true;
    setBusy(true);
    try {
      const value = await window.clew.modelSettings(projectId);
      if (alive.current) display(value);
      return value;
    } catch (error) {
      if (alive.current) setNotice(issue(error));
    } finally {
      active.current = false;
      if (alive.current) setBusy(false);
    }
  }
  useEffect(() => {
    alive.current = true;
    ttlCheckedRef.current.clear();
    void reload().then((value) => {
      if (alive.current && value) scheduleStaleRefreshes(value);
    });
    return () => {
      alive.current = false;
    };
  }, [projectId]);
  useEffect(() => {
    if (
      !refreshVersion ||
      refreshSeen.current === refreshVersion ||
      busy ||
      active.current
    )
      return;
    refreshSeen.current = refreshVersion;
    if (snapshot?.version !== refreshVersion) void reload();
  }, [refreshVersion, busy]);
  const openServiceDialog = (target: {
    serviceId?: string;
    backend?: string;
  }) => {
    setNotice(undefined);
    serviceOrigin.current = document.activeElement as HTMLElement;
    setServiceTarget(target);
  };
  const closeCustom = () => {
    setAddingCustom(false);
    requestAnimationFrame(() => addButton.current?.focus());
  };
  const canManage = !!snapshot && snapshot.status !== "invalid";
  function catalogErrorFor(service: Service) {
    return (
      (service.catalogError || service.catalogErrorCode
        ? st("上次模型列表读取失败：") +
          (modelAccessFeedback(service.catalogErrorCode, "catalog", st) ||
            (service.catalogErrorCode === "catalog_credential" ||
            service.catalogErrorCode === "catalog_timeout"
              ? issue(new Error(service.catalogErrorCode)).text
              : st("已保存的服务和模型未改动，可直接重试。")))
        : undefined) ||
      (catalogRequestError?.serviceId === service.id &&
      catalogRequestError.version === snapshot?.version
        ? catalogRequestError.text
        : undefined)
    );
  }
  async function action(
    service: Service,
    type: Parameters<typeof window.clew.modelServiceAction>[2]["action"],
    visible?: boolean,
  ) {
    if (!snapshot || !canManage || active.current) return;
    let serviceCleanupPending = false;
    const messages = {
      disconnect: st(
        service.authKind === "account"
          ? "Clew 接入已断开。共享授权未改动。"
          : "服务已断开，关联模型已移除。",
      ),
      visibility: st("接入可见性已更新。"),
      delete: st("服务已移除。"),
      forget_disconnected_sdk: st("服务的本地配置已移除。"),
    };
    let refreshed: Service | undefined;
    if (type === "refresh") {
      setCatalogRequestError((current) =>
        current?.serviceId === service.id ? undefined : current,
      );
    }
    const result = await run(
      async () => {
        const value = await window.clew.modelServiceAction(
          projectId,
          snapshot.version,
          {
            serviceId: service.id,
            action: type,
            ...(visible !== undefined ? { visible } : {}),
          },
        );
        if (type === "refresh")
          refreshed = value.services.find((item) => item.id === service.id);
        serviceCleanupPending = value.serviceCleanupPending === true;
        return value;
      },
      type === "refresh" ? undefined : messages[type],
      type === "refresh"
        ? (error) => {
            if (!errorCode(error)?.startsWith("catalog_")) return false;
            setCatalogRequestError({
              serviceId: service.id,
              version: snapshot.version,
              text: issue(error).text,
            });
            return true;
          }
        : undefined,
    );
    if (!alive.current) return;
    if (result.ok && type !== "refresh") closeService();
    if (serviceCleanupPending)
      setNotice({
        kind: "error",
        text: st("服务配置已移除，但相关缓存或偏好未能清理。"),
      });
    if (type === "refresh") {
      if (
        result.ok &&
        refreshed &&
        !refreshed.catalogError &&
        !refreshed.catalogErrorCode
      )
        setNotice({ kind: "info", text: st("模型列表已刷新。") });
    }
    if (!result.ok && errorCode(result.error) === "version_conflict")
      await reload();
  }
  function row(service?: Service, provider?: Provider) {
    const id = service?.id ?? `provider:${provider!.backend}`;
    const custom = service?.backend === "custom",
      ready = !!service && connected(service),
      account = service?.authKind === "account";
    const condition = service && serviceCondition(service);
    const title = service
      ? serviceName(service, snapshot!.providers)
      : provider!.label.replace(/ SDK$/, "");
    const catalogError = service ? catalogErrorFor(service) : undefined;
    const serviceLoading = Boolean(
      service && (service.catalogLoading || refreshingIds.includes(service.id)),
    );
    const accountProblem = accountCredentialProblem(
      service?.credentialStatus,
      tr,
    );
    const connectionLabel =
      accountProblem || (condition?.label && st(condition.label));
    return (
      <ServiceRow
        key={id}
        title={title}
        service={service}
        provider={provider}
        status={
          <>
            <span className="model-badge rounded-[5px] border border-subtle bg-raised px-[5px] py-px text-[10px] leading-[1.55] text-muted">
              {service && (service.authKind !== "none" || custom)
                ? authLabel()[service.authKind]
                : provider?.authKind === "google_adc"
                  ? "Google ADC / API Key"
                  : "API Key"}
            </span>
            {connectionLabel ? (
              <span className="model-badge rounded-[5px] border border-subtle bg-raised px-[5px] py-px text-[10px] leading-[1.55] text-muted">
                {connectionLabel}
              </span>
            ) : null}
            {service?.visible === false ? (
              <span className="model-badge rounded-[5px] border border-subtle bg-raised px-[5px] py-px text-[10px] leading-[1.55] text-muted">
                {st("已隐藏")}
              </span>
            ) : null}
          </>
        }
        actions={
          <>
            {!account && (
              <Button
                type="button"
                variant={service ? "ghost" : "secondary"}
                size="sm"
                className={service ? "plain text-muted" : "secondary"}
                aria-haspopup="dialog"
                onClick={() =>
                  openServiceDialog(
                    service
                      ? { serviceId: service.id }
                      : { backend: provider!.backend },
                  )
                }
              >
                {st(service ? "编辑" : "连接")}
              </Button>
            )}
            {service && (
              <Button
                variant="ghost"
                size="sm"
                className="plain model-disconnect text-danger hover:bg-danger-tint"
                type="button"
                onClick={() => void action(service, "disconnect")}
              >
                {st("断开")}
              </Button>
            )}
          </>
        }
      >
        {service?.vertex ? (
          <p className="model-service-note mt-[5px] mb-0 flex flex-wrap items-center gap-x-2 gap-y-1 wrap-anywhere text-xs text-muted">
            {st("资源项目 ID")}: {service.vertex.project} · {st("位置")}:{" "}
            {service.vertex.location}
          </p>
        ) : null}
        {serviceLoading ? (
          <p
            className="model-service-note mt-[5px] mb-0 flex flex-wrap items-center gap-x-2 gap-y-1 wrap-anywhere text-xs text-muted"
            role="status"
          >
            {st("正在读取模型列表…")}
          </p>
        ) : null}
        {ready && service && catalogError && !serviceLoading ? (
          <div className="model-service-note mt-[5px] mb-0 flex flex-wrap items-center gap-x-2 gap-y-1 wrap-anywhere text-xs text-muted">
            <span
              className="model-error wrap-anywhere text-sm text-danger"
              role="status"
            >
              {catalogError}
            </span>
            {!custom && !account && service.catalogAvailable !== false ? (
              <Button
                variant="ghost"
                size="sm"
                className="plain text-muted hover:text-primary"
                type="button"
                onClick={() => void action(service, "refresh")}
              >
                {st("重试")}
              </Button>
            ) : null}
          </div>
        ) : null}
        {!ready && catalogError ? (
          <p
            className="model-service-note model-error mt-[5px] mb-0 wrap-anywhere text-xs text-danger"
            role="status"
          >
            {catalogError}
          </p>
        ) : null}
      </ServiceRow>
    );
  }
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const serviceGroups = {
    available: (snapshot?.services ?? []).filter(
      (s) => serviceCondition(s).group === "available",
    ),
    attention: (snapshot?.services ?? []).filter(
      (s) => serviceCondition(s).group === "attention",
    ),
  };
  const visibleServices = (snapshot?.services ?? []).filter(
    (service) => service.visible !== false && connected(service),
  );
  const groups = visibleServices.flatMap((service) => {
    const title = serviceName(service, snapshot!.providers);
    const profiles = snapshot!.profiles.filter(
      (p) =>
        p.service === service.id &&
        words.every((word) =>
          `${title} ${p.displayName || ""} ${p.model}`
            .toLowerCase()
            .includes(word),
        ),
    );
    return profiles.length ||
      words.every((word) => title.toLowerCase().includes(word))
      ? [{ service, title, profiles }]
      : [];
  });
  const body = (
    <div
      className="model-management model-settings-stack @container/models-panel grid min-w-0 gap-4 text-primary [&_h3]:m-0 [&_h4]:m-0"
      data-testid="model-management"
      aria-busy={busy || undefined}
    >
      {!embedded && fromSettings ? (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="plain model-back -ms-2 justify-self-start text-muted"
          disabled={busy}
          onClick={close}
        >
          {st("‹ 返回设置")}
        </Button>
      ) : null}
      <Feedback notice={notice} />
      {notice?.manageUsage && <ManageSiwcUsage />}
      {!snapshot ? (
        <section className="model-card rounded-[11px] border border-subtle bg-raised p-5 [&_.model-actions]:mt-3 [&_p]:m-0">
          <p role="status">
            {busy ? st("正在读取模型与接入…") : st("暂时无法读取模型配置。")}
          </p>
          {!busy ? (
            <Button
              variant="ghost"
              size="sm"
              className="plain text-muted hover:text-primary"
              type="button"
              onClick={() => void reload()}
            >
              {st("重新读取")}
            </Button>
          ) : null}
        </section>
      ) : (
        <>
          {snapshot.status === "invalid" ? (
            <section className="model-card rounded-[11px] border border-subtle bg-raised p-5 [&_.model-actions]:mt-3 [&_p]:m-0">
              <p
                className="model-error wrap-anywhere text-sm text-danger"
                role="alert"
              >
                {st("当前配置无法读取，不会用空白文件覆盖它。")}
              </p>
              <div className="model-actions flex flex-wrap items-center gap-2">
                <Button
                  variant="ghost"
                  size="sm"
                  className="plain text-muted hover:text-primary"
                  type="button"
                  disabled={busy}
                  onClick={() => void reload()}
                >
                  {st("重新读取")}
                </Button>
                {snapshot.canRestore ? (
                  <Button
                    variant="secondary"
                    size="sm"
                    className="secondary"
                    type="button"
                    data-testid="model-setup-restore"
                    disabled={busy}
                    onClick={() =>
                      void run(
                        () =>
                          window.clew.restoreModelConfig(
                            projectId,
                            snapshot.version,
                          ),
                        st("已恢复最近有效配置。"),
                      )
                    }
                  >
                    {st("恢复最近有效配置")}
                  </Button>
                ) : null}
              </div>
            </section>
          ) : null}
          <div
            className="model-section-switcher flex w-fit flex-wrap gap-[5px] rounded-[10px] border border-subtle bg-surface p-1"
            role="group"
            aria-label={st("模型与服务分类")}
          >
            {(
              [
                ["models", st("模型")],
                ["services", st("服务")],
              ] as const
            ).map(([id, label]) => (
              <Button
                type="button"
                key={id}
                variant="ghost"
                className="h-auto rounded-control px-3 py-[7px] text-muted aria-pressed:border-subtle aria-pressed:bg-raised aria-pressed:font-semibold aria-pressed:text-primary"
                aria-pressed={section === id}
                onClick={() => {
                  setSection(id);
                }}
              >
                {label}
              </Button>
            ))}
          </div>
          <section
            className="model-visibility grid min-w-0 gap-3.5 [&[hidden]]:hidden"
            aria-label={st("模型")}
            hidden={section !== "models"}
          >
            <Input
              type="search"
              className="model-visibility-search h-[38px] w-full rounded-lg bg-raised px-3"
              aria-label={st("搜索模型")}
              placeholder={st("搜索模型…")}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            {groups.map((group) => (
              <ModelVisibilityGroup
                key={group.service.id}
                {...group}
                searchKey={words.join(" ")}
                busy={busy || !canManage}
                refreshing={refreshingIds.includes(group.service.id)}
                catalogError={catalogErrorFor(group.service)}
                refresh={() => void action(group.service, "refresh")}
                manage={(profile) => {
                  profileOrigin.current = document.activeElement as HTMLElement;
                  setProfileTarget({ service: group.service, profile });
                }}
                probe={(profile) =>
                  void run(
                    () =>
                      window.clew.probeModel(
                        projectId,
                        profile.id,
                        snapshot.version,
                      ),
                    st("这次测试已收到有效回复。设置和对话记录未改动。"),
                  )
                }
                automaticBudget={(profile) =>
                  void run(
                    () =>
                      window.clew.modelProfileAction(
                        projectId,
                        snapshot.version,
                        { profileId: profile.id, action: "automaticBudget" },
                      ),
                    st("已采用自动预算。当前运行中的会话不重建。"),
                  )
                }
                toggle={(profile) =>
                  void run(() =>
                    window.clew.modelProfileAction(
                      projectId,
                      snapshot.version,
                      {
                        profileId: profile.id,
                        action: "visibility",
                        visible: profile.visible === false,
                      },
                    ),
                  )
                }
              />
            ))}
            {!groups.length ? (
              <p
                className="model-visibility-empty m-0 text-sm text-muted"
                role="status"
              >
                {words.length
                  ? st("没有匹配的模型。")
                  : st("接入服务后，可用模型会显示在这里。")}
              </p>
            ) : null}
          </section>
          <fieldset
            className="model-configuration m-0 block min-w-0 border-0 p-0"
            disabled={busy || !canManage}
          >
            <section
              className="model-services grid gap-4 [&[hidden]]:hidden"
              aria-label={st("服务")}
              hidden={section !== "services"}
            >
              <ChatgptAccountPanel
                projectId={projectId}
                snapshot={snapshot}
                accepted={(state) => {
                  setSnapshot(state);
                  accepted(state);
                }}
              />
              {serviceGroups.available.length > 0 && (
                <section
                  className="model-service-list grid gap-[7px] [&>h3]:mt-3.5 [&>h3]:mb-[3px] [&>h3]:text-sm [&>h3]:font-semibold [&>h3]:text-muted [&>h3:first-child]:mt-0"
                  aria-label={st("已配置的服务")}
                >
                  <h3>{st("已配置的服务")}</h3>
                  {serviceGroups.available.map((s) => row(s))}
                </section>
              )}
              {serviceGroups.attention.length > 0 && (
                <section
                  className="model-service-list grid gap-[7px] [&>h3]:mt-3.5 [&>h3]:mb-[3px] [&>h3]:text-sm [&>h3]:font-semibold [&>h3]:text-muted [&>h3:first-child]:mt-0"
                  aria-label={st("需要处理")}
                >
                  <h3>{st("需要处理")}</h3>
                  {serviceGroups.attention.map((s) => row(s))}
                </section>
              )}
              <section
                className="model-service-list grid gap-[7px] [&>h3]:mt-3.5 [&>h3]:mb-[3px] [&>h3]:text-sm [&>h3]:font-semibold [&>h3]:text-muted [&>h3:first-child]:mt-0"
                aria-label={st("可连接")}
              >
                <h3>{st("可连接")}</h3>
                {snapshot.providers
                  .filter((p) => p.backend !== "custom" && p.backend !== "siwc")
                  .map((p) => row(undefined, p))}
              </section>
              <div className="model-service-custom">
                <Button
                  variant="secondary"
                  size="sm"
                  className="secondary"
                  type="button"
                  ref={addButton}
                  aria-haspopup="dialog"
                  data-testid="model-management-add"
                  onClick={() => setAddingCustom(true)}
                >
                  {st("添加自定义服务")}
                </Button>
              </div>
            </section>
          </fieldset>
          {(() => {
            if (!serviceTarget) return null;
            const activeService = serviceTarget.serviceId
              ? snapshot.services.find((s) => s.id === serviceTarget.serviceId)
              : undefined;
            const activeProvider = serviceTarget.backend
              ? snapshot.providers.find(
                  (p) => p.backend === serviceTarget.backend,
                )
              : undefined;
            if (!activeService && !activeProvider) return null;
            const isCustom = activeService?.backend === "custom";
            return (
              <ServiceDialog
                key={activeService?.id ?? `provider:${activeProvider!.backend}`}
                service={activeService}
                provider={activeProvider}
                snapshot={snapshot}
                projectId={projectId}
                busy={busy}
                simple={!isCustom}
                run={run}
                reload={reload}
                onSaved={(saved) => {
                  closeService();
                  if (saved?.serviceId) {
                    ttlCheckedRef.current.add(saved.serviceId);
                    void refreshInBackground(saved.serviceId, {
                      silent: false,
                    });
                  }
                }}
                onCancel={closeService}
                onQuery={
                  isCustom && activeService?.probeAvailable
                    ? () => void action(activeService, "refresh")
                    : undefined
                }
                onToggleVisibility={
                  activeService
                    ? () =>
                        void action(
                          activeService,
                          "visibility",
                          activeService.visible === false,
                        )
                    : undefined
                }
                onAddCatalogModel={
                  activeService
                    ? (candidate) => {
                        profileOrigin.current =
                          document.activeElement as HTMLElement;
                        setProfileTarget({ service: activeService, candidate });
                      }
                    : undefined
                }
              />
            );
          })()}
          {profileTarget ? (
            <ModelProfileDialog
              snapshot={snapshot}
              service={profileTarget.service}
              profile={profileTarget.profile}
              candidate={profileTarget.candidate}
              projectId={projectId}
              busy={busy}
              run={run}
              reload={reload}
              close={closeProfile}
            />
          ) : null}
          {addingCustom ? (
            <CustomServiceDialog
              snapshot={snapshot}
              projectId={projectId}
              busy={busy}
              run={run}
              reload={reload}
              close={closeCustom}
            />
          ) : null}
        </>
      )}
    </div>
  );
  if (embedded) return body;
  return (
    <Dialog
      label={st("模型与接入")}
      size="wide"
      description={st("模型和凭据与此电脑的 Clew 终端共用。")}
      close={() => {
        if (!active.current) {
          if (addingCustom) closeCustom();
          else if (profileTarget) closeProfile();
          else if (serviceTarget) closeService();
          else close();
        }
      }}
    >
      {body}
    </Dialog>
  );
}
