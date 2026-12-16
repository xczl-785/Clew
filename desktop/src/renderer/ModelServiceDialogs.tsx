import { settingsText as st } from "./settings-locales";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { ModelSetupDraft, ModelServiceDraft } from "../shared";
import { ProtectedKeyField } from "./ProtectedKeyField";
import {
  type Snapshot,
  type Service,
  type Provider,
  type Notice,
  type Run,
  protocolNames,
  customProtocols,
  allowsToolImages,
  responsesLevels,
  chatReasoning,
  errorCode,
  issue,
  connected,
  keyEndpointReady,
  serviceName,
  Feedback,
  AdditionalToolsControl,
  ToolImageInputControl,
} from "./model-management-support";
import { CustomCatalog } from "./ModelCatalog";

export function ServiceDialog({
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
      serviceProfiles.every(
        (profile) => profile.protocol === "anthropic_messages",
      )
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
      ...(showAdditionalTools && additionalToolsEdited
        ? { additionalTools }
        : {}),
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

export function CustomServiceDialog({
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
                  () =>
                    window.clew.probeModelSetup(projectId, version, draft()),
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
