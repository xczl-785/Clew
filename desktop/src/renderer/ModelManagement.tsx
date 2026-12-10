import { settingsText as st } from "./settings-locales";
import { tr, translate, useLanguage } from "./i18n";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type {
  ModelProtocolId,
  ModelSetup,
  ModelSetupDraft,
  ModelServiceDraft,
} from "../shared";
import {
  accountCredentialProblem,
  launchableCredential,
} from "../model-credential";
import { Dialog } from "./parts";
import { ProtectedKeyField } from "./ProtectedKeyField";
import { ManageSiwcUsage } from "./rich";
import "./model-management.css";
import { ChatgptAccountPanel } from "./ChatgptAccountPanel";
import { modelAccessFeedback } from "./model-access-feedback";
import { serviceCondition } from "./model-service-condition";

// Source: the user's Ariadne ModelServices / ModelSettings components. Desktop
// adapts IPC and protected input; saving commits configuration first, then
// refreshes SDK model catalogs asynchronously without blocking the modal.
const CATALOG_REFRESH_TTL_MS = 24 * 60 * 60 * 1000;
type Snapshot = ModelSetup;
type Service = Snapshot["services"][number];
type Provider = Snapshot["providers"][number];
type Profile = Snapshot["profiles"][number];
type Notice = { kind: "error" | "info"; text: string; manageUsage?: boolean };
type Result = { ok: boolean; error?: unknown };
type Run = (
  action: () => Promise<Snapshot | { status: "passed" } | void>,
  message?: string,
  onError?: (error: unknown) => boolean,
) => Promise<Result>;
const protocolNames: Record<ModelProtocolId, string> = {
  chat_completions: "Chat Completions",
  responses: "Responses",
  gemini_generate_content: "Google GenerateContent",
  anthropic_messages: "Anthropic Messages",
};
const customProtocols = [
  "responses",
  "chat_completions",
  "anthropic_messages",
] as const;
const allowsToolImages = (protocol: ModelSetupDraft["protocol"]) =>
  protocol === "responses" || protocol === "anthropic_messages";
const responsesLevels = ["minimal", "low", "medium", "high", "xhigh", "max"];
const chatReasoning: Record<string, string[]> = {
  deepseek: ["low", "high", "max"],
  mimo: [],
  glm: ["low", "high", "max"],
  minimax: ["low", "medium", "high", "xhigh", "max"],
};
const authLabel = (): Record<Service["authKind"], string> => ({
  none: st("免密钥"),
  environment: st("环境变量"),
  protected: "API Key",
  account: st("账号授权"),
  google_adc: "Google ADC",
});
function errorCode(error: unknown) {
  return (error instanceof Error ? error.message : String(error)).match(
    /\b(?:model_access_[a-z0-9_]+|google_[a-z0-9_]+|invalid_model_setup|shared_service_confirmation|protected_credential_unsupported|credential_scope_changed|credential_storage|backup_unavailable|probe_destination|probe_profile|probe_credential|probe_failed|version_conflict|confirmation_cancelled|model_setup_busy|protected_path|config_unavailable|catalog_failed|catalog_timeout|catalog_credential|account_disconnect_failed|custom_name_read_only)\b/,
  )?.[0];
}
function issue(error: unknown): Notice {
  const code = errorCode(error);
  const messages: Record<string, string> = {
    invalid_model_setup: st(
      "无法保存这些设置。请核对地址、协议、模型 ID 和容量参数。",
    ),
    shared_service_confirmation: st(
      "此变更会影响使用该服务的模型配置，请核对后确认。",
    ),
    protected_credential_unsupported: st(
      "这台电脑暂不支持保存 API Key。已有凭据未改动。",
    ),
    credential_scope_changed: st(
      "API 端点已改变，请为新端点设置 API Key，不能沿用原端点的凭据。",
    ),
    credential_storage: st("未能保存 API Key。配置未提交，请重试。"),
    backup_unavailable: st("没有可恢复的有效备份。当前文件未被覆盖。"),
    probe_destination: st(
      "API 端点不符合连接要求。远程服务请使用 HTTPS，本机 HTTP 使用 127.0.0.1 或 [::1]。",
    ),
    probe_profile: st("此模型已不可用，请重新读取配置。"),
    probe_credential: st("未能准备测试凭据，请核对连接设置。"),
    probe_failed: st("连接检查未通过，请核对 API 端点、协议、模型 ID 和凭据。"),
    version_conflict: st(
      "配置已在其他客户端更新。草稿仍保留，请读取最新配置、核对后重试。",
    ),
    confirmation_cancelled: st("已取消，未提交更改。"),
    model_setup_busy: st("另一项模型设置操作正在进行，请稍后重试。"),
    protected_path: st("此位置的配置受保护，不能从桌面写入。"),
    config_unavailable: st("暂时无法读取配置，原文件未改动。"),
    catalog_failed: st("模型列表读取失败。已保存的凭据未改动，可直接重试。"),
    catalog_timeout: st("模型列表读取超时。已保存的凭据未改动，可直接重试。"),
    catalog_credential: st("刷新目录所需的凭据不可用，已保存的服务未改动。"),
    custom_name_read_only: st("已创建的自定义接入不能改名。"),
  };
  return {
    kind: code === "confirmation_cancelled" ? "info" : "error",
    text:
      modelAccessFeedback(code, "probe", st) ||
      (code && messages[code]) ||
      st("操作未完成，请重试。"),
  };
}
function connected(service: Service) {
  return service.connected ?? launchableCredential(service.credentialStatus);
}
function keyEndpointReady(value: string) {
  try {
    const url = new URL(value);
    return (
      !url.username &&
      !url.password &&
      !url.search &&
      !url.hash &&
      (url.protocol === "https:" ||
        (url.protocol === "http:" &&
          ["127.0.0.1", "[::1]"].includes(url.hostname)))
    );
  } catch {
    return false;
  }
}
function serviceName(service: Service, providers: Provider[]) {
  return (
    service.label ||
    service.displayName ||
    providers.find((p) => p.backend === service.backend)?.label ||
    (service.authKind === "account" ? "ChatGPT" : service.id)
  ).replace(/ SDK$/, "");
}
function Feedback({ notice }: { notice?: Notice }) {
  return notice ? (
    <p
      data-testid="model-setup-notice"
      className={`model-feedback ${notice.kind === "error" ? "model-error" : "model-notice"}`}
      role={notice.kind === "error" ? "alert" : "status"}
    >
      {notice.text}
    </p>
  ) : null;
}

function AdditionalToolsControl({
  enabled,
  onChange,
}: {
  enabled: boolean;
  onChange: (enabled: boolean) => void;
}) {
  const helpId = useId();
  return (
    <>
      <label className="model-check">
        <input
          type="checkbox"
          aria-describedby={helpId}
          checked={enabled}
          onChange={(event) => onChange(event.target.checked)}
        />
        {st("启用增量工具声明")}
      </label>
      <p id={helpId} className="model-help">
        {st(
          "仅确认端点支持 Responses 增量工具声明时开启，否则中途新增工具可能报错或失效。",
        )}
      </p>
    </>
  );
}

function ToolImageInputControl({
  protocol,
  enabled,
  onChange,
}: {
  protocol: ModelSetupDraft["protocol"];
  enabled: boolean;
  onChange: (enabled: boolean) => void;
}) {
  const help = useId();
  return (
    <>
      <label className="model-check">
        <input
          type="checkbox"
          checked={enabled}
          aria-describedby={help}
          onChange={(e) => onChange(e.target.checked)}
        />
        {st("允许工具回图")}
      </label>
      <p id={help} className="model-help">
        {st(
          protocol === "anthropic_messages"
            ? "仅在确认此 Anthropic Messages 模型支持工具返回图片时启用。与用户图片输入分开。"
            : "仅在确认此 Responses 模型支持工具返回图片时启用。与用户图片输入分开。",
        )}
      </p>
    </>
  );
}

function ServiceDialog({
  service,
  provider,
  snapshot,
  projectId,
  busy,
  simple,
  run,
  reload,
  onSaved,
  onCancel,
  onQuery,
  onToggleVisibility,
  onAddCatalogModel,
}: {
  service?: Service;
  provider?: Provider;
  snapshot: Snapshot;
  projectId?: string;
  busy: boolean;
  simple: boolean;
  run: Run;
  reload: () => Promise<Snapshot | undefined>;
  onSaved: (saved?: { serviceId?: string; snapshot?: Snapshot }) => void;
  onCancel: () => void;
  onQuery?: () => void;
  onToggleVisibility?: () => void;
  onAddCatalogModel?: (
    candidate: NonNullable<Service["catalogModels"]>[number],
  ) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null),
    titleId = useId();
  const [name, setName] = useState(service?.displayName ?? "");
  const [baseUrl, setBaseUrl] = useState(
    service?.baseUrl ?? provider?.baseUrl ?? "",
  );
  const isCustom = service?.backend === "custom";
  const serviceProfiles = snapshot.profiles.filter(
    (profile) => profile.service === service?.id,
  );
  // This setting belongs to the service rather than the model. Keep it
  // available for Responses siblings, but do not offer it for Anthropic-only
  // services. An empty service can still receive its first Responses model.
  const showAdditionalTools =
    isCustom &&
    !(
      serviceProfiles.length &&
      serviceProfiles.every((profile) => profile.protocol === "anthropic_messages")
    );
  const [additionalTools, setAdditionalTools] = useState(
    service?.additionalTools ?? false,
  );
  const [additionalToolsEdited, setAdditionalToolsEdited] = useState(false);
  const [customEndpointEdited, setCustomEndpointEdited] = useState(false);
  const [credential, setCredential] = useState<"keep" | "key">("keep");
  const [keyReady, setKeyReady] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [retired, setRetired] = useState(false);
  const [feedback, setFeedback] = useState<Notice>();
  const [version, setVersion] = useState(snapshot.version);
  const isVertex = (service?.backend ?? provider?.backend) === "google_vertex";
  const [vertexAuth, setVertexAuth] = useState<"google_adc" | "protected">(
    "google_adc",
  );
  // Existing connections retain their credential identity; only creation chooses a mode.
  const isVertexAdc =
    isVertex &&
    (service ? service.authKind === "google_adc" : vertexAuth === "google_adc");
  const [vertexProject, setVertexProject] = useState(
    service?.vertex?.project ?? "",
  );
  const [vertexLocation, setVertexLocation] = useState(
    service?.vertex?.location ?? "global",
  );
  const needsKey = !isVertexAdc && simple && (!service || !connected(service));
  const showKey = !isVertexAdc && (needsKey || credential === "key");
  const duplicateName =
    simple &&
    !!name.trim() &&
    snapshot.services.some(
      (item) =>
        item.id !== service?.id && item.displayName?.trim() === name.trim(),
    );
  const heading = service
    ? `${st("编辑")} ${serviceName(service, snapshot.providers)}`
    : `${st("连接")} ${provider!.label.replace(/ SDK$/, "")}`;
  useLayoutEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    return () => {
      if (node?.open) node.close();
    };
  }, []);
  useEffect(() => {
    if (dirty || conflict) return;
    setVersion(snapshot.version);
    setBaseUrl(service?.baseUrl ?? provider?.baseUrl ?? "");
    setName(service?.displayName ?? "");
    setAdditionalTools(service?.additionalTools ?? false);
    setAdditionalToolsEdited(false);
    setCustomEndpointEdited(false);
    setVertexProject(service?.vertex?.project ?? "");
    setVertexLocation(service?.vertex?.location ?? "global");
  }, [
    dirty,
    conflict,
    snapshot.version,
    service?.baseUrl,
    service?.displayName,
    service?.additionalTools,
    service?.vertex?.project,
    service?.vertex?.location,
    provider?.baseUrl,
  ]);
  function changed() {
    setDirty(true);
    setFeedback(undefined);
  }
  async function save() {
    if (busy || retired || conflict || (showKey && !keyReady)) return;
    const draft: ModelServiceDraft = {
      ...(service ? { serviceId: service.id } : { backend: provider!.backend }),
      ...(!simple ? { baseUrl } : {}),
      ...(showAdditionalTools && additionalToolsEdited ? { additionalTools } : {}),
      ...(simple && name.trim() ? { serviceName: name.trim() } : {}),
      ...(isVertexAdc
        ? {
            vertex: {
              project: vertexProject.trim(),
              location: vertexLocation.trim(),
            },
          }
        : {}),
      auth: {
        kind: isVertexAdc ? "google_adc" : showKey ? "protected" : "keep",
      },
    };
    let savedServiceId: string | undefined;
    let savedSnapshot: Snapshot | undefined;
    const result = await run(
      async () => {
        const saved = await window.clew.saveModelService(
          projectId,
          version,
          draft,
        );
        savedServiceId = saved.savedServiceId ?? service?.id;
        savedSnapshot = saved;
        return saved;
      },
      st(service ? "服务配置已保存。" : "服务已接入。"),
      (error) => {
        if (errorCode(error) === "version_conflict") setConflict(true);
        setFeedback(issue(error));
        return true;
      },
    );
    if (result.ok)
      onSaved({ serviceId: savedServiceId, snapshot: savedSnapshot });
  }
  return (
    <dialog
      ref={dialog}
      className="model-custom-dialog"
      data-testid="model-service-dialog"
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) onCancel();
      }}
    >
      <header>
        <h3 id={titleId}>{heading}</h3>
      </header>
      <form
        data-testid="model-service-form"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
        onChangeCapture={changed}
      >
        <div className="model-custom-dialog-body">
          <fieldset className="model-configuration" disabled={busy || retired}>
            {simple ? (
              <>
                <label className="model-field">
                  {st("接入名称")}
                  <input
                    autoComplete="off"
                    maxLength={512}
                    value={name}
                    placeholder={provider?.label || service?.label}
                    onChange={(e) => setName(e.target.value)}
                  />
                </label>
                {duplicateName && (
                  <p className="model-help" role="status">
                    {st("已有同名接入，保存不会覆盖它。")}
                  </p>
                )}
                {!isVertexAdc && !needsKey && !showKey && (
                  <button
                    type="button"
                    className="plain"
                    onClick={() => {
                      setCredential("key");
                      changed();
                    }}
                  >
                    {st("更换密钥")}
                  </button>
                )}
              </>
            ) : (
              <p className="model-help">
                {serviceName(service!, snapshot.providers)}
              </p>
            )}
            {isVertex && !service ? (
              <label className="model-field">
                {st("认证方式")}
                <select
                  value={vertexAuth}
                  onChange={(e) => {
                    setVertexAuth(e.target.value as typeof vertexAuth);
                    setKeyReady(false);
                  }}
                >
                  <option value="google_adc">Google ADC</option>
                  <option value="protected">API Key</option>
                </select>
              </label>
            ) : null}
            {isVertex && !isVertexAdc ? (
              <p className="model-help">
                {st("使用 Google Cloud Console 中绑定服务账号的 API Key。")}
              </p>
            ) : null}
            {isVertexAdc ? (
              <>
                <label className="model-field">
                  {st("资源项目 ID")}
                  <input
                    required
                    maxLength={128}
                    value={vertexProject}
                    onChange={(e) => setVertexProject(e.target.value)}
                    autoComplete="off"
                  />
                </label>
                <label className="model-field">
                  {st("位置")}
                  <input
                    required
                    maxLength={128}
                    value={vertexLocation}
                    onChange={(e) => setVertexLocation(e.target.value)}
                    autoComplete="off"
                  />
                </label>
                <p className="model-help">{st("使用本机标准 Google ADC。")}</p>
                <p className="model-help">
                  {st(
                    "本机需要先配置应用默认凭据。如果使用 gcloud，可在终端运行：",
                  )}{" "}
                  <code>gcloud auth application-default login</code>
                </p>
              </>
            ) : null}
            {!simple ? (
              <>
                <label className="model-field">
                  {st("API 端点")}
                  <input
                    type="url"
                    required
                    autoComplete="off"
                    data-testid="model-setup-endpoint"
                    value={baseUrl}
                    onChange={(e) => {
                      setBaseUrl(e.target.value);
                      if (isCustom) {
                        setCustomEndpointEdited(true);
                        setAdditionalTools(false);
                        setAdditionalToolsEdited(false);
                      }
                    }}
                  />
                </label>
                {showAdditionalTools ? (
                  <AdditionalToolsControl
                    enabled={additionalTools}
                    onChange={(enabled) => {
                      setAdditionalTools(enabled);
                      setAdditionalToolsEdited(true);
                    }}
                  />
                ) : null}
                <label className="model-field">
                  {st("凭据")}
                  <select
                    value={credential}
                    onChange={(e) =>
                      setCredential(e.target.value as typeof credential)
                    }
                  >
                    <option value="keep">{st("保留已有凭据")}</option>
                    <option value="key">{st("设置 API Key")}</option>
                  </select>
                </label>
                {credential === "keep" &&
                service?.authKind === "environment" ? (
                  <p className="model-help">
                    {st(
                      "保留已有环境变量凭据。若需替换，请选择「设置 API Key」。",
                    )}
                  </p>
                ) : null}
              </>
            ) : null}
            {showKey ? (
              <div className="model-field">
                <span>API Key</span>
                <ProtectedKeyField
                  api={window.clew}
                  projectId={projectId}
                  version={version}
                  draft={
                    service
                      ? {
                          serviceId: service.id,
                          ...(!simple ? { baseUrl } : {}),
                        }
                      : { backend: provider!.backend }
                  }
                  disabled={busy || retired}
                  onChange={(ready) => {
                    setKeyReady(ready);
                    if (ready) changed();
                  }}
                />
              </div>
            ) : null}
          </fieldset>
          {!simple && service?.catalogModels && onAddCatalogModel ? (
            <CustomCatalog
              service={service}
              profiles={snapshot.profiles.filter(
                (profile) => profile.service === service.id,
              )}
              onAdd={onAddCatalogModel}
            />
          ) : null}
        </div>
        <footer>
          <Feedback notice={feedback} />
          {conflict ? (
            <div className="model-shared-warning" role="alert">
              <p>{st("服务配置已在其他客户端更新，草稿仍保留。")}</p>
              <button
                className="secondary"
                type="button"
                disabled={busy}
                onClick={async () => {
                  const fresh = await reload();
                  if (!fresh) return;
                  const current =
                    service && fresh.services.find((s) => s.id === service.id);
                  if (fresh.status === "invalid" || (service && !current)) {
                    setRetired(true);
                    setConflict(false);
                    setFeedback({
                      kind: "error",
                      text: st("原服务已不可编辑，请返回列表重新开始。"),
                    });
                    return;
                  }
                  setVersion(fresh.version);
                  if (simple) {
                    setBaseUrl(current?.baseUrl ?? provider?.baseUrl ?? "");
                  } else if (isCustom && current) {
                    const endpoint = customEndpointEdited
                      ? baseUrl
                      : (current.baseUrl ?? "");
                    if (!additionalToolsEdited || endpoint !== baseUrl) {
                      setAdditionalTools(
                        endpoint === current.baseUrl &&
                          current.additionalTools === true,
                      );
                      setAdditionalToolsEdited(false);
                    }
                    setBaseUrl(endpoint);
                  }
                  setConflict(false);
                  setFeedback({
                    kind: "info",
                    text: showKey
                      ? st(
                          "设置已更新，其他草稿仍保留；请重新输入 API Key 后保存。",
                        )
                      : st("已读取最新配置，请核对草稿后再次保存。"),
                  });
                }}
              >
                {st("读取最新配置并保留草稿")}
              </button>
            </div>
          ) : null}
          <div className="model-actions">
            {onToggleVisibility && service ? (
              <button
                className="plain"
                type="button"
                disabled={busy || retired}
                onClick={onToggleVisibility}
              >
                {service.visible === false
                  ? st("显示此服务")
                  : st("隐藏此服务")}
              </button>
            ) : null}
            {onQuery && (
              <button
                type="button"
                className="plain"
                disabled={busy || retired || dirty || conflict}
                onClick={onQuery}
              >
                {st("查询模型")}
              </button>
            )}
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={onCancel}
            >
              {st("取消")}
            </button>
            <button
              className="primary"
              type="submit"
              data-testid="model-service-save"
              disabled={busy || retired || conflict || (showKey && !keyReady)}
            >
              {busy
                ? st("处理中…")
                : isVertex
                  ? st("保存接入")
                  : service
                    ? st("保存连接设置")
                    : st("连接服务")}
            </button>
          </div>
        </footer>
      </form>
    </dialog>
  );
}

function CustomServiceDialog({
  snapshot,
  projectId,
  busy,
  run,
  reload,
  close,
}: {
  snapshot: Snapshot;
  projectId?: string;
  busy: boolean;
  run: Run;
  reload: () => Promise<Snapshot | undefined>;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null),
    title = useId();
  const [version, setVersion] = useState(snapshot.version);
  const [name, setName] = useState(""),
    [url, setUrl] = useState(""),
    [model, setModel] = useState("");
  const [protocol, setProtocol] =
      useState<ModelSetupDraft["protocol"]>("responses"),
    [dialect, setDialect] = useState("");
  const [levels, setLevels] = useState<string[]>([]),
    [context, setContext] = useState(""),
    [output, setOutput] = useState("");
  const [imageInput, setImageInput] =
    useState<NonNullable<ModelSetupDraft["imageInput"]>>("auto");
  const [toolImageInput, setToolImageInput] = useState(false);
  const [keyReady, setKeyReady] = useState(false),
    [feedback, setFeedback] = useState<Notice>();
  const [conflict, setConflict] = useState(false);
  const [keyRequired, setKeyRequired] = useState(false);
  const [additionalTools, setAdditionalTools] = useState(false);
  const keyMissing = keyRequired && !keyReady;
  const endpointReady = keyEndpointReady(url);
  useLayoutEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    return () => {
      if (node?.open) node.close();
    };
  }, []);
  const offered =
    protocol === "responses" ? responsesLevels : (chatReasoning[dialect] ?? []);
  const draft = (): ModelSetupDraft => ({
    backend: "custom",
    serviceName: name,
    baseUrl: url,
    protocol,
    model,
    auth: { kind: keyReady ? "protected" : "none" },
    ...(protocol === "chat_completions" && dialect
      ? { reasoningDialect: dialect }
      : {}),
    reasoningLevels: levels,
    ...(protocol !== "anthropic_messages" ? { additionalTools } : {}),
    imageInput,
    ...(allowsToolImages(protocol) && toolImageInput
      ? { toolImageInput: true }
      : {}),
    ...(context ? { contextWindowTokens: Number(context) } : {}),
    ...(output ? { maxOutputTokens: Number(output) } : {}),
    makeDefault: false,
  });
  function failure(error: unknown) {
    if (errorCode(error) === "version_conflict") setConflict(true);
    setFeedback(issue(error));
    return true;
  }
  return (
    <dialog
      className="model-custom-dialog"
      ref={dialog}
      aria-labelledby={title}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) close();
      }}
    >
      <header>
        <h3 id={title}>{st("添加自定义服务")}</h3>
      </header>
      <form
        data-testid="model-setup-form"
        onChange={() => setFeedback(undefined)}
        onSubmit={async (e) => {
          e.preventDefault();
          if (busy || conflict || keyMissing) return;
          setFeedback(undefined);
          const result = await run(
            () =>
              model.trim()
                ? window.clew.saveModelSetup(projectId, version, draft())
                : window.clew.saveModelService(projectId, version, {
                    backend: "custom",
                    serviceName: name,
                    baseUrl: url,
                    additionalTools,
                    auth: { kind: keyReady ? "protected" : "none" },
                  }),
            st("自定义服务已添加。"),
            failure,
          );
          if (result.ok) close();
        }}
      >
        <div className="model-custom-dialog-body">
          <fieldset className="model-configuration" disabled={busy}>
            <label className="model-field">
              {st("名称")}
              <input
                required
                value={name}
                maxLength={160}
                data-testid="model-setup-service-name"
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            {!!name.trim() &&
              snapshot.services.some(
                (item) => item.displayName?.trim() === name.trim(),
              ) && (
                <p className="model-help" role="status">
                  {st("已有同名接入，保存不会覆盖它。")}
                </p>
              )}
            <label className="model-field">
              {st("API 端点")}
              <input
                required
                type="url"
                value={url}
                autoComplete="off"
                data-testid="model-setup-endpoint"
                onChange={(e) => {
                  if (keyReady) setKeyRequired(true);
                  setKeyReady(false);
                  setAdditionalTools(false);
                  setToolImageInput(false);
                  setUrl(e.target.value);
                }}
              />
            </label>
            {!model.trim() || protocol !== "anthropic_messages" ? (
              <AdditionalToolsControl
                enabled={additionalTools}
                onChange={setAdditionalTools}
              />
            ) : null}
            {model.trim() && (
              <div className="model-form-grid">
                <label className="model-field">
                  {st("协议")}
                  <select
                    value={protocol}
                    data-testid="model-setup-protocol"
                    onChange={(e) => {
                      setToolImageInput(false);
                      setProtocol(e.target.value as typeof protocol);
                      setLevels([]);
                    }}
                  >
                    {customProtocols.map((value) => (
                      <option value={value} key={value}>
                        {protocolNames[value]}
                      </option>
                    ))}
                  </select>
                </label>
                {protocol === "chat_completions" ? (
                  <label className="model-field">
                    {st("方言")}
                    <select
                      value={dialect}
                      onChange={(e) => {
                        setDialect(e.target.value);
                        setLevels([]);
                      }}
                    >
                      <option value="">{st("通用 Chat Completions")}</option>
                      {Object.keys(chatReasoning).map((d) => (
                        <option key={d}>{d}</option>
                      ))}
                    </select>
                  </label>
                ) : null}
              </div>
            )}
            <label className="model-field">
              {st("模型 ID（可选）")}
              <input
                value={model}
                maxLength={256}
                data-testid="model-setup-model-id"
                onChange={(e) => {
                  setToolImageInput(false);
                  setModel(e.target.value);
                }}
              />
            </label>
            {model.trim() && allowsToolImages(protocol) ? (
              <ToolImageInputControl
                protocol={protocol}
                enabled={toolImageInput}
                onChange={setToolImageInput}
              />
            ) : null}
            <div className="model-field">
              <span>API Key</span>
              {endpointReady ? (
                <ProtectedKeyField
                  api={window.clew}
                  projectId={projectId}
                  version={version}
                  draft={{ backend: "custom", baseUrl: url }}
                  disabled={busy}
                  onChange={(ready) => {
                    setKeyReady(ready);
                    if (ready) setKeyRequired(true);
                  }}
                />
              ) : (
                <div className="protected-key-field" aria-disabled="true">
                  <span className="protected-key-placeholder">
                    {st("填写有效 API 端点后可输入")}
                  </span>
                </div>
              )}
              {keyMissing ? (
                <div className="model-key-reset" role="status">
                  <span>
                    {st(
                      "原草稿密钥已清除。请重新输入 API Key，或明确选择不使用。",
                    )}
                  </span>
                  <button
                    className="plain"
                    type="button"
                    disabled={busy}
                    onClick={() => setKeyRequired(false)}
                  >
                    {st("不使用 API Key")}
                  </button>
                </div>
              ) : null}
            </div>
            {model.trim() && (
              <>
                <fieldset className="custom-reasoning-levels">
                  <legend>{st("声明服务支持的思考等级（可选）")}</legend>
                  {offered.map((level) => (
                    <label className="model-check" key={level}>
                      <input
                        type="checkbox"
                        checked={levels.includes(level)}
                        onChange={(e) =>
                          setLevels((current) =>
                            e.target.checked
                              ? [...current, level]
                              : current.filter((x) => x !== level),
                          )
                        }
                      />
                      {level}
                    </label>
                  ))}
                </fieldset>
                <div className="model-form-grid">
                  <label className="model-field">
                    {st("图片输入")}
                    <select
                      value={imageInput}
                      onChange={(e) =>
                        setImageInput(e.target.value as typeof imageInput)
                      }
                    >
                      <option value="auto">{st("自动")}</option>
                      <option value="enabled">{st("开启")}</option>
                      <option value="disabled">{st("关闭")}</option>
                    </select>
                  </label>
                  <label className="model-field">
                    {st("上下文窗口（tokens，可选）")}
                    <input
                      type="number"
                      min="2"
                      step="1"
                      value={context}
                      onChange={(e) => setContext(e.target.value)}
                    />
                  </label>
                  <label className="model-field">
                    {st("最大输出（tokens，可选）")}
                    <input
                      type="number"
                      min="1"
                      step="1"
                      value={output}
                      onChange={(e) => setOutput(e.target.value)}
                    />
                  </label>
                </div>
              </>
            )}
          </fieldset>
        </div>
        <footer>
          <Feedback notice={feedback} />
          {conflict ? (
            <div className="model-shared-warning">
              <button
                type="button"
                className="secondary"
                disabled={busy}
                onClick={async () => {
                  const fresh = await reload();
                  if (fresh && fresh.status !== "invalid") {
                    setVersion(fresh.version);
                    setConflict(false);
                    setFeedback({
                      kind: "info",
                      text: keyReady
                        ? st(
                            "设置已更新，其他草稿仍保留；请重新输入 API Key 后添加。",
                          )
                        : st("已读取最新配置，请核对草稿后再次添加。"),
                    });
                  }
                }}
              >
                {st("读取最新配置并保留草稿")}
              </button>
            </div>
          ) : null}
          <div className="model-actions">
            <button
              className="plain"
              type="button"
              disabled={busy || conflict || keyMissing || !url || !model}
              onClick={async () => {
                setFeedback(undefined);
                const result = await run(
                  () => window.clew.probeModelSetup(projectId, version, draft()),
                  undefined,
                  failure,
                );
                if (result.ok)
                  setFeedback({
                    kind: "info",
                    text: st("草稿连接检查通过，尚未保存。"),
                  });
              }}
            >
              {st("检查草稿连接")}
            </button>
            <button
              className="secondary"
              type="button"
              disabled={busy}
              onClick={close}
            >
              {st("取消")}
            </button>
            <button
              className="primary"
              type="submit"
              data-testid="model-setup-save"
              disabled={busy || conflict || keyMissing}
            >
              {busy ? st("处理中…") : st("添加服务")}
            </button>
          </div>
        </footer>
      </form>
    </dialog>
  );
}

// Clew retains manual profile management as a collapsed extension. It does not
// change the source service editor or require a first model to save a service.
function CustomCatalog({
  service,
  profiles,
  onAdd,
}: {
  service: Service;
  profiles: Profile[];
  onAdd: (candidate: NonNullable<Service["catalogModels"]>[number]) => void;
}) {
  const [query, setQuery] = useState("");
  const [limit, setLimit] = useState(24);
  const models = service.catalogModels!;
  const matching = models.filter((model) =>
    `${model.label} ${model.id}`
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  const added = new Set(profiles.map((profile) => profile.model));
  const labels = new Map<string, number>();
  for (const model of models)
    labels.set(model.label, (labels.get(model.label) ?? 0) + 1);
  return (
    <section className="model-service-detail" aria-label={st("查询结果")}>
      {models.length > 24 && (
        <input
          type="search"
          className="model-visibility-search"
          aria-label={st("搜索模型")}
          placeholder={st("搜索模型…")}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setLimit(24);
          }}
        />
      )}
      {matching.length === 0 && (
        <p className="model-help">{st("没有匹配的模型。")}</p>
      )}
      {matching.slice(0, limit).map((model) => (
        <div key={model.id} className="model-actions">
          <span title={model.id}>
            {labels.get(model.label)! > 1
              ? `${model.label} · ${model.id}`
              : model.label}
          </span>
          {added.has(model.id) ? (
            <span className="model-badge">{st("已添加")}</span>
          ) : (
            <button
              type="button"
              className="plain"
              onClick={() => onAdd(model)}
            >
              {st("添加")}
            </button>
          )}
        </div>
      ))}
      {matching.length > limit && (
        <button
          type="button"
          className="plain"
          onClick={() => setLimit((n) => n + 24)}
        >
          {st("显示更多")}
        </button>
      )}
    </section>
  );
}

function ModelProfileDialog({
  snapshot,
  service,
  profile,
  candidate,
  projectId,
  busy,
  run,
  reload,
  close,
}: {
  snapshot: Snapshot;
  service: Service;
  profile?: Profile;
  candidate?: NonNullable<Service["catalogModels"]>[number];
  projectId?: string;
  busy: boolean;
  run: Run;
  reload: () => Promise<Snapshot | undefined>;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null),
    title = useId();
  const [version, setVersion] = useState(snapshot.version);
  const [model, setModel] = useState(profile?.model ?? candidate?.id ?? "");
  const [name, setName] = useState(
    profile?.displayName ?? candidate?.label ?? "",
  );
  const provider = snapshot.providers.find(
    (p) => p.backend === service.backend,
  );
  const protocols: readonly ModelProtocolId[] =
    service.backend === "custom"
      ? customProtocols
      : (provider?.protocols ?? ["responses", "chat_completions"]);
  const [protocol, setProtocol] = useState<ModelSetupDraft["protocol"]>(
    (provider?.protocolAutomatic ? profile?.protocolChoice : undefined) ??
      (profile?.protocol === "chat_completions" ||
      profile?.protocol === "gemini_generate_content" ||
      profile?.protocol === "anthropic_messages" ||
      profile?.protocol === "responses"
        ? profile.protocol
        : provider?.protocolAutomatic
          ? "auto"
          : (provider?.protocols[0] ?? "responses")),
  );
  const [context, setContext] = useState(
    profile?.contextWindowTokens?.toString() ?? "",
  );
  const [output, setOutput] = useState(
    profile?.maxOutputTokens?.toString() ?? "",
  );
  const [imageInput, setImageInput] = useState<
    NonNullable<ModelSetupDraft["imageInput"]>
  >(profile?.imageInput ?? "auto");
  const [toolImageInput, setToolImageInput] = useState(
    profile?.toolImageInput ?? false,
  );
  const [toolImageInputEdited, setToolImageInputEdited] = useState(false);
  const toolImageProfile =
    service.backend === "custom" && allowsToolImages(protocol);
  const [makeDefault, setMakeDefault] = useState(
    !!profile && profile.id === snapshot.defaultProfile,
  );
  const [levels, setLevels] = useState(
    profile?.reasoningSource === "declared"
      ? (profile.reasoningLevels ?? [])
      : [],
  );
  const [levelsEdited, setLevelsEdited] = useState(false);
  const [feedback, setFeedback] = useState<Notice>();
  const [conflict, setConflict] = useState(false),
    [retired, setRetired] = useState(false);
  useLayoutEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    return () => {
      if (node?.open) node.close();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      className="model-custom-dialog"
      aria-labelledby={title}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) close();
      }}
    >
      <header>
        <h3 id={title}>{profile ? st("编辑模型") : st("添加模型")}</h3>
      </header>
      <form
        data-testid="model-profile-form"
        onChange={() => setFeedback(undefined)}
        onSubmit={async (event) => {
          event.preventDefault();
          if (busy || conflict || retired) return;
          const result = await run(
            () =>
              window.clew.saveModelSetup(projectId, version, {
                serviceId: service.id,
                ...(profile ? { profileId: profile.id } : {}),
                model,
                ...(name.trim() ? { displayName: name } : {}),
                protocol,
                auth: { kind: "keep" },
                makeDefault,
                imageInput,
                ...(toolImageProfile && toolImageInputEdited
                  ? { toolImageInput }
                  : {}),
                ...(context ? { contextWindowTokens: Number(context) } : {}),
                ...(output ? { maxOutputTokens: Number(output) } : {}),
                ...(levelsEdited &&
                service.backend === "custom" &&
                protocol === "responses"
                  ? { reasoningLevels: levels }
                  : {}),
              }),
            profile ? st("模型配置已保存。") : st("模型已添加。"),
            (error) => {
              if (errorCode(error) === "version_conflict") setConflict(true);
              setFeedback(issue(error));
              return true;
            },
          );
          if (result.ok) close();
        }}
      >
        <div className="model-custom-dialog-body">
          <fieldset className="model-configuration" disabled={busy || retired}>
            <p className="model-help">
              {serviceName(service, snapshot.providers)}
              {" " + st("· 手动模型配置。保存不会测试连接。")}
            </p>
            <label className="model-field">
              {st("模型 ID")}
              <input
                required
                maxLength={256}
                value={model}
                onChange={(e) => {
                  setToolImageInput(false);
                  setToolImageInputEdited(false);
                  setModel(e.target.value);
                }}
              />
            </label>
            <label className="model-field">
              {st("显示名称（可选）")}
              <input
                maxLength={160}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            <label className="model-field">
              {st("协议")}
              <select
                aria-label={st("协议")}
                value={protocol}
                onChange={(e) => {
                  setToolImageInput(false);
                  setToolImageInputEdited(false);
                  setProtocol(e.target.value as typeof protocol);
                  setLevels([]);
                  setLevelsEdited(false);
                }}
              >
                {provider?.protocolAutomatic ? (
                  <option value="auto">{st("自动（优先 Responses）")}</option>
                ) : null}
                {protocols.map((value) => (
                  <option value={value} key={value}>
                    {protocolNames[value]}
                  </option>
                ))}
              </select>
            </label>
            {protocol === "auto" && profile?.protocolChoice === "auto" ? (
              <p className="model-help">
                {st("当前协议")}：{profile.protocol === "responses" ? "Responses" : "Chat Completions"}
              </p>
            ) : null}
            {service.backend === "custom" && protocol === "responses" ? (
              <fieldset className="custom-reasoning-levels">
                <legend>{st("声明模型支持的思考等级（可选）")}</legend>
                {responsesLevels.map((level) => (
                  <label className="model-check" key={level}>
                    <input
                      type="checkbox"
                      checked={levels.includes(level)}
                      onChange={(e) => {
                        setLevelsEdited(true);
                        setLevels((current) =>
                          e.target.checked
                            ? [...current, level]
                            : current.filter((item) => item !== level),
                        );
                      }}
                    />
                    {level}
                  </label>
                ))}
              </fieldset>
            ) : null}
            <div className="model-form-grid">
              <label className="model-field">
                {st("图片输入")}
                <select
                  value={imageInput}
                  onChange={(e) =>
                    setImageInput(e.target.value as typeof imageInput)
                  }
                >
                  <option value="auto">{st("自动")}</option>
                  <option value="enabled">{st("开启")}</option>
                  <option value="disabled">{st("关闭")}</option>
                </select>
              </label>
              <label className="model-field">
                {st("上下文窗口（tokens，可选）")}
                <input
                  type="number"
                  min="2"
                  step="1"
                  value={context}
                  onChange={(e) => setContext(e.target.value)}
                />
              </label>
              <label className="model-field">
                {st("最大输出（tokens，可选）")}
                <input
                  type="number"
                  min="1"
                  step="1"
                  value={output}
                  onChange={(e) => setOutput(e.target.value)}
                />
              </label>
            </div>
            {toolImageProfile ? (
              <ToolImageInputControl
                protocol={protocol}
                enabled={toolImageInput}
                onChange={(enabled) => {
                  setToolImageInput(enabled);
                  setToolImageInputEdited(true);
                }}
              />
            ) : null}
            <label className="model-check">
              <input
                type="checkbox"
                checked={makeDefault}
                onChange={(e) => setMakeDefault(e.target.checked)}
              />
              {st("设为共享默认模型")}
            </label>
          </fieldset>
        </div>
        <footer>
          <Feedback notice={feedback} />
          {conflict ? (
            <div className="model-shared-warning">
              <button
                className="secondary"
                type="button"
                disabled={busy}
                onClick={async () => {
                  const fresh = await reload();
                  if (!fresh) return;
                  if (
                    fresh.status === "invalid" ||
                    !fresh.services.some((s) => s.id === service.id) ||
                    (profile &&
                      !fresh.profiles.some((p) => p.id === profile.id))
                  ) {
                    setRetired(true);
                    setConflict(false);
                    setFeedback({
                      kind: "error",
                      text: st("原服务或模型已不存在，请从最新列表重新开始。"),
                    });
                    return;
                  }
                  if (!toolImageInputEdited) {
                    const current = fresh.profiles.find(
                      (item) => item.id === profile?.id,
                    );
                    setToolImageInput(
                      current?.model === model &&
                        current.toolImageInput === true,
                    );
                  }
                  setVersion(fresh.version);
                  setConflict(false);
                  setFeedback({
                    kind: "info",
                    text: st("已读取最新配置，草稿仍保留。核对后再次保存。"),
                  });
                }}
              >
                {st("读取最新配置并保留草稿")}
              </button>
            </div>
          ) : null}
          <div className="model-actions">
            <button
              className="secondary"
              type="button"
              disabled={busy}
              onClick={close}
            >
              {st("取消")}
            </button>
            <button
              className="primary"
              type="submit"
              disabled={busy || conflict || retired}
            >
              {busy ? st("处理中…") : st("保存模型")}
            </button>
          </div>
        </footer>
      </form>
    </dialog>
  );
}

function ServiceRow({
  title,
  status,
  actions,
  children,
  service,
  provider,
}: {
  title: string;
  status: ReactNode;
  actions: ReactNode;
  children?: ReactNode;
  service?: Service;
  provider?: Provider;
}) {
  return (
    <article
      className="model-service-row"
      data-testid={service ? "model-service-row" : "model-provider-row"}
      data-service={service?.id}
      data-backend={service?.backend ?? provider?.backend}
    >
      <div className="model-service-line">
        <div className="model-service-identity">
          <h4>{title}</h4>
          <div className="model-badges">{status}</div>
        </div>
        <div className="model-service-actions">{actions}</div>
      </div>
      {children}
    </article>
  );
}

function ModelVisibilityGroup({
  service,
  title,
  profiles,
  searchKey,
  busy,
  refreshing,
  catalogError,
  refresh,
  toggle,
  manage,
  probe,
  automaticBudget,
}: {
  service: Service;
  title: string;
  profiles: Profile[];
  searchKey: string;
  busy: boolean;
  refreshing?: boolean;
  catalogError?: string | null;
  refresh: () => void;
  toggle: (profile: Profile) => void;
  manage: (profile?: Profile) => void;
  probe: (profile: Profile) => void;
  automaticBudget: (profile: Profile) => void;
}) {
  const id = useId();
  const [collapsedAt, setCollapsedAt] = useState<string>();
  const expanded = collapsedAt !== searchKey;
  const isCustom = service.backend === "custom";
  const canRefresh =
    !isCustom &&
    service.authKind !== "account" &&
    service.catalogAvailable !== false &&
    connected(service);
  const loading = Boolean(service.catalogLoading || refreshing);
  return (
    <section
      className="model-visibility-group"
      aria-labelledby={`${id}-heading`}
    >
      <div className="model-visibility-heading">
        <button
          type="button"
          id={`${id}-heading`}
          className="model-visibility-disclosure"
          aria-expanded={expanded}
          aria-controls={`${id}-models`}
          onClick={() => setCollapsedAt(expanded ? searchKey : undefined)}
        >
          <span aria-hidden="true">{expanded ? "▾" : "▸"}</span> {title}
        </button>
        {canRefresh ? (
          <div className="model-catalog-controls">
            {service.catalogAt ? (
              <small>
                {st("上次更新")}{" "}
                <time dateTime={service.catalogAt}>
                  {new Date(service.catalogAt).toLocaleString()}
                </time>
              </small>
            ) : null}
            <button
              type="button"
              className="secondary"
              disabled={busy || loading}
              aria-label={st("刷新模型：") + title + ""}
              onClick={refresh}
            >
              {loading ? st("正在刷新模型…") : st("刷新模型")}
            </button>
          </div>
        ) : null}
        {isCustom ? (
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={() => manage()}
          >
            {st("添加模型")}
          </button>
        ) : null}
      </div>
      {catalogError && !loading ? (
        <p className="model-catalog-message model-error" role="status">
          {catalogError}
        </p>
      ) : null}
      <div id={`${id}-models`} hidden={!expanded}>
        {profiles.length ? (
          <ul>
            {profiles.map((profile) => {
              const label = profile.displayName || profile.model;
              return (
                <li
                  key={profile.id}
                  data-testid="model-setup-row"
                  data-profile={profile.id}
                >
                  <span title={profile.model}>{label}</span>
                  <div className="model-row-actions">
                    {!isCustom && (
                      <button
                        type="button"
                        className="plain"
                        disabled={
                          busy ||
                          (profile.contextMode === "auto" &&
                            profile.compactThresholdMode === "auto")
                        }
                        onClick={() => automaticBudget(profile)}
                        aria-label={
                          "" +
                          translate(
                            "使用自动预算",
                            "Use automatic budget",
                            "使用自動預算",
                          ) +
                          "：" +
                          label +
                          ""
                        }
                        title={translate(
                          "根据模型容量自动设置上下文上限与压缩阈值。",
                          "Automatically set context limit and compaction threshold based on model capacity.",
                          "根據模型容量自動設定上下文上限與壓縮閾值。",
                        )}
                      >
                        {profile.contextMode === "auto" &&
                        profile.compactThresholdMode === "auto"
                          ? translate(
                              "自动预算",
                              "Automatic budget",
                              "自動預算",
                            )
                          : translate(
                              "使用自动预算",
                              "Use automatic budget",
                              "使用自動預算",
                            )}
                      </button>
                    )}

                    {service.authKind !== "account" ? (
                      <>
                        <button
                          type="button"
                          className="plain"
                          aria-label={st("编辑模型：") + label + ""}
                          disabled={busy}
                          onClick={() => manage(profile)}
                        >
                          {st("编辑")}
                        </button>
                        {isCustom && service.probeAvailable ? (
                          <button
                            type="button"
                            className="plain"
                            aria-label={st("测试模型：") + label + ""}
                            disabled={busy}
                            onClick={() => probe(profile)}
                          >
                            {st("测试模型")}
                          </button>
                        ) : null}
                      </>
                    ) : null}
                    <button
                      type="button"
                      className="model-visibility-switch"
                      role="switch"
                      aria-checked={profile.visible !== false}
                      aria-label={st("在模型选择中显示 ") + label + ""}
                      aria-disabled={busy}
                      onClick={() => {
                        if (!busy) toggle(profile);
                      }}
                    />
                  </div>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="model-visibility-empty">{st("暂无模型。")}</p>
        )}
      </div>
    </section>
  );
}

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
            <span className="model-badge">
              {service && (service.authKind !== "none" || custom)
                ? authLabel()[service.authKind]
                : provider?.authKind === "google_adc"
                  ? "Google ADC / API Key"
                  : "API Key"}
            </span>
            {connectionLabel ? (
              <span className="model-badge">{connectionLabel}</span>
            ) : null}
            {service?.visible === false ? (
              <span className="model-badge">{st("已隐藏")}</span>
            ) : null}
          </>
        }
        actions={
          <>
            {!account && (
              <button
                type="button"
                className={service ? "plain" : "secondary"}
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
              </button>
            )}
            {service && (
              <button
                className="plain model-disconnect"
                type="button"
                onClick={() => void action(service, "disconnect")}
              >
                {st("断开")}
              </button>
            )}
          </>
        }
      >
        {service?.vertex ? (
          <p className="model-service-note">
            {st("资源项目 ID")}: {service.vertex.project} · {st("位置")}:{" "}
            {service.vertex.location}
          </p>
        ) : null}
        {serviceLoading ? (
          <p className="model-service-note" role="status">
            {st("正在读取模型列表…")}
          </p>
        ) : null}
        {ready && service && catalogError && !serviceLoading ? (
          <div className="model-service-note">
            <span className="model-error" role="status">
              {catalogError}
            </span>
            {!custom && !account && service.catalogAvailable !== false ? (
              <button
                className="plain"
                type="button"
                onClick={() => void action(service, "refresh")}
              >
                {st("重试")}
              </button>
            ) : null}
          </div>
        ) : null}
        {!ready && catalogError ? (
          <p className="model-service-note model-error" role="status">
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
      className="model-management model-settings-stack"
      data-testid="model-management"
      aria-busy={busy || undefined}
    >
      {!embedded && fromSettings ? (
        <button
          type="button"
          className="plain model-back"
          disabled={busy}
          onClick={close}
        >
          {st("‹ 返回设置")}
        </button>
      ) : null}
      <Feedback notice={notice} />
      {notice?.manageUsage && <ManageSiwcUsage />}
      {!snapshot ? (
        <section className="model-card">
          <p role="status">
            {busy ? st("正在读取模型与接入…") : st("暂时无法读取模型配置。")}
          </p>
          {!busy ? (
            <button
              className="plain"
              type="button"
              onClick={() => void reload()}
            >
              {st("重新读取")}
            </button>
          ) : null}
        </section>
      ) : (
        <>
          {snapshot.status === "invalid" ? (
            <section className="model-card">
              <p className="model-error" role="alert">
                {st("当前配置无法读取，不会用空白文件覆盖它。")}
              </p>
              <div className="model-actions">
                <button
                  className="plain"
                  type="button"
                  disabled={busy}
                  onClick={() => void reload()}
                >
                  {st("重新读取")}
                </button>
                {snapshot.canRestore ? (
                  <button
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
                  </button>
                ) : null}
              </div>
            </section>
          ) : null}
          <div
            className="model-section-switcher"
            role="group"
            aria-label={st("模型与服务分类")}
          >
            {(
              [
                ["models", st("模型")],
                ["services", st("服务")],
              ] as const
            ).map(([id, label]) => (
              <button
                type="button"
                key={id}
                aria-pressed={section === id}
                onClick={() => {
                  setSection(id);
                }}
              >
                {label}
              </button>
            ))}
          </div>
          <section
            className="model-visibility"
            aria-label={st("模型")}
            hidden={section !== "models"}
          >
            <input
              type="search"
              className="model-visibility-search"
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
                    window.clew.modelProfileAction(projectId, snapshot.version, {
                      profileId: profile.id,
                      action: "visibility",
                      visible: profile.visible === false,
                    }),
                  )
                }
              />
            ))}
            {!groups.length ? (
              <p className="model-visibility-empty" role="status">
                {words.length
                  ? st("没有匹配的模型。")
                  : st("接入服务后，可用模型会显示在这里。")}
              </p>
            ) : null}
          </section>
          <fieldset
            className="model-configuration"
            disabled={busy || !canManage}
          >
            <section
              className="model-services"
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
                  className="model-service-list"
                  aria-label={st("已配置的服务")}
                >
                  <h3>{st("已配置的服务")}</h3>
                  {serviceGroups.available.map((s) => row(s))}
                </section>
              )}
              {serviceGroups.attention.length > 0 && (
                <section
                  className="model-service-list"
                  aria-label={st("需要处理")}
                >
                  <h3>{st("需要处理")}</h3>
                  {serviceGroups.attention.map((s) => row(s))}
                </section>
              )}
              <section className="model-service-list" aria-label={st("可连接")}>
                <h3>{st("可连接")}</h3>
                {snapshot.providers
                  .filter((p) => p.backend !== "custom" && p.backend !== "siwc")
                  .map((p) => row(undefined, p))}
              </section>
              <div className="model-service-custom">
                <button
                  className="secondary"
                  type="button"
                  ref={addButton}
                  aria-haspopup="dialog"
                  data-testid="model-management-add"
                  onClick={() => setAddingCustom(true)}
                >
                  {st("添加自定义服务")}
                </button>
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
